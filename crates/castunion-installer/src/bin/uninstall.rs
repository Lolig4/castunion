//! castunion-uninstall.exe: takes castunion off this Windows again.  `--quiet` asks nothing.

use castunion_installer::{ask, base, edit_path, pause, reg, step, var, Result};
use std::fs;
use std::path::Path;
use std::process::Command;

fn main() {
    let quiet = std::env::args()
        .skip(1)
        .any(|a| a == "--quiet" || a == "/S");
    if !quiet && !ask("Remove castunion from this computer?", true) {
        return;
    }
    let code = match uninstall() {
        Ok(()) => {
            println!("\ncastunion is removed.");
            0
        }
        Err(e) => {
            eprintln!("\ncastunion could not be removed: {e}");
            1
        }
    };
    pause(quiet);
    std::process::exit(code);
}

fn remove(path: &Path) {
    let gone = if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    if let Err(e) = gone {
        if path.exists() {
            println!("  {} stays: {e}", path.display());
        }
    }
}

fn uninstall() -> Result {
    let base = base()?;
    let bin = base.join("bin");
    if bin.exists() {
        // a program that still runs can't be deleted: move it aside first
        let away = base.join("bin-removed");
        let _ = fs::remove_dir_all(&away);
        let mut moved = fs::rename(&bin, &away);
        for _ in 0..10 {
            if moved.is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
            moved = fs::rename(&bin, &away);
        }
        moved.map_err(|_| {
            "castunion is still running. Close all its windows and try again.".to_owned()
        })?;
        step("Program");
        remove(&away);
    }

    step("PATH");
    edit_path(&bin.to_string_lossy(), false);

    reg(&["delete", castunion_installer::APP_KEY, "/f"]);

    // This program can't delete itself while it runs: a moment later cmd does, and the folder if empty
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    if me.starts_with(&base) {
        let line = format!(
            "ping -n 3 127.0.0.1 >nul & del /q \"{}\" & rmdir \"{}\"",
            me.display(),
            base.display()
        );
        let mut cmd = Command::new("cmd");
        cmd.args(["/d", "/c", &line]);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
        let _ = cmd.spawn();
    }
    let _ = var("USERPROFILE");
    Ok(())
}
