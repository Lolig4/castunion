//! The programs castunion-install.exe carries come from the folder CASTUNION_PAYLOAD, which
//! `cargo xtask package windows` fills.  Without it they are empty and the installer says so.

use std::path::PathBuf;

const FILES: [&str; 2] = ["castunion.exe", "castunion-uninstall.exe"];

fn main() {
    println!("cargo:rerun-if-env-changed=CASTUNION_PAYLOAD");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let payload = std::env::var_os("CASTUNION_PAYLOAD").map(PathBuf::from);
    for name in FILES {
        let data = match &payload {
            Some(dir) => {
                let file = dir.join(name);
                println!("cargo:rerun-if-changed={}", file.display());
                std::fs::read(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
            }
            None => Vec::new(),
        };
        std::fs::write(out.join(name), data).expect("OUT_DIR is writable");
    }
}
