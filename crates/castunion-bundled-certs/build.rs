//! Embeds a `certs.json` at build time *only* when `CASTUNION_CERTS_FILE` points at a
//! non-empty file (the release pipeline decrypts `packaging/certs.json.xz.enc` into one and
//! sets this). A plain `cargo build` leaves the env unset, so nothing is embedded and
//! `bundled()` returns `None` — identical to the behaviour before this crate existed.

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-env-changed=CASTUNION_CERTS_FILE");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let body = match std::env::var_os("CASTUNION_CERTS_FILE") {
        Some(p) if !p.is_empty() && Path::new(&p).metadata().is_ok_and(|m| m.len() > 0) => {
            let path = std::path::absolute(&p).expect("CASTUNION_CERTS_FILE path");
            println!("cargo:rerun-if-changed={}", path.display());
            format!("Some(include_bytes!(r{0}\"{1}\"{0}))", "#", path.display())
        }
        _ => "None".to_string(),
    };
    std::fs::write(
        out.join("bundled.rs"),
        format!("pub(crate) static BUNDLED: Option<&[u8]> = {body};\n"),
    )
    .expect("write bundled.rs");
}
