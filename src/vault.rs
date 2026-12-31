use crate::catalog::CustomModel;
use crate::engine::Turn;
use crate::learned::Learned;
use crate::project::Project;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
use zeroize::{Zeroize, Zeroizing};

#[derive(Default, Serialize, Deserialize)]
pub struct Library {
    #[serde(default)]
    pub notebook: crate::notebook::Notebook,
    #[serde(default)]
    pub vocabulary: String,
    #[serde(default)]
    pub free_personal: bool,
    #[serde(default)]
    pub examples: String,

    #[serde(default)]
    pub light: bool,
    #[serde(default)]
    pub follow_system: bool,
    pub chats: Vec<Chat>,
    pub memory: String,
    pub model: usize,
    pub effort: usize,
    #[serde(default)]
    pub custom: Vec<CustomModel>,
    // Agent mode runs every action without asking. Off means confirm each one.
    #[serde(default)]
    pub auto: bool,
    // Calls record only while a key or button is held.
    #[serde(default)]
    pub push_to_talk: bool,
    // Index into voice::VOICES.
    #[serde(default)]
    pub voice: usize,
    // What runs Freebird: a place in freebird::CLOUD, or LOCAL plus a model.
    #[serde(default)]
    pub brain: usize,
    // What Freebird has picked up from the user's tasks.
    #[serde(default)]
    pub learned: Learned,
    // Freebird starts with the microphone on.
    #[serde(default)]
    pub free_mic: bool,
    #[serde(default)]
    pub projects: Vec<Project>,
    // What models call the user. Empty for nothing.
    #[serde(default)]
    pub nickname: String,
    // The user's own note also goes to Claude and ChatGPT.
    #[serde(default)]
    pub share_memory: bool,
    // Chats do not add to the memory.
    #[serde(default)]
    pub no_learning: bool,
    // Freebird was started before, so it needs no introduction.
    #[serde(default)]
    pub free_ready: bool,
    // The first-run window has been shown.
    #[serde(default)]
    pub welcomed: bool,
}
#[derive(Default, Serialize, Deserialize)]
pub struct Chat {
    #[serde(default)]
    pub id: u64,
    #[serde(default)]
    pub pending: std::collections::VecDeque<String>,

    pub title: String,
    pub turns: Vec<Turn>,
    #[serde(default)]
    pub agent: bool,
    // The agent's working directory. Empty means the user's home folder.
    #[serde(default)]
    pub cwd: String,
    // The id of the project it belongs to, or 0.
    #[serde(default)]
    pub project: u64,
    // How many of its turns the memory has already looked at.
    #[serde(default)]
    pub noted: usize,
}
pub struct Vault {
    dir: PathBuf,
    _guard: File,
}
fn protect(input: &[u8], encrypt: bool) -> io::Result<Zeroizing<Vec<u8>>> {
    let data = CRYPT_INTEGER_BLOB {
        cbData: input.len().try_into().map_err(io::Error::other)?,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // Use current-user DPAPI. Never pass CRYPTPROTECT_LOCAL_MACHINE.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &data,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &data,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let bytes = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let result = Zeroizing::new(bytes.to_vec());
        bytes.zeroize();
        LocalFree(out.pbData.cast());
        Ok(result)
    }
}
impl Vault {
    pub fn open(folder: &Path) -> io::Result<(Self, Library)> {
        fs::create_dir_all(folder)?;
        let guard = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(folder.join("instance.lock"))?;
        guard.try_lock()?;
        let this = Self {
            dir: folder.into(),
            _guard: guard,
        };
        let path = folder.join("library.vault");
        let library = if path.try_exists()? {
            let bytes = protect(&fs::read(path)?, false)?;
            serde_json::from_slice(&bytes)?
        } else {
            Library {
                model: 1,
                ..Default::default()
            }
        };
        Ok((this, library))
    }
    pub fn save(&self, library: &Library) -> io::Result<()> {
        let plain = Zeroizing::new(serde_json::to_vec(library)?);
        let sealed = protect(&plain, true)?;
        let tmp = self.dir.join("write.tmp");
        let mut f = File::create(&tmp)?;
        f.write_all(&sealed)?;
        f.sync_all()?;
        drop(f);
        fs::rename(tmp, self.dir.join("library.vault"))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encrypted_atomic_roundtrip() {
        let path = std::env::temp_dir().join(format!("emancipated-test-{}", std::process::id()));
        let (v, mut l) = Vault::open(&path).unwrap();
        assert!(Vault::open(&path).is_err());
        v.save(&l).unwrap();
        l.memory = "secret sample".into();
        l.chats.push(Chat {
            title: "Sample".into(),
            turns: vec![Turn {
                user: "secret prompt".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        v.save(&l).unwrap();
        drop(v);
        let mut bytes = fs::read(path.join("library.vault")).unwrap();
        assert!(!bytes.windows(6).any(|w| w == b"secret"));
        assert_eq!(Vault::open(&path).unwrap().1.memory, "secret sample");
        let end = bytes.len() - 1;
        bytes[end] ^= 1;
        assert!(protect(&bytes, false).is_err());
        fs::remove_file(path.join("library.vault")).unwrap();
        fs::remove_file(path.join("instance.lock")).unwrap();
        fs::remove_dir(path).unwrap();
    }
}
