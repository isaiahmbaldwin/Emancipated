// Standard-user, fixed payload. A fresh version never overwrites installed files.
use std::{
    env, fs,
    io::{self, Write},
    path::PathBuf,
    process::Command,
};
fn main() -> io::Result<()> {
    let local = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?);
    let menu = PathBuf::from(env::var_os("APPDATA").ok_or(io::ErrorKind::NotFound)?)
        .join(r"Microsoft\Windows\Start Menu\Programs");
    let dst = local.join(r"Programs\Emancipated Chat\1.2.0-rc.1");
    println!(
        "Emancipated Chat + Studio 1.2.0-rc.1\nInstall for your Windows account in {}?\nNo model downloads or microphone access during installation. Type YES to continue.",
        dst.display()
    );
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    if answer.trim() != "YES" {
        return Ok(());
    }
    if dst.try_exists()? {
        return Err(io::Error::other("This version is already installed."));
    }
    fs::create_dir_all(dst.parent().unwrap())?;
    let tmp = dst.with_file_name(format!("stage-{}", std::process::id()));
    fs::create_dir(&tmp)?;
    for (name, bytes) in FILES {
        let file = tmp.join(name);
        fs::create_dir_all(file.parent().unwrap())?;
        let mut out = fs::File::create_new(file)?;
        out.write_all(bytes)?;
        out.sync_all()?;
    }
    fs::rename(&tmp, &dst)?;
    fs::create_dir_all(&menu)?;
    let link = menu.join("Emancipated Chat + Studio.lnk");
    if !link.try_exists()? {
        let shell = PathBuf::from(env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?)
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let ok=Command::new(shell).env("EM_CHAT_LINK",&link).env("EM_CHAT_DIR",&dst)
            .args(["-NoProfile","-NonInteractive","-Command",r#"$ErrorActionPreference='Stop';$l=(New-Object -ComObject WScript.Shell).CreateShortcut($env:EM_CHAT_LINK);$l.WorkingDirectory=$env:EM_CHAT_DIR;$l.TargetPath=Join-Path $env:EM_CHAT_DIR 'Emancipated-Chat.exe';$l.Save()"#]).status()?;
        if !ok.success() {
            return Err(io::Error::other(
                "Could not create the Start menu shortcut.",
            ));
        }
    }
    println!("Installed. Open Emancipated Chat + Studio from Start.");
    Ok(())
}
