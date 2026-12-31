//! Append-only model IDs: the vault stores the index of each model.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fmt,
    fs::{self, File},
    io::{self, Read, Write},
    os::windows::{ffi::OsStringExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};
use windows_sys::Win32::UI::Controls::Dialogs::*;

// Prompt format + whether the model emits a <think> section. Drives engine::prompt.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Template {
    Chatml,
    ChatmlThink,
    Phi,
    LlamaThink,
}
impl Template {
    pub fn thinks(self) -> bool {
        matches!(self, Template::ChatmlThink | Template::LlamaThink)
    }
    // Reasoning-token caps per effort. Non-thinking templates never reason.
    pub fn budget(self) -> [usize; 3] {
        if self.thinks() {
            [0, 384, 1536]
        } else {
            [0, 0, 0]
        }
    }
    pub const ALL: [(Template, &'static str); 4] = [
        (Template::Chatml, "ChatML (Qwen/SmolLM, no reasoning)"),
        (Template::ChatmlThink, "ChatML + <think> (Qwen3)"),
        (Template::Phi, "Phi-4"),
        (Template::LlamaThink, "Llama + <think>"),
    ];
}

#[derive(Clone, Copy)]
pub struct Model {
    pub name: &'static str,
    pub file: &'static str,
    pub detail: &'static str,
    pub bytes: u64,
    pub template: Template,
    pub budget: [usize; 3],
    // Can work in Agent mode and Freebird. Proven by the test `smoke_agent`.
    pub acts: bool,
    family: &'static str,
    extra: Option<&'static str>,
}
impl fmt::Display for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name)
    }
}

// A model the user added at runtime. Not digest-verified like the bundled set.
#[derive(Clone, Serialize, Deserialize)]
pub struct CustomModel {
    pub name: String,
    pub file: String,
    pub bytes: u64,
    pub detail: String,
    pub template: Template,
}

use Template::*;
pub const MODELS: [Model; 10] = [
    Model {
        name: "Qwen3 4B",
        file: "qwen3-4b.gguf",
        detail: "Fast reasoning",
        bytes: 2497280480,
        template: ChatmlThink,
        acts: false,
        budget: [128, 512, 1536],
        family: "library/qwen3",
        extra: None,
    },
    Model {
        name: "Qwen3 8B",
        file: "qwen3-8b.gguf",
        detail: "General purpose + reasoning",
        bytes: 5225374496,
        template: ChatmlThink,
        acts: true,
        budget: [0, 384, 1536],
        family: "library/qwen3",
        extra: None,
    },
    Model {
        name: "Phi-4 Mini",
        file: "phi4-mini.gguf",
        detail: "Instructions and writing",
        bytes: 2491874624,
        template: Phi,
        acts: false,
        budget: [0, 0, 0],
        family: "library/phi4-mini",
        extra: None,
    },
    Model {
        name: "Qwen2.5-Coder 7B",
        file: "qwen2.5-coder-7b.gguf",
        detail: "Programming and code review",
        bytes: 4683074048,
        template: Chatml,
        acts: true,
        budget: [0, 0, 0],
        family: "library/qwen2.5-coder",
        extra: None,
    },
    Model {
        name: "SmolLM2 1.7B",
        file: "smollm2-1.7b.gguf",
        detail: "Lightweight chat",
        bytes: 1820414656,
        template: Chatml,
        acts: false,
        budget: [0, 0, 0],
        family: "library/smollm2",
        extra: None,
    },
    Model {
        name: "Qwen2.5 1.5B",
        file: "qwen2.5-1.5b.gguf",
        detail: "Compact multilingual chat",
        bytes: 986048512,
        template: Chatml,
        acts: false,
        budget: [0, 0, 0],
        family: "library/qwen2.5",
        extra: Some("183715c435899236895da3869489cc30ac241476b4971a20285b1a462818a5b4"),
    },
    Model {
        name: "Qwen2.5 7B",
        file: "qwen2.5-7b.gguf",
        detail: "Multilingual writing",
        bytes: 4683073952,
        template: Chatml,
        acts: true,
        budget: [0, 0, 0],
        family: "library/qwen2.5",
        extra: Some("2bada8a7450677000f678be90653b85d364de7db25eb5ea54136ada5f3933730"),
    },
    Model {
        name: "Qwen3 8B Uncensored",
        file: "qwen3-8b-abliterated.gguf",
        detail: "No refusals · general purpose + reasoning",
        bytes: 5027779392,
        template: ChatmlThink,
        acts: true,
        budget: [0, 384, 1536],
        family: "huihui_ai/qwen3-abliterated",
        extra: None,
    },
    Model {
        name: "Qwen2.5-Coder 7B Uncensored",
        file: "qwen2.5-coder-7b-abliterated.gguf",
        detail: "No refusals · programming and exploit analysis",
        bytes: 4683074080,
        template: Chatml,
        acts: true,
        budget: [0, 0, 0],
        family: "huihui_ai/qwen2.5-coder-abliterate",
        extra: None,
    },
    Model {
        name: "Foundation-Sec 8B Uncensored",
        file: "foundation-sec-8b-abliterated.gguf",
        detail: "No refusals · cybersecurity knowledge",
        bytes: 4921462112,
        template: LlamaThink,
        acts: false,
        budget: [128, 512, 1536],
        family: "huihui_ai/foundation-sec-abliterated",
        extra: None,
    },
];
// The speech-to-text model for calls. Installed like a catalog model.
pub const SPEECH_FILE: &str = "ggml-base.en.bin";
const SPEECH: &str = "speech recognition (1 of 2)";
const SPEECH_BYTES: u64 = 147964211;
const SPEECH_DIGEST: &str = "a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002";
const SPEECH_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-base.en.bin";
// The natural voices for calls: an archive unpacked into this folder.
pub const VOICE_DIR: &str = "kokoro";
const VOICES: &str = "voices (2 of 2)";
const VOICE_FILE: &str = "kokoro-multi-lang-v1_0.tar.bz2";
const VOICE_BYTES: u64 = 349894751;
const VOICE_DIGEST: &str = "554078e536e7f426be00f3bda601307dbc26b3baa3607af962abe61fe167c25c";
const VOICE_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/kokoro-multi-lang-v1_0.tar.bz2";
impl Model {
    fn digest(self) -> String {
        if let Some(d) = self.extra {
            return d.into();
        }
        let assets: serde_json::Value =
            serde_json::from_str(include_str!("../assets.json")).unwrap();
        assets[format!("models/{}", self.file)]
            .as_str()
            .unwrap()
            .into()
    }
    pub fn size(self) -> String {
        format!("{:.2} GB", self.bytes as f64 / 1e9)
    }
}

pub fn pick_file(owner: isize) -> Option<PathBuf> {
    let mut path = vec![0u16; 32768];
    let filter: Vec<_> = "GGUF model\0*.gguf\0All files\0*.*\0\0"
        .encode_utf16()
        .collect();
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner as _,
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        lpstrFilter: filter.as_ptr(),
        Flags: OFN_FILEMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT
            | OFN_HIDEREADONLY
            | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return None;
    }
    Some(OsString::from_wide(&path[..path.iter().position(|x| *x == 0)?]).into())
}

// Where an install reads its bytes from.
pub enum Source {
    Registry(String),
    Url(String),
    File(PathBuf),
}

struct Transfer {
    label: String,
    bytes: u64,
    done: Arc<AtomicU64>,
    custom: Option<CustomModel>,
    result: mpsc::Receiver<Result<(), String>>,
}
#[derive(Default)]
pub struct Catalog {
    pub folder: PathBuf,
    pub ready: [bool; MODELS.len()],
    pub note: String,
    // Set once when a custom download verifies; the UI commits it to the library.
    pub finished_custom: Option<CustomModel>,
    task: Option<Transfer>,
    // Catalog models still to install.
    queue: Vec<usize>,
    removing: Option<mpsc::Receiver<Result<(), String>>>,
}
impl Catalog {
    /// Install every catalog model that is missing, one after the other.
    pub fn start_all(&mut self) {
        self.queue = (0..MODELS.len())
            .filter(|&i| !self.ready[i])
            .rev()
            .collect();
        self.next_queued();
    }
    fn next_queued(&mut self) {
        while !self.running()
            && let Some(i) = self.queue.pop()
        {
            self.start(i, None);
        }
    }
    /// Delete a model file once nothing has it open any more.
    pub fn remove(&mut self, file: String) {
        let (tx, result) = mpsc::channel();
        let path = self.folder.join(&file);
        self.queue.clear();
        std::thread::spawn(move || {
            let mut gone = Ok(());
            for _ in 0..50 {
                gone = fs::remove_file(&path);
                match &gone {
                    Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    _ => break,
                }
            }
            let _ = tx.send(match gone {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            });
        });
        self.removing = Some(result);
    }
    pub fn refresh(&mut self) {
        self.ready = MODELS.map(|m| self.has(m.file, m.bytes));
    }
    pub fn has(&self, file: &str, bytes: u64) -> bool {
        fs::metadata(self.folder.join(file))
            .is_ok_and(|f| f.is_file() && (bytes == 0 || f.len() == bytes))
    }
    pub fn running(&self) -> bool {
        self.task.is_some()
    }
    pub fn start(&mut self, id: usize, source: Option<PathBuf>) {
        if self.running() || self.ready[id] {
            return;
        }
        let m = MODELS[id];
        let digest = m.digest();
        let source = match source {
            Some(p) => Source::File(p),
            None => Source::Registry(format!(
                "https://registry.ollama.ai/v2/{}/blobs/sha256:{digest}",
                m.family
            )),
        };
        self.spawn(
            m.name.into(),
            m.file.into(),
            m.bytes,
            Some(digest),
            source,
            None,
        );
    }
    pub fn recognition_ready(&self) -> bool {
        self.has(SPEECH_FILE, SPEECH_BYTES)
    }
    pub fn speech_ready(&self) -> bool {
        self.recognition_ready() && self.has("kokoro/model.onnx", 0)
    }
    // Installs what calls still need, one part at a time; `poll` starts the next.
    pub fn start_speech(&mut self) {
        if self.running() || self.speech_ready() {
            return;
        }
        let (label, file, bytes, digest, url) = if self.has(SPEECH_FILE, SPEECH_BYTES) {
            (VOICES, VOICE_FILE, VOICE_BYTES, VOICE_DIGEST, VOICE_URL)
        } else {
            (SPEECH, SPEECH_FILE, SPEECH_BYTES, SPEECH_DIGEST, SPEECH_URL)
        };
        self.spawn(
            label.into(),
            file.into(),
            bytes,
            Some(digest.into()),
            Source::Url(url.into()),
            None,
        );
    }
    // Add a user-chosen GGUF from a URL or local file. No digest to verify against.
    pub fn start_custom(&mut self, model: CustomModel, source: Source) {
        if self.running() {
            return;
        }
        let (file, bytes) = (model.file.clone(), model.bytes);
        self.spawn(model.name.clone(), file, bytes, None, source, Some(model));
    }
    fn spawn(
        &mut self,
        label: String,
        file: String,
        bytes: u64,
        digest: Option<String>,
        source: Source,
        custom: Option<CustomModel>,
    ) {
        let (tx, result) = mpsc::channel();
        let folder = self.folder.clone();
        let done = Arc::new(AtomicU64::new(0));
        self.task = Some(Transfer {
            label,
            bytes,
            done: done.clone(),
            custom,
            result,
        });
        self.note.clear();
        std::thread::spawn(move || {
            let answer = install(&folder, &file, bytes, digest, source, &done)
                .and_then(|()| match file == VOICE_FILE {
                    true => unpack(&folder),
                    false => Ok(()),
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(answer);
        });
    }
    pub fn poll(&mut self, ctx: &eframe::egui::Context) {
        if let Some(Ok(r)) = self.removing.as_ref().map(mpsc::Receiver::try_recv) {
            self.note = match r {
                Ok(()) => "Model removed.".into(),
                Err(e) => format!("Could not remove the model: {e}"),
            };
            self.removing = None;
            self.refresh();
        }
        if self.removing.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        let mut next = false;
        if let Some(t) = &self.task {
            match t.result.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    let seen = t.done.load(Ordering::Relaxed);
                    self.note = match t.bytes {
                        0 => format!("Installing {}   ·   {:.0} MB", t.label, seen as f64 / 1e6),
                        total => format!("Installing {}   ·   {}%", t.label, 100 * seen / total),
                    };
                    ctx.request_repaint_after(Duration::from_millis(160));
                    return;
                }
                Ok(Ok(())) => {
                    next = t.label == SPEECH;
                    self.note = format!("{} verified and installed.", t.label);
                    self.finished_custom = t.custom.clone();
                }
                Ok(Err(e)) => {
                    self.queue.clear();
                    self.note = e;
                }
                Err(_) => self.note = "Installer stopped.".into(),
            }
            self.task = None;
            self.refresh();
            if next {
                self.start_speech();
            }
            self.next_queued();
        }
    }
}
// Unpack the verified voice archive. The folder appears only once complete.
fn unpack(folder: &Path) -> io::Result<()> {
    let (archive, temp) = (folder.join(VOICE_FILE), folder.join("kokoro.part"));
    fs::create_dir_all(&temp)?;
    let status = Command::new(r"C:\Windows\System32\tar.exe")
        .args(["--strip-components", "1", "--exclude", "*-zh.*"])
        .args([
            "--exclude",
            "*/dict",
            "--exclude",
            "*/espeak-ng-data",
            "-xf",
        ])
        .arg(&archive)
        .arg("-C")
        .arg(&temp)
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = fs::remove_file(&archive);
    if !status?.success() {
        return Err(io::Error::other(
            "Could not unpack the voices. Check disk space.",
        ));
    }
    fs::rename(temp, folder.join(VOICE_DIR))
}
// The only network action is a user-confirmed weight download. No chat data,
// application settings, headers, or user-supplied URLs enter the command.
fn install(
    folder: &Path,
    file: &str,
    bytes: u64,
    digest: Option<String>,
    source: Source,
    done: &AtomicU64,
) -> io::Result<()> {
    let target = folder.join(file);
    if target.try_exists()? {
        return Err(io::Error::other(
            "A file already exists at the destination. No changes made.",
        ));
    }
    let temp = folder.join(format!("{file}.{}.part", std::process::id()));
    let mut out = File::create_new(&temp)?;
    let expect = digest.as_deref();
    let size = (bytes > 0).then_some(bytes);
    let result = (|| {
        match source {
            Source::File(path) => {
                let input = File::open(path)?;
                if let Some(bytes) = size
                    && input.metadata()?.len() != bytes
                {
                    return Err(io::Error::other(
                        "Wrong file size. Choose the exact catalog release.",
                    ));
                }
                copy_checked(input, &mut out, size, expect, done)?;
            }
            Source::Registry(url) | Source::Url(url) => {
                let mut child = Command::new(r"C:\Windows\System32\curl.exe")
                    .args([
                        "-q",
                        "--fail",
                        "--silent",
                        "--location",
                        "--proto",
                        "=https",
                        "--proto-redir",
                        "=https",
                        "--connect-timeout",
                        "20",
                        "--max-time",
                        "7200",
                        &url,
                    ])
                    .creation_flags(0x08000000)
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()?;
                let copy = copy_checked(child.stdout.take().unwrap(), &mut out, size, expect, done);
                if copy.is_err() {
                    let _ = child.kill();
                }
                let status = child.wait()?;
                copy?;
                if !status.success() {
                    return Err(io::Error::other(
                        "Download failed. Try again or use a local file.",
                    ));
                }
            }
        }
        out.sync_all()?;
        drop(out);
        // Never overwrite another file if the destination appeared during transfer.
        use std::os::windows::ffi::OsStrExt;
        let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        let from = wide(&temp);
        let to = wide(&target);
        if unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileW(from.as_ptr(), to.as_ptr()) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    })();
    let _ = fs::remove_file(&temp);
    result
}
fn copy_checked(
    mut input: impl Read,
    output: &mut impl Write,
    size: Option<u64>,
    expected: Option<&str>,
    done: &AtomicU64,
) -> io::Result<()> {
    let mut hash = Sha256::new();
    let mut buf = vec![0; 1024 * 1024];
    let mut count = 0;
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        if let Some(size) = size
            && count > size
        {
            return Err(io::Error::other("Unexpected model size."));
        }
        if expected.is_some() {
            hash.update(&buf[..n]);
        }
        output.write_all(&buf[..n])?;
        done.store(count, Ordering::Relaxed);
    }
    if count == 0 {
        return Err(io::Error::other(
            "Nothing was downloaded. Check the URL or file.",
        ));
    }
    if let Some(size) = size
        && count != size
    {
        return Err(io::Error::other(
            "Incomplete or unverified model. Installation cancelled.",
        ));
    }
    if let Some(expected) = expected {
        let ok = expected.len() == 64
            && hash
                .finalize()
                .iter()
                .zip(expected.as_bytes().as_chunks::<2>().0)
                .all(|(byte, hex)| {
                    std::str::from_utf8(hex)
                        .ok()
                        .and_then(|s| u8::from_str_radix(s, 16).ok())
                        == Some(*byte)
                });
        if !ok {
            return Err(io::Error::other(
                "Incomplete or unverified model. Installation cancelled.",
            ));
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Downloads the optional 0.99 GB catalog model and verifies it"]
    fn download_and_verify() {
        let path =
            std::env::temp_dir().join(format!("emancipated-download-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        let m = MODELS[5];
        let done = AtomicU64::new(0);
        let url = format!(
            "https://registry.ollama.ai/v2/{}/blobs/sha256:{}",
            m.family,
            m.digest()
        );
        install(
            &path,
            m.file,
            m.bytes,
            Some(m.digest()),
            Source::Registry(url),
            &done,
        )
        .unwrap();
        assert_eq!(done.load(Ordering::Relaxed), m.bytes);
        fs::remove_file(path.join(m.file)).unwrap();
        fs::remove_dir(path).unwrap();
    }
    #[test]
    #[ignore = "Downloads the 500 MB speech models and verifies them"]
    fn download_speech() {
        let folder =
            std::env::temp_dir().join(format!("emancipated-speech-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let mut c = Catalog {
            folder: folder.clone(),
            ..Default::default()
        };
        c.start_speech();
        while c.running() {
            std::thread::sleep(Duration::from_millis(100));
            c.poll(&Default::default());
        }
        assert!(c.speech_ready(), "{}", c.note);
        let mut names: Vec<_> = fs::read_dir(folder.join(VOICE_DIR))
            .unwrap()
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        println!("{names:?}");
        assert_eq!(
            fs::read_dir(&folder).unwrap().count(),
            2,
            "nothing left over"
        );
        fs::remove_dir_all(folder).unwrap();
    }
    #[test]
    fn installer_verifies_before_activating() {
        for m in MODELS {
            assert_eq!(m.digest().len(), 64);
        }
        let path = std::env::temp_dir().join(format!("emancipated-catalog-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        let src = path.join("test");
        let done = AtomicU64::new(0);
        let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        fs::write(&src, b"bad").unwrap();
        assert!(
            install(
                &path,
                "m.gguf",
                3,
                Some(digest.into()),
                Source::File(src.clone()),
                &done
            )
            .is_err()
        );
        assert!(!path.join("m.gguf").exists());
        fs::write(&src, b"abc").unwrap();
        install(
            &path,
            "m.gguf",
            3,
            Some(digest.into()),
            Source::File(src.clone()),
            &done,
        )
        .unwrap();
        assert_eq!(fs::read(path.join("m.gguf")).unwrap(), b"abc");
        assert!(
            install(
                &path,
                "m.gguf",
                3,
                Some(digest.into()),
                Source::File(src.clone()),
                &done
            )
            .is_err()
        );
        // A custom install accepts any bytes (no digest, unknown size).
        install(
            &path,
            "custom.gguf",
            0,
            None,
            Source::File(src.clone()),
            &done,
        )
        .unwrap();
        assert_eq!(fs::read(path.join("custom.gguf")).unwrap(), b"abc");
        fs::remove_file(src).unwrap();
        fs::remove_file(path.join("m.gguf")).unwrap();
        fs::remove_file(path.join("custom.gguf")).unwrap();
        fs::remove_dir(path).unwrap();
    }
}
