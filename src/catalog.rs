//! Append-only model IDs: the vault stores the index of each model.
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

#[derive(Clone, Copy)]
pub struct Model {
    pub name: &'static str,
    pub file: &'static str,
    pub detail: &'static str,
    pub bytes: u64,
    family: &'static str,
    extra: Option<&'static str>,
}
impl fmt::Display for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name)
    }
}
pub const MODELS: [Model; 10] = [
    Model {
        name: "Qwen3 4B",
        file: "qwen3-4b.gguf",
        detail: "Fast reasoning",
        bytes: 2497280480,
        family: "library/qwen3",
        extra: None,
    },
    Model {
        name: "Qwen3 8B",
        file: "qwen3-8b.gguf",
        detail: "General purpose + reasoning",
        bytes: 5225374496,
        family: "library/qwen3",
        extra: None,
    },
    Model {
        name: "Phi-4 Mini",
        file: "phi4-mini.gguf",
        detail: "Instructions and writing",
        bytes: 2491874624,
        family: "library/phi4-mini",
        extra: None,
    },
    Model {
        name: "Qwen2.5-Coder 7B",
        file: "qwen2.5-coder-7b.gguf",
        detail: "Programming and code review",
        bytes: 4683074048,
        family: "library/qwen2.5-coder",
        extra: None,
    },
    Model {
        name: "SmolLM2 1.7B",
        file: "smollm2-1.7b.gguf",
        detail: "Lightweight chat",
        bytes: 1820414656,
        family: "library/smollm2",
        extra: None,
    },
    Model {
        name: "Qwen2.5 1.5B",
        file: "qwen2.5-1.5b.gguf",
        detail: "Compact multilingual chat",
        bytes: 986048512,
        family: "library/qwen2.5",
        extra: Some("183715c435899236895da3869489cc30ac241476b4971a20285b1a462818a5b4"),
    },
    Model {
        name: "Qwen2.5 7B",
        file: "qwen2.5-7b.gguf",
        detail: "Multilingual writing",
        bytes: 4683073952,
        family: "library/qwen2.5",
        extra: Some("2bada8a7450677000f678be90653b85d364de7db25eb5ea54136ada5f3933730"),
    },
    Model {
        name: "Qwen3 8B Uncensored",
        file: "qwen3-8b-abliterated.gguf",
        detail: "No refusals · general purpose + reasoning",
        bytes: 5027779392,
        family: "huihui_ai/qwen3-abliterated",
        extra: None,
    },
    Model {
        name: "Qwen2.5-Coder 7B Uncensored",
        file: "qwen2.5-coder-7b-abliterated.gguf",
        detail: "No refusals · programming and exploit analysis",
        bytes: 4683074080,
        family: "huihui_ai/qwen2.5-coder-abliterate",
        extra: None,
    },
    Model {
        name: "Foundation-Sec 8B Uncensored",
        file: "foundation-sec-8b-abliterated.gguf",
        detail: "No refusals · cybersecurity knowledge",
        bytes: 4921462112,
        family: "huihui_ai/foundation-sec-abliterated",
        extra: None,
    },
];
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

struct Transfer {
    id: usize,
    done: Arc<AtomicU64>,
    result: mpsc::Receiver<Result<(), String>>,
}
#[derive(Default)]
pub struct Catalog {
    pub folder: PathBuf,
    pub ready: [bool; MODELS.len()],
    pub note: String,
    task: Option<Transfer>,
}
impl Catalog {
    pub fn refresh(&mut self) {
        self.ready = MODELS.map(|m| {
            fs::metadata(self.folder.join(m.file)).is_ok_and(|f| f.is_file() && f.len() == m.bytes)
        });
    }
    pub fn running(&self) -> bool {
        self.task.is_some()
    }
    pub fn start(&mut self, id: usize, source: Option<PathBuf>) {
        if self.running() || self.ready[id] {
            return;
        }
        let (tx, result) = mpsc::channel();
        let folder = self.folder.clone();
        let done = Arc::new(AtomicU64::new(0));
        self.task = Some(Transfer {
            id,
            done: done.clone(),
            result,
        });
        self.note.clear();
        std::thread::spawn(move || {
            let answer = install(&folder, MODELS[id], source, &done).map_err(|e| e.to_string());
            let _ = tx.send(answer);
        });
    }
    pub fn poll(&mut self, ctx: &eframe::egui::Context) {
        if let Some(t) = &self.task {
            let model = MODELS[t.id];
            match t.result.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    self.note = format!(
                        "Installing {model}   ·   {}%",
                        100 * t.done.load(Ordering::Relaxed) / model.bytes
                    );
                    ctx.request_repaint_after(Duration::from_millis(160));
                    return;
                }
                Ok(Ok(())) => self.note = format!("{model} verified and installed."),
                Ok(Err(e)) => self.note = e,
                Err(_) => self.note = "Installer stopped.".into(),
            }
            self.task = None;
            self.refresh();
        }
    }
}
// The only network action is a user-confirmed weight download. No chat data,
// application settings, headers, or user-supplied URLs enter the command.
fn install(
    folder: &Path,
    model: Model,
    source: Option<PathBuf>,
    done: &AtomicU64,
) -> io::Result<()> {
    let target = folder.join(model.file);
    if target.try_exists()? {
        return Err(io::Error::other(
            "A file already exists at the destination. No changes made.",
        ));
    }
    let temp = folder.join(format!("{}.{}.part", model.file, std::process::id()));
    let mut out = File::create_new(&temp)?;
    let result = (|| {
        let digest = model.digest();
        if let Some(path) = source {
            let file = File::open(path)?;
            if file.metadata()?.len() != model.bytes {
                return Err(io::Error::other(
                    "Wrong file size. Choose the exact catalog release.",
                ));
            }
            copy_checked(file, &mut out, model.bytes, &digest, done)?;
        } else {
            let url = format!(
                "https://registry.ollama.ai/v2/{}/blobs/sha256:{}",
                model.family, digest
            );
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
                    "3600",
                    &url,
                ])
                .creation_flags(0x08000000)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?;
            let copy = copy_checked(
                child.stdout.take().unwrap(),
                &mut out,
                model.bytes,
                &digest,
                done,
            );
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
    size: u64,
    expected: &str,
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
        if count > size {
            return Err(io::Error::other("Unexpected model size."));
        }
        hash.update(&buf[..n]);
        output.write_all(&buf[..n])?;
        done.store(count, Ordering::Relaxed);
    }
    if count != size
        || !hash
            .finalize()
            .iter()
            .zip(expected.as_bytes().as_chunks::<2>().0)
            .all(|(byte, hex)| {
                std::str::from_utf8(hex)
                    .ok()
                    .and_then(|s| u8::from_str_radix(s, 16).ok())
                    == Some(*byte)
            })
        || expected.len() != 64
    {
        return Err(io::Error::other(
            "Incomplete or unverified model. Installation cancelled.",
        ));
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
        let model = MODELS[5];
        let done = AtomicU64::new(0);
        install(&path, model, None, &done).unwrap();
        assert_eq!(done.load(Ordering::Relaxed), model.bytes);
        fs::remove_file(path.join(model.file)).unwrap();
        fs::remove_dir(path).unwrap();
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
        let m = Model {
            bytes: 3,
            extra: Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
            ..MODELS[0]
        };
        fs::write(&src, b"bad").unwrap();
        assert!(install(&path, m, Some(src.clone()), &done).is_err());
        assert!(!path.join(m.file).exists());
        fs::write(&src, b"abc").unwrap();
        install(&path, m, Some(src.clone()), &done).unwrap();
        assert_eq!(fs::read(path.join(m.file)).unwrap(), b"abc");
        assert!(install(&path, m, Some(src.clone()), &done).is_err());
        fs::remove_file(src).unwrap();
        fs::remove_file(path.join(m.file)).unwrap();
        fs::remove_dir(path).unwrap();
    }
}
