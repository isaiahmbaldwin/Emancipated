//! Native, in-memory workspace. Only the headless worker touches model weights.
use super::*;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::windows::{ffi::OsStringExt, process::CommandExt},
    process::{Child, Command, Stdio},
    sync::Mutex,
    time::Duration,
};
use windows_sys::Win32::UI::Controls::Dialogs::*;
use zeroize::Zeroizing;
type Bytes = Zeroizing<Vec<u8>>;
const MAX: usize = 24_000_000;
enum Pick {
    Image,
    Model,
    Save(&'static str),
}
fn select(owner: isize, pick: Pick) -> Option<PathBuf> {
    let export = match pick {
        Pick::Save(ext) => Some(ext),
        _ => None,
    };
    let filter: Vec<_> = match export {
        None if matches!(pick, Pick::Model) => "Model\0*.gguf;*.safetensors\0\0",
        None => "Image\0*.jpg;*.jpeg;*.png\0\0",
        Some("gif") => "Animated GIF\0*.gif\0\0",
        Some("mp4") => "MP4 video\0*.mp4\0\0",
        Some(_) => "PNG\0*.png\0\0",
    }
    .encode_utf16()
    .collect();
    let ext: Vec<_> = export.unwrap_or("png").encode_utf16().chain([0]).collect();
    let mut path = vec![0u16; 32768];
    let mut opt = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner as _,
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        lpstrFilter: filter.as_ptr(),
        lpstrDefExt: ext.as_ptr(),
        Flags: OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT
            | OFN_PATHMUSTEXIST
            | OFN_HIDEREADONLY
            | if export.is_some() {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            },
        ..Default::default()
    };
    let ok = unsafe {
        if export.is_some() {
            GetSaveFileNameW(&mut opt)
        } else {
            GetOpenFileNameW(&mut opt)
        }
    };
    if ok == 0 {
        return None;
    }
    let p = PathBuf::from(std::ffi::OsString::from_wide(
        &path[..path.iter().position(|v| *v == 0)?],
    ));
    if p.to_string_lossy().starts_with(r"\\") {
        return None;
    }
    Some(p)
}
struct Picture {
    blob: Bytes,
    rgba: Bytes,
    size: [usize; 2],
    count: usize,
}
impl Picture {
    fn fps(&self) -> f64 {
        if self.count > 8 { 24. } else { 8. }
    }
    fn ext(&self) -> &'static str {
        match self.count {
            1 => "png",
            8 => "gif",
            _ => "mp4",
        }
    }
}
enum Update {
    Info(Value, Vec<Value>),
    Status(String),
    Done(String),
    Error(String),
    Media(Picture),
}
struct JobState {
    rx: mpsc::Receiver<Update>,
    child: Arc<Mutex<Option<Child>>>,
    op: &'static str,
}
impl Drop for JobState {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.child.lock()
            && let Some(p) = guard.as_mut()
        {
            let _ = p.kill();
        }
    }
}
fn read_result(reader: &mut impl BufRead, tx: &mpsc::SyncSender<Update>) -> Option<Update> {
    loop {
        let mut line = String::new();
        reader.by_ref().take(8192).read_line(&mut line).ok()?;
        if line.is_empty() {
            return None;
        }
        let v: Value = serde_json::from_str(&line).ok()?;
        let text = v["text"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(220)
            .collect();
        match v["kind"].as_str()? {
            "progress" => {
                let _ = tx.try_send(Update::Status(text));
            }
            "info" => {
                // One line for each imported model follows.
                let mut models = Vec::new();
                for _ in 0..v["imported"].as_u64().unwrap_or(0).min(200) {
                    let mut line = String::new();
                    reader.by_ref().take(8192).read_line(&mut line).ok()?;
                    let model: Value = serde_json::from_str(&line).ok()?;
                    model["name"].as_str()?;
                    model["license"].as_str()?;
                    model["files"].as_object()?;
                    models.push(model);
                }
                return Some(Update::Info(v, models));
            }
            "done" => return Some(Update::Done(text)),
            "error" => return Some(Update::Error(text)),
            "media" => {
                let w = v["width"].as_u64()? as usize;
                let h = v["height"].as_u64()? as usize;
                let count = v["frames"].as_u64()? as usize;
                let n = v["length"].as_u64()? as usize;
                if !matches!(
                    (w, h, count),
                    (512 | 1024, 512 | 1024, 1) | (384, 256, 1 | 8) | (832, 480, 1 | 81)
                ) || !(1..=MAX).contains(&n)
                {
                    return None;
                }
                let mut blob = Zeroizing::new(vec![0; n]);
                let mut rgba = Zeroizing::new(vec![0; w * h * 4 * count]);
                reader.read_exact(&mut blob).ok()?;
                reader.read_exact(&mut rgba).ok()?;
                return Some(Update::Media(Picture {
                    blob,
                    rgba,
                    size: [w, h],
                    count,
                }));
            }
            _ => return None,
        }
    }
}
fn runtime() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join(r"Emancipated\Media")
}
fn interpreter() -> PathBuf {
    runtime().join("python/python.exe")
}
fn ready_runtime() -> bool {
    use sha2::{Digest, Sha256};
    interpreter().is_file()
        && std::fs::read_to_string(runtime().join("python/ready")).is_ok_and(|s| {
            let hash = Sha256::digest(include_bytes!("../studio/runtime.json"));
            s.len() == 64
                && hash
                    .iter()
                    .enumerate()
                    .all(|(i, b)| s.as_bytes()[i * 2..i * 2 + 2] == *format!("{b:02x}").as_bytes())
        })
}
pub(super) struct Studio {
    pub private: bool,
    prompt: String,
    reference: Option<Picture>,
    result: Option<Picture>,
    tex: Option<TextureHandle>,
    frame: usize,
    index: usize,
    cat: Vec<Value>,
    status: String,
    job: Option<JobState>,
    info: Value,
    preparing: bool,
    confirm: Option<&'static str>,
    root: PathBuf,
    details: bool,
    setup_retry: bool,
    builtin: usize,
    import: Option<PathBuf>,
    strict: bool,
    adding: Option<String>,
}
impl Drop for Studio {
    fn drop(&mut self) {
        self.preparing = false;
        self.prompt.zeroize();
    }
}
impl Studio {
    // The AnimateDiff adapters animate a still from the first model.
    fn motion(&self) -> bool {
        matches!(self.index, 1 | 3)
    }
    /// A finished result for the README pictures. Starts no worker.
    #[cfg(test)]
    pub fn staged(
        index: usize,
        prompt: &str,
        rgba: Vec<u8>,
        size: [usize; 2],
        count: usize,
    ) -> Self {
        let mut st = Self::blank(PathBuf::new());
        st.private = false;
        st.index = index;
        st.prompt = prompt.into();
        st.info = json!({"ready": vec![true; st.cat.len()], "free": 6120});
        st.status = "Ready · Export to save".into();
        // One frame stands in for all of a clip.
        let rgba = Zeroizing::new(rgba.repeat(count));
        st.result = Some(Picture {
            blob: Default::default(),
            rgba,
            size,
            count,
        });
        st
    }
    #[cfg(test)]
    pub fn ask_import(&mut self, path: &str) {
        self.import = Some(path.into());
        self.confirm = Some("import");
        self.result = None;
        self.prompt.clear();
        self.status.clear();
    }
    fn video(&self, j: usize) -> bool {
        self.cat[j]["video"].as_bool().unwrap_or(j % 2 == 1)
    }
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub fn new(root: PathBuf) -> Self {
        let mut st = Self::blank(root);
        if ready_runtime() {
            st.run("inspect", None);
        }
        st
    }
    fn blank(root: PathBuf) -> Self {
        let mut st = Self {
            private: true,
            prompt: String::new(),
            reference: None,
            result: None,
            tex: None,
            frame: usize::MAX,
            index: 4,
            cat: serde_json::from_str(include_str!("../studio/weights.json")).unwrap(),
            status: String::new(),
            job: None,
            info: Value::Null,
            preparing: false,
            confirm: None,
            root,
            details: false,
            setup_retry: false,
            builtin: 0,
            import: None,
            strict: true,
            adding: None,
        };
        st.builtin = st.cat.len();
        st
    }
    pub fn clear(&mut self, ctx: &Context) {
        self.preparing = false;
        self.prompt.zeroize();
        self.reference = None;
        self.result = None;
        self.tex = None;
        self.status.clear();
        self.confirm = None;
        ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(Id::new("studio-prompt")));
    }
    fn run(&mut self, op: &'static str, input: Option<Bytes>) {
        if self.busy() {
            return;
        }
        let input = input
            .or_else(|| {
                if op == "generate" {
                    self.reference.as_ref().map(|p| p.blob.clone())
                } else {
                    None
                }
            })
            .unwrap_or_default();
        let mut cmd = if op == "runtime" {
            let mut c = Command::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe");
            c.args(["-NoProfile", "-NonInteractive", "-File"])
                .arg(self.root.join("studio/prepare-runtime.ps1"));
            c
        } else {
            let mut c = Command::new(interpreter());
            c.args(["-I", "-B", "-u"])
                .arg(self.root.join("studio/studio.py"));
            c
        };
        let Ok(mut child) = cmd
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            self.preparing = false;
            self.setup_retry = matches!(op, "runtime" | "dependencies");
            self.status = "Cannot start the private runtime. Check Windows application permissions and retry.".into();
            return;
        };
        let mut stdin = child.stdin.take().unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let child = Arc::new(Mutex::new(Some(child)));
        let guard = child.clone();
        let (tx, rx) = mpsc::sync_channel(16);
        // Keep the checked still in a zeroizing buffer between two sequential workers.
        // A blocked still or clip always terminates the request.
        let first = op == "generate" && self.motion() && input.is_empty();
        let index = if first { 0 } else { self.index };
        let path = self.import.as_ref().map(|p| p.to_string_lossy());
        let request=Zeroizing::new(json!({"index":index,"name":self.cat[index]["name"],"path":path,"strict":self.strict,"op":op,"length":input.len(),"prompt":if op=="generate"{self.prompt.as_str()}else{""}}).to_string());
        let op = if first { "keyframe" } else { op };
        std::thread::spawn(move || {
            let response = if op == "runtime"
                || writeln!(stdin, "{}", *request)
                    .and_then(|_| stdin.write_all(&input))
                    .is_ok()
            {
                read_result(&mut out, &tx)
            } else {
                None
            };
            drop(stdin);
            let mut proc = guard.lock().unwrap().take().unwrap();
            if response.is_none() {
                let _ = proc.kill();
            }
            let _ = proc.wait();
            let _ = tx.send(response.unwrap_or_else(|| {
                Update::Error(match op{
                    "runtime"=>"Windows did not finish the Python bootstrap. Check script permissions and retry.",
                    "dependencies"=>"Runtime verification stopped. Check free memory and retry to reuse verified packages.",
                    _=>"Worker stopped. Check runtime, disk space and memory."
                }.into())
            }));
        });
        self.job = Some(JobState { rx, child, op });
        self.status = match op {
            "runtime" => "Step 1/3 · Starting private Python setup…",
            "dependencies" => "Step 2/3 · Checking verified packages…",
            "inspect" => "Checking media library…",
            "keyframe" => "Creating the starting image…",
            "generate" if self.motion() => "Animating the starting image…",
            _ => "Starting…",
        }
        .into();
        self.confirm = None;
    }
    fn poll(&mut self, ctx: &Context) {
        let Some(job) = &self.job else { return };
        let op = job.op;
        let event = loop {
            match job.rx.try_recv() {
                Ok(Update::Status(t)) => {
                    self.status = match op {
                        "keyframe" => format!("Starting image · {t}"),
                        "generate" if self.motion() => format!("Animation · {t}"),
                        _ => t,
                    }
                }
                Ok(e) => break e,
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(80));
                    return;
                }
                Err(_) => break Update::Error("Media worker disconnected.".into()),
            }
        };
        self.job = None;
        match event {
            Update::Error(t) => {
                self.preparing = false;
                self.setup_retry = matches!(op, "runtime" | "dependencies");
                self.status = t;
            }
            Update::Info(v, models) => {
                let name = self.cat[self.index]["name"].clone();
                self.cat.truncate(self.builtin);
                self.cat.extend(models);
                // Show a model that was just added, and leave one that was removed.
                let added = self.adding.take();
                self.index = (0..self.cat.len())
                    .find(|&j| added.as_ref().is_some_and(|n| self.cat[j]["name"] == *n))
                    .or_else(|| (0..self.cat.len()).find(|&j| self.cat[j]["name"] == name))
                    .unwrap_or(4);
                self.info = v;
                self.setup_retry = false;
                self.status = "Private runtime ready".into();
                if std::mem::take(&mut self.preparing) {
                    let min = if self.video(self.index) { 5200 } else { 4200 };
                    if self.info["ready"][self.index].as_bool() != Some(true) {
                        self.status = "Model verification failed. Retry installation.".into();
                    } else if self.info["free"].as_u64().is_some_and(|v| v >= min) {
                        self.run("generate", None);
                    } else {
                        self.status =
                            "Setup complete. Refresh VRAM when other GPU work finishes.".into();
                    }
                }
            }
            Update::Done(t) => {
                self.status = t;
                if op == "runtime" {
                    self.run("dependencies", None);
                } else if op == "dependencies" && self.preparing {
                    self.run("install", None);
                } else {
                    self.run("inspect", None);
                }
            }
            Update::Status(_) => unreachable!(),
            Update::Media(media) => {
                self.tex = None;
                self.result = None;
                if op == "keyframe" {
                    if media.size == [512, 512]
                        && media.count == 1
                        && media.blob.starts_with(b"\x89PNG")
                    {
                        self.run("generate", Some(media.blob));
                    } else {
                        self.status = "Invalid starting image".into();
                    }
                } else if op == "reference" {
                    self.reference = Some(media);
                    self.status = "Reference loaded locally".into()
                } else {
                    self.result = Some(media);
                    self.status = "Ready · Export to save".into()
                }
            }
        }
    }
    fn preview(&mut self, ui: &mut Ui) {
        let Some(pic) = self.result.as_ref().or(self.reference.as_ref()) else {
            return;
        };
        let frame = (ui.input(|i| i.time * pic.fps()) as usize) % pic.count;
        if self.tex.is_none() || self.frame != frame {
            let stride = pic.size[0] * pic.size[1] * 4;
            let img = ColorImage::from_rgba_unmultiplied(
                pic.size,
                &pic.rgba[stride * frame..stride * (frame + 1)],
            );
            self.frame = frame;
            if let Some(tex) = &mut self.tex {
                tex.set(img, TextureOptions::LINEAR)
            } else {
                self.tex = Some(ui.ctx().load_texture(
                    "studio-preview",
                    img,
                    TextureOptions::LINEAR,
                ))
            }
        }
        ui.add(
            Image::new(self.tex.as_ref().unwrap())
                .max_height(306.)
                .corner_radius(10),
        );
        if pic.count > 1 {
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f64(1. / pic.fps()));
        }
    }
    fn ui(&mut self, ui: &mut Ui, c: Palette, owner: isize) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        let busy = self.busy();
        // Only a working runtime can have answered with the model list.
        let installed = ready_runtime() || self.info["ready"].is_array();
        ui.horizontal(|ui| {
            let (mark, _) = ui.allocate_exact_size(vec2(24., 32.), Sense::hover());
            glyph(ui.painter(), mark.center(), Glyph::Studio, c.accent);
            ui.label(text("Studio", 26., c.ink).font(title(26.)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (area, _) = ui.allocate_exact_size(vec2(38., 38.), Sense::hover());
                let tip = if busy {
                    "Finish or cancel the current operation first"
                } else {
                    "Switch incognito and clear this preview and prompt"
                };
                if private_action(ui, area, self.private, !busy, tip, c) {
                    self.private = !self.private;
                    self.clear(&ctx);
                }
                ui.label(text(
                    if self.private {
                        "Incognito"
                    } else {
                        "Local session"
                    },
                    13.,
                    if self.private { c.iris } else { c.dim },
                ));
            });
        });
        ui.label(text(
            "Previews stay on this PC. Export before leaving Studio to keep a result.",
            14.,
            c.dim,
        ));
        if self.private {
            ui.label(text("Incognito clears the session on exit. Existing files, exports and OS or driver logs are outside its control.", 13., c.dim));
        }
        ui.add_space(12.);
        let prev = self.index;
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().interact_size.y = 36.;
                let mut mode = self.video(self.index) as usize;
                let (track, _) = ui.allocate_exact_size(vec2(158., 36.), Sense::hover());
                segments(
                    ui,
                    "studio-mode",
                    track,
                    &["Image", "Video"],
                    &mut mode,
                    !busy,
                    c,
                );
                if mode != self.video(self.index) as usize {
                    self.index = 4 + mode;
                }
                ComboBox::from_id_salt("media-model")
                    .width(255.)
                    .selected_text(self.cat[self.index]["name"].as_str().unwrap())
                    .show_ui(ui, |ui| {
                        let video = self.video(self.index);
                        for j in (0..self.cat.len())
                            .filter(|&j| self.video(j) == video)
                            .collect::<Vec<_>>()
                        {
                            ui.selectable_value(
                                &mut self.index,
                                j,
                                self.cat[j]["name"].as_str().unwrap(),
                            );
                        }
                    });
                if ui.selectable_label(self.details, "Model files").clicked() {
                    self.details = !self.details;
                }
            });
        });
        if prev != self.index {
            self.clear(&ctx);
        }
        let i = self.index;
        let video = self.video(i);
        let motion = self.motion();
        let indices = if motion { vec![0, i] } else { vec![i] };
        let size: u64 = indices
            .iter()
            .flat_map(|&j| self.cat[j]["files"].as_object().unwrap().values())
            .map(|a| a[0].as_u64().unwrap())
            .sum();
        let ready = self.info["ready"][i].as_bool() == Some(true);
        let free = self.info["free"].as_u64();
        let needed = if video { 5200 } else { 4200 };
        let dims = match i {
            4 => "1024 × 1024",
            5 => "832 × 480 · 3 seconds",
            _ if i >= self.builtin && video => "832 × 480 · 3 seconds",
            _ if i >= self.builtin && self.cat[i]["family"] != "SD 1.x" => "1024 × 1024",
            _ if video => "384 × 256 · 8 frames",
            _ => "512 × 512",
        };
        let fit = free.map_or("unknown".to_owned(), |v| format!("{v} MiB"));
        ui.label(text(
            format!(
                "{dims}   ·   {:.2} GB   ·   {}   ·   {}",
                size as f64 / 1e9,
                self.cat[i]["license"].as_str().unwrap(),
                if ready { "Installed" } else { "Not installed" }
            ),
            14.,
            c.dim,
        ));
        if self.details {
            ScrollArea::vertical()
                .max_height(178.)
                .id_salt("model-details")
                .show(ui, |ui| {
                    for j in indices {
                        let m = &self.cat[j];
                        if j < self.builtin {
                            ui.label(format!(
                                "https://huggingface.co/{}/tree/{}",
                                m["repo"].as_str().unwrap(),
                                m["revision"].as_str().unwrap()
                            ));
                        } else {
                            ui.label(if m["strict"] == false {
                                "Imported from a file. Explicit results are allowed."
                            } else {
                                "Imported from a file. Explicit results are withheld."
                            });
                        }
                        for (path, entry) in m["files"].as_object().unwrap() {
                            ui.label(format!(
                                "{path}   ·   {} bytes\nSHA-256 {}",
                                entry[0],
                                entry[1].as_str().unwrap()
                            ));
                            if let Some(repo) = entry[2].as_str().filter(|r| !r.is_empty()) {
                                ui.label(format!("From https://huggingface.co/{repo}"));
                            }
                        }
                    }
                });
        }
        if !installed {
            ui.label("Optional CUDA runtime · 3.6 GB download · 16 GiB free for setup. Verified Python and PyTorch packages stay in your local profile.");
        } else {
            ui.label(text(
                format!("Free VRAM {fit}   ·   requires {needed} MiB   ·   NVIDIA CUDA"),
                13.,
                c.dim,
            ));
        }
        if motion && free.is_some_and(|v| (5200..6000).contains(&v)) {
            ui.label("Low VRAM · Slower layer streaming from CPU");
        }
        if !self.status.is_empty() {
            ui.horizontal_wrapped(|ui| {
                if busy {
                    ui.spinner();
                }
                ui.label(text(
                    &self.status,
                    14.,
                    if self.setup_retry { c.down } else { c.accent },
                ));
            });
        }
        ui.horizontal_wrapped(|ui| {
            if !installed {
                if ui
                    .add_enabled(
                        !busy,
                        Button::new(if self.setup_retry {
                            "Retry setup"
                        } else {
                            "Set up runtime"
                        }),
                    )
                    .clicked()
                {
                    self.confirm = Some("runtime");
                }
            } else {
                if ui
                    .add_enabled(
                        !busy,
                        Button::new(if ready {
                            "Remove model"
                        } else {
                            "Install model"
                        }),
                    )
                    .clicked()
                {
                    self.confirm = Some(if ready { "remove" } else { "install" });
                }
                if ui
                    .add_enabled(!busy, Button::new("Import model"))
                    .on_hover_text("Z-Image, Wan 2.2 5B, SDXL or SD 1.5, as .gguf or .safetensors")
                    .clicked()
                    && let Some(path) = select(owner, Pick::Model)
                {
                    self.import = Some(path);
                    self.strict = true;
                    self.confirm = Some("import");
                }
                if ui.add_enabled(!busy, Button::new("Refresh")).clicked() {
                    self.run("inspect", None);
                }
            }
            if self
                .job
                .as_ref()
                .is_some_and(|j| j.op != "remove" && (self.preparing || j.op != "inspect"))
                && ui.button("Cancel").clicked()
            {
                self.setup_retry = self
                    .job
                    .as_ref()
                    .is_some_and(|j| matches!(j.op, "runtime" | "dependencies"));
                self.job = None;
                self.preparing = false;
                self.status = if self.setup_retry {
                    "Setup cancelled. Retry reuses verified files."
                } else {
                    "Cancelled"
                }
                .into();
            }
        });
        if let Some(action) = self.confirm {
            if action == "import" {
                let name = self.import.as_ref().and_then(|p| p.file_name());
                ui.label(format!(
                    "Import {}?",
                    name.unwrap_or_default().to_string_lossy()
                ));
                ui.checkbox(&mut self.strict, "Withhold explicit results");
                if !self.strict {
                    ui.label("For adults only. Sexual content that looks like it involves a minor is still withheld, and so is anything explicit made from a reference image.");
                }
            }
            ui.label(match action{"import"=>"Use files from sources you trust. The original file stays where it is. Missing shared parts are downloaded from Hugging Face.","remove" if i>=self.builtin=>"Remove this model from Studio? The file you imported stays where it was.","prepare"=>"Set up missing runtime packages and selected model files, then generate locally? Review the sizes and licenses above. Downloads from Python.org, PyPI, PyTorch, GitHub and Hugging Face receive no prompt or image.","runtime"=>"Download the private runtime from Python.org, PyPI, PyTorch and GitHub? No changes to PATH.","remove" if i==0=>"Removing the shared base also disables both motion adapters.","remove"=>"Remove the selected model files?",_=>"Review Model files and the license terms before downloading from Hugging Face. No prompts or images are sent."});
            ui.horizontal(|ui| {
                if ui.button("Confirm").clicked() {
                    if action == "import" {
                        self.adding = self
                            .import
                            .as_ref()
                            .and_then(|p| p.file_stem())
                            .map(|n| n.to_string_lossy().into_owned());
                    }
                    if action == "prepare" {
                        self.preparing = true;
                        self.run(if installed { "install" } else { "runtime" }, None);
                    } else {
                        self.run(action, None);
                    }
                }
                if ui.button("Back").clicked() {
                    self.confirm = None;
                }
            });
        }
        ui.add_space(4.);
        let busy = self.busy();
        let frame = Frame::new()
            .inner_margin(16)
            .corner_radius(24)
            .fill(if self.private {
                c.soft.lerp_to_gamma(c.iris, 0.10)
            } else {
                c.soft
            })
            .stroke(Stroke::new(
                1.0_f32,
                if self.private {
                    c.iris.gamma_multiply(0.65)
                } else {
                    c.edge
                },
            ));
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add_enabled(
                !busy,
                TextEdit::multiline(&mut self.prompt)
                    .id(Id::new("studio-prompt"))
                    .desired_width(f32::INFINITY)
                    .desired_rows(3)
                    .char_limit(4000)
                    .font(FontId::proportional(15.5))
                    .frame(false)
                    .hint_text(if video {
                        "Describe a short animation…"
                    } else {
                        "Describe an image…"
                    }),
            );
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(installed && !busy, Button::new("Reference image"))
                    .clicked()
                    && let Some(path) = select(owner, Pick::Image)
                {
                    let bytes = std::fs::File::open(path).and_then(|file| {
                        let mut b = Zeroizing::new(Vec::new());
                        file.take(MAX as u64 + 1).read_to_end(&mut b)?;
                        Ok(b)
                    });
                    match bytes {
                        Ok(data) if !data.is_empty() && data.len() <= MAX => {
                            self.run("reference", Some(data))
                        }
                        _ => self.status = "Choose a PNG or JPEG up to 24 MB.".into(),
                    }
                }
                if ui.add_enabled(!busy, Button::new("Clear")).clicked() {
                    self.clear(&ctx);
                }
                let can = !busy
                    && (!ready || free.is_some_and(|v| v >= needed))
                    && !self.prompt.trim().is_empty();
                if ui
                    .add_enabled(
                        can,
                        Button::new(text(
                            if ready {
                                "Generate"
                            } else {
                                "Set up and generate"
                            },
                            14.,
                            if can { Color32::BLACK } else { c.dim },
                        ))
                        .fill(if can { c.pick } else { c.fill }),
                    )
                    .clicked()
                {
                    if ready {
                        self.run("generate", None);
                    } else {
                        self.confirm = Some("prepare");
                    }
                }
                if let Some(pic) = &self.result
                    && ui.add_enabled(!busy, Button::new("Export")).clicked()
                    && let Some(path) = select(owner, Pick::Save(pic.ext()))
                {
                    let ext = pic.ext();
                    self.status = if path
                        .extension()
                        .is_some_and(|v| v.eq_ignore_ascii_case(ext))
                        && std::fs::write(path, &pic.blob[..]).is_ok()
                    {
                        "Exported".into()
                    } else {
                        format!("Could not save. Choose a .{ext} file.")
                    };
                }
            });
        });
        if motion {
            ui.label(text(
                "Without a reference, Studio generates a starting image first. Motion can change the first frame.",
                13.,
                c.dim,
            ));
        }
        self.preview(ui);
    }
}
impl App {
    pub(super) fn studio_page(&mut self, ui: &mut Ui, r: Rect) {
        let c = self.pal();
        let owner = self.owner;
        let width = (r.width() - 60.).min(798.);
        let mut area = box_ui(
            ui,
            "studio-page",
            Rect::from_center_size(r.center(), vec2(width, r.height() - 58.)),
        );
        ScrollArea::vertical()
            .id_salt("studio-scroll")
            .show(&mut area, |ui| {
                let st = self.studio.as_mut().unwrap();
                if ui
                    .add_enabled(!st.busy(), Button::new("‹ Back to chat").frame(false))
                    .clicked()
                {
                    st.clear(ui.ctx());
                    self.studio = None;
                    return;
                }
                st.ui(ui, c, owner);
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Requires explicit disposable profile and cached packages"]
    fn setup_from_studio() {
        let profile = PathBuf::from(std::env::var_os("EMANCIPATED_TEST_MEDIA").unwrap());
        assert_eq!(profile, runtime());
        assert!(!ready_runtime());
        let ctx = Context::default();
        setup(&ctx);
        let mut st = Studio::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")));
        let frame = |st: &mut Studio, events: Vec<egui::Event>| {
            ctx.run(
                RawInput {
                    screen_rect: Some(rect(0., 0., 940., 760.)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| st.ui(ui, palette(false), 0));
                },
            )
        };
        for label in ["Set up runtime", "Confirm"] {
            for _ in 0..3 {
                frame(&mut st, vec![]);
            }
            let pos = frame(&mut st, vec![])
                .shapes
                .into_iter()
                .find_map(|shape| match shape.shape {
                    Shape::Text(t) if t.galley.text() == label => {
                        Some(t.pos + t.galley.size() / 2.)
                    }
                    _ => None,
                })
                .expect("setup button visible");
            for pressed in [false, true, false] {
                frame(
                    &mut st,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
        }
        assert_eq!(st.job.as_ref().unwrap().op, "runtime");
        if std::env::var_os("EMANCIPATED_BOOTSTRAP_ONLY").is_some() {
            loop {
                match st
                    .job
                    .as_ref()
                    .unwrap()
                    .rx
                    .recv_timeout(Duration::from_secs(100))
                    .unwrap()
                {
                    Update::Status(t) => println!("{t}"),
                    Update::Done(t) => {
                        println!("{t}");
                        break;
                    }
                    Update::Error(t) => panic!("{t}"),
                    _ => panic!("unexpected response"),
                }
            }
            assert!(interpreter().is_file());
            return;
        }
        let manifest: Value =
            serde_json::from_slice(include_bytes!("../studio/runtime.json")).unwrap();
        for pkg in manifest.as_array().unwrap() {
            assert!(
                profile
                    .join("python")
                    .join(format!("verified-{}", pkg["sha256"].as_str().unwrap()))
                    .is_file()
            );
        }
        let start = std::time::Instant::now();
        while st.busy() && start.elapsed() < Duration::from_secs(90) {
            let before = st.status.clone();
            frame(&mut st, vec![]);
            if st.status != before {
                println!("{}", st.status);
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        assert!(
            ready_runtime() && !st.busy() && st.info["ready"].is_array(),
            "{}",
            st.status
        );
    }
    #[test]
    #[ignore = "Explicit offline GPU test. Requires an idle machine, installed starter models and a resource monitor."]
    fn local_video_from_prompt() {
        assert_eq!(
            std::env::var("EMANCIPATED_TEST_VIDEO").as_deref(),
            Ok("synthetic")
        );
        let ctx = Context::default();
        let mut st = Studio::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")));
        let wait = |st: &mut Studio| {
            let start = std::time::Instant::now();
            while st.busy() && start.elapsed() < Duration::from_secs(120) {
                let before = st.status.clone();
                st.poll(&ctx);
                if before != st.status {
                    println!("{}", st.status);
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            assert!(!st.busy());
        };
        wait(&mut st);
        assert!(
            st.private
                && st.info["free"].as_u64().unwrap_or(0) >= 5350
                && st.info["ready"][1] == true
        );
        st.index = 1;
        st.prompt="Colorful cartoon landscape of a yellow sailboat moving on a deep blue lake, green hills and a bright blue sky, wide angle, watercolor painting".into();
        st.run("generate", None);
        assert_eq!(st.job.as_ref().unwrap().op, "keyframe");
        wait(&mut st);
        let pic = st.result.as_ref().expect("no checked clip");
        assert!(pic.blob.starts_with(b"GIF") && pic.size == [384, 256] && pic.count == 8);
        assert!(st.reference.is_none());
        st.clear(&ctx);
        assert!(st.prompt.is_empty() && st.result.is_none() && st.reference.is_none());
    }
    #[test]
    #[ignore = "Explicit offline GPU test. Requires the default Studio models."]
    fn default_models_from_prompt() {
        let ctx = Context::default();
        let mut st = Studio::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")));
        let wait = |st: &mut Studio| {
            let start = std::time::Instant::now();
            while st.busy() && start.elapsed() < Duration::from_secs(180) {
                st.poll(&ctx);
                std::thread::sleep(Duration::from_millis(40));
            }
            assert!(!st.busy());
        };
        wait(&mut st);
        for (index, size, count, ext) in [(4, [1024, 1024], 1, "png"), (5, [832, 480], 81, "mp4")] {
            st.index = index;
            st.prompt = "A yellow sailboat moving on a blue lake, green hills".into();
            st.run("generate", None);
            assert_eq!(st.job.as_ref().unwrap().op, "generate");
            wait(&mut st);
            let pic = st
                .result
                .as_ref()
                .unwrap_or_else(|| panic!("{}", st.status));
            assert_eq!((pic.size, pic.count, pic.ext()), (size, count, ext));
        }
    }
    #[test]
    fn bounded_ipc() {
        let (tx, _) = mpsc::sync_channel(1);
        for raw in [
            r#"{"kind":"media","frames":1,"width":512,"height":512,"length":24000001}"#,
            r#"{"kind":"media","frames":1,"width":512,"height":512,"length":10}"#,
            r#"{"kind":"other"}"#,
        ] {
            assert!(read_result(&mut raw.as_bytes(), &tx).is_none());
        }
    }
    #[test]
    #[ignore = "Uses the isolated embedded runtime and synthetic PNG bytes"]
    fn native_media_fixture() {
        assert!(ready_runtime());
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let ctx = Context::default();
        let mut studio = Studio::new(root.clone());
        let finish = |st: &mut Studio| {
            let t = std::time::Instant::now();
            while st.busy() && t.elapsed().as_secs() < 15 {
                st.poll(&ctx);
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(!st.busy(), "worker timeout");
        };
        finish(&mut studio);
        assert!(studio.private);
        assert_eq!(studio.info["ready"][1], true, "{}", studio.status);
        let sample = std::fs::read(root.join("dist/dark-chat.png")).unwrap();
        for idx in 0..2 {
            studio.index = idx;
            studio.prompt = "sample".to_string();
            studio.run("reference", Some(Zeroizing::new(sample.clone())));
            finish(&mut studio);
            let pic = studio.reference.as_ref().expect("validated reference");
            assert_eq!(pic.size, if idx == 0 { [512, 512] } else { [384, 256] });
            assert_eq!(pic.count, 1);
            assert!(pic.blob.starts_with(b"\x89PNG"));
            studio.clear(&ctx);
            assert!(
                studio.reference.is_none() && studio.result.is_none() && studio.prompt.is_empty()
            );
        }
        studio.run("reference", Some(Zeroizing::new(vec![0; 12])));
        finish(&mut studio);
        assert!(studio.reference.is_none() && !studio.status.is_empty());
    }
}
