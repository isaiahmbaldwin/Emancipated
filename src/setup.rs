// Emancipated-Setup.exe is this program with Emancipated.zip added to its end:
// one file to download and double-click. Windows' own tar reads such a file.
use std::{env, fs, io, path::PathBuf, process::Command};

fn run() -> Result<(), String> {
    let local = env::var_os("LOCALAPPDATA").ok_or("Windows has no folder for your apps.")?;
    // Next to the install, so models move over without a second copy. It stays
    // after a failure, and running this again continues the downloads.
    let dir = PathBuf::from(local).join(r"Programs\Emancipated-setup");
    let me = env::current_exe().map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let windows = PathBuf::from(env::var_os("SystemRoot").ok_or("Windows was not found.")?);
    let unpacked = Command::new(windows.join(r"System32\tar.exe"))
        .arg("-xf")
        .arg(me)
        .args(["--strip-components", "1", "-C"])
        .arg(&dir)
        .status();
    if !unpacked.is_ok_and(|s| s.success()) {
        return Err("Could not unpack. Download the setup file again.".into());
    }
    // It explains its own failures.
    let done = Command::new(dir.join("Setup.cmd")).status();
    if done.map_err(|e| e.to_string())?.success() {
        let _ = fs::remove_dir_all(dir);
    }
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        println!("\n {e}\n\n Press Enter to close.");
        let _ = io::stdin().read_line(&mut String::new());
    }
}
