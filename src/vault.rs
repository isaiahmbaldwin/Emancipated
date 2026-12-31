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
    pub brave_alias: bool,
    #[serde(default)]
    pub free_voice: bool,
    #[serde(default)]
    pub hide_studio: bool,
    #[serde(default)]
    pub voice_chat_file: Option<String>,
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
    pub fn in_use(folder: &Path) -> bool {
        File::options()
            .read(true)
            .write(true)
            .open(folder.join("instance.lock"))
            .is_ok_and(|f| matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
    }

    // Only a startup preference. Never open an audio device during profile load.
    // Keep the preference user-bound, separate from a running session's mute state.
    pub fn set_voice_startup(&self, enabled: bool) -> io::Result<()> {
        let choice = if enabled {
            "local-chat:on"
        } else {
            "local-chat:off"
        };
        let tmp = self.dir.join("freebird-startup.tmp");
        fs::write(&tmp, protect(choice.as_bytes(), true)?)?;
        fs::rename(tmp, self.dir.join("freebird-startup.pref"))
    }

    fn voice_startup(&self, legacy: bool) -> bool {
        let path = self.dir.join("freebird-startup.pref");
        match fs::read(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => legacy,
            Ok(bytes) => protect(&bytes, false).is_ok_and(|v| v.as_slice() == b"local-chat:on"),
            _ => false,
        }
    }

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
            let mut data: Library = serde_json::from_slice(&bytes)?;
            data.free_voice = this.voice_startup(data.free_voice);
            data
        } else {
            if folder.join("freebird-startup.pref").exists() {
                this.set_voice_startup(false)?;
            }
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
    fn startup_preference_is_profile_scoped_and_fails_closed() {
        let path = std::env::temp_dir().join(format!("emancipated-optin-{}", std::process::id()));
        let (v, mut data) = Vault::open(&path).unwrap();
        assert!(!data.free_voice && Vault::in_use(&path));
        v.save(&data).unwrap();
        v.set_voice_startup(true).unwrap();
        drop(v);
        assert!(!Vault::in_use(&path));
        let (v, loaded) = Vault::open(&path).unwrap();
        assert!(loaded.free_voice);
        data.free_voice = true;
        v.save(&data).unwrap();
        v.set_voice_startup(false).unwrap();
        drop(v);
        let (v, loaded) = Vault::open(&path).unwrap();
        assert!(!loaded.free_voice);
        fs::write(path.join("freebird-startup.pref"), b"local-chat:on").unwrap();
        drop(v);
        assert!(!Vault::open(&path).unwrap().1.free_voice);
        fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn encrypted_atomic_roundtrip() {
        let path = std::env::temp_dir().join(format!("emancipated-test-{}", std::process::id()));
        let (v, mut l) = Vault::open(&path).unwrap();
        assert!(Vault::open(&path).is_err());
        v.save(&l).unwrap();
        l.memory = "secret sample".into();
        l.vocabulary = "pasivity|Passivity|pass iv ity".into();
        l.brave_alias = true;
        assert!(!l.hide_studio);
        l.hide_studio = true;
        l.free_voice = true;
        l.voice_chat_file = Some("fixture.gguf".into());
        l.examples = "garden => prefer blue".into();
        l.free_personal = true;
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
        assert!(!bytes.windows(8).any(|w| w == b"pasivity"));
        let (v, mut restored) = Vault::open(&path).unwrap();
        assert_eq!(restored.memory, "secret sample");
        assert!(restored.brave_alias && restored.free_personal);
        assert!(restored.hide_studio);
        assert!(restored.free_voice && restored.voice_chat_file.as_deref() == Some("fixture.gguf"));
        assert_eq!(
            crate::voice::correct("pasivity", &restored.vocabulary, false),
            "Passivity"
        );
        assert_eq!(restored.examples, l.examples);
        restored.vocabulary.clear();
        restored.examples.clear();
        restored.brave_alias = false;
        v.save(&restored).unwrap();
        drop(v);
        let (_, cleared) = Vault::open(&path).unwrap();
        assert!(
            !cleared.brave_alias && cleared.vocabulary.is_empty() && cleared.examples.is_empty()
        );
        let end = bytes.len() - 1;
        bytes[end] ^= 1;
        assert!(protect(&bytes, false).is_err());
        fs::remove_file(path.join("library.vault")).unwrap();
        fs::remove_file(path.join("instance.lock")).unwrap();
        fs::remove_dir(path).unwrap();
    }
}
