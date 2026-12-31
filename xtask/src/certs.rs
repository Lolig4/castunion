//! The bundled device-auth manifest (`certs.json`).
//!
//! `packaging/certs.json.gz.enc` is `certs.json`, gzip-compressed and then encrypted with
//! AES-256 (`openssl enc -aes-256-cbc -pbkdf2 -iter 240000 -salt`). The repository holds only
//! that encrypted blob; the passphrase lives in the `CERTS_JSON_PASSPHRASE` CI secret and is
//! handed to the build as `CASTUNION_CERTS_PASSPHRASE`.
//!
//! [`prepare`] decrypts it to `target/certs.json` and reports the path, which the caller puts
//! into `CASTUNION_CERTS_FILE` so `castunion-bundled-certs` embeds it. Without the passphrase
//! (a plain developer build) nothing is decrypted and nothing is embedded.

use crate::{root, sh, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

const ITER: &str = "240000";

/// The encrypted blob in the checkout.
pub fn blob(root: &Path) -> PathBuf {
    root.join("packaging/certs.json.gz.enc")
}

/// Decrypt + decompress the blob to `out`, world-readable (so a container's unprivileged build
/// user can read it through a bind mount). The passphrase is read from the environment, never
/// placed on a command line.
pub fn decrypt(blob: &Path, out: &Path, passphrase: &str) -> Result {
    let tmp = out.with_extension("json.gz");
    sh(Command::new("openssl")
        .args([
            "enc",
            "-d",
            "-aes-256-cbc",
            "-pbkdf2",
            "-iter",
            ITER,
            "-pass",
        ])
        .arg("env:CASTUNION_CERTS_PASSPHRASE")
        .arg("-in")
        .arg(blob)
        .arg("-out")
        .arg(&tmp)
        .env("CASTUNION_CERTS_PASSPHRASE", passphrase))
    .map_err(|e| format!("decrypting {}: {e} (wrong passphrase?)", blob.display()))?;
    let decompressed = std::fs::File::create(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let r = sh(Command::new("gzip")
        .args(["-dc"])
        .arg(&tmp)
        .stdout(decompressed));
    let _ = std::fs::remove_file(&tmp);
    r.map_err(|e| format!("decompressing to {}: {e}", out.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(out, std::fs::Permissions::from_mode(0o644));
    }
    Ok(())
}

/// The manifest to embed, if any:
/// - an explicit `CASTUNION_CERTS_FILE` pointing at an existing file wins (operator override);
/// - else, with `CASTUNION_CERTS_PASSPHRASE` set and the blob present, the decrypted blob;
/// - else `None` — a plain build embeds nothing.
pub fn prepare(root: &Path) -> Result<Option<PathBuf>> {
    if let Some(f) = std::env::var_os("CASTUNION_CERTS_FILE") {
        let p = PathBuf::from(&f);
        if !f.is_empty() && p.is_file() {
            return Ok(Some(p));
        }
    }
    let passphrase = match std::env::var("CASTUNION_CERTS_PASSPHRASE") {
        Ok(p) if !p.is_empty() => p,
        _ => return Ok(None),
    };
    let blob = blob(root);
    if !blob.is_file() {
        return Ok(None);
    }
    let out = root.join("target/certs.json");
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    decrypt(&blob, &out, &passphrase)?;
    Ok(Some(out))
}

/// `cargo xtask certs [OUT]` — decrypt the blob to OUT (default `target/certs.json`) and print
/// the path. Needs `CASTUNION_CERTS_PASSPHRASE`. Used by the Android build before cargo-ndk.
pub fn run(args: &[String]) -> Result {
    let root = root();
    let passphrase = std::env::var("CASTUNION_CERTS_PASSPHRASE")
        .ok()
        .filter(|p| !p.is_empty())
        .ok_or("CASTUNION_CERTS_PASSPHRASE is not set")?;
    let out = match args.first() {
        Some(p) => PathBuf::from(p),
        None => root.join("target/certs.json"),
    };
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    decrypt(&blob(&root), &out, &passphrase)?;
    println!("{}", out.display());
    Ok(())
}
