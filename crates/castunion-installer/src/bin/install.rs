//! castunion-install.exe: puts castunion on this Windows, for this user, without admin rights.
//! Run it again to update or repair.  `--quiet` asks nothing and doesn't wait at the end.

use castunion_installer::{base, edit_path, pause, reg, step, Result, APP_KEY};
use std::fs;

const CASTUNION: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/castunion.exe"));
const UNINSTALL: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/castunion-uninstall.exe"));
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let quiet = args.iter().any(|a| a == "--quiet" || a == "/S");
    println!("castunion {VERSION}\n");
    let code = match install() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("\nThe installation did not finish: {e}");
            1
        }
    };
    pause(quiet);
    std::process::exit(code);
}

fn install() -> Result {
    if CASTUNION.is_empty() {
        return Err("this installer was built without its program: build it with cargo xtask package windows".into());
    }
    let base = base()?;
    let bin = base.join("bin");
    fs::create_dir_all(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;

    step("Program");
    let exe = bin.join("castunion.exe");
    // a running program can be replaced, but not overwritten
    let _ = fs::remove_file(&exe);
    fs::write(&exe, CASTUNION).map_err(|e| format!("{}: {e}", exe.display()))?;
    let uninstaller = base.join("castunion-uninstall.exe");
    fs::write(&uninstaller, UNINSTALL).map_err(|e| format!("{}: {e}", uninstaller.display()))?;

    step("PATH");
    edit_path(&bin.to_string_lossy(), true);

    step("Listing castunion under the installed apps");
    let size = ((CASTUNION.len() + UNINSTALL.len()) / 1024).to_string();
    let uninstall = format!("\"{}\"", uninstaller.display());
    let values: [(&str, &str, &str); 7] = [
        ("DisplayName", "REG_SZ", "CastUnion"),
        ("DisplayVersion", "REG_SZ", VERSION),
        ("Publisher", "REG_SZ", "Lolig4"),
        ("InstallLocation", "REG_SZ", &base.to_string_lossy()),
        ("UninstallString", "REG_SZ", &uninstall),
        ("EstimatedSize", "REG_DWORD", &size),
        ("NoModify", "REG_DWORD", "1"),
    ];
    for (name, kind, value) in values {
        if !reg(&["add", APP_KEY, "/v", name, "/t", kind, "/d", value, "/f"]) {
            println!("  could not write {name}");
        }
    }

    println!("\ncastunion is installed. Open a new terminal and type: castunion");
    Ok(())
}
