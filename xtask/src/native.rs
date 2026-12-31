//! The packages of Windows and macOS.  macOS is built on macOS; Windows on Windows, or on Linux
//! in a container with MinGW (package.rs), for x86_64-pc-windows-gnu and linked statically.
//!
//! Windows: castunion-install.exe, one file with everything in it, which also puts an uninstaller
//! in place and lists CastUnion under the installed apps; and the same program as a zip.
//! macOS: a .pkg that puts castunion in /usr/local, and the same program as a tar.gz.

use crate::{cargo, copy, fresh_dir, install, out_dir, sh, Result};
use std::path::Path;
use std::process::Command;

/// With CASTUNION_CACHE (the GitHub workflow sets it) cargo builds into that folder, which is kept.
fn cache_target() -> Result {
    if let Ok(dir) = std::env::var("CASTUNION_CACHE") {
        let dir = std::path::absolute(dir).map_err(|e| e.to_string())?;
        std::env::set_var("CARGO_TARGET_DIR", dir.join("target"));
    }
    Ok(())
}

/// On Linux: Windows programs with MinGW, everything linked in, so they need no DLL of it.
fn cross_to_windows() {
    if cfg!(windows) {
        return;
    }
    let flags = "-C target-feature=+crt-static -C link-arg=-static";
    for (k, v) in [
        ("CARGO_BUILD_TARGET", "x86_64-pc-windows-gnu"),
        (
            "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER",
            "x86_64-w64-mingw32-gcc",
        ),
        ("CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS", flags),
        ("CC_x86_64_pc_windows_gnu", "x86_64-w64-mingw32-gcc"),
        ("CXX_x86_64_pc_windows_gnu", "x86_64-w64-mingw32-g++"),
        ("AR_x86_64_pc_windows_gnu", "x86_64-w64-mingw32-ar"),
    ] {
        std::env::set_var(k, v);
    }
}

pub fn windows(root: &Path, dist: &Path) -> Result {
    cache_target()?;
    cross_to_windows();
    println!("== windows");
    let built = install::castunion(root)?;
    let installer = |bin: &str| {
        let mut c = cargo();
        c.args([
            "build",
            "--release",
            "--locked",
            "-p",
            "castunion-installer",
            "--bin",
            bin,
        ])
        .current_dir(root);
        c
    };
    sh(&mut installer("castunion-uninstall"))?;

    // What the installer carries: build.rs of castunion-installer takes it from here
    let release = out_dir(root);
    let payload = root.join("target/package/windows/payload");
    fresh_dir(&payload)?;
    copy(&built, &payload.join("castunion.exe"))?;
    copy(
        &release.join("castunion-uninstall.exe"),
        &payload.join("castunion-uninstall.exe"),
    )?;
    sh(installer("castunion-install").env("CASTUNION_PAYLOAD", &payload))?;
    copy(
        &release.join("castunion-install.exe"),
        &dist.join("castunion-install-windows-x86_64.exe"),
    )?;

    // The zip, for those without an installer
    let pack = root.join("target/package/windows/zip");
    fresh_dir(&pack.join("castunion"))?;
    copy(&built, &pack.join("castunion/castunion.exe"))?;
    install::docs(root, &pack.join("castunion"))?;
    let zip = dist.join("castunion-windows-x86_64.zip");
    let _ = std::fs::remove_file(&zip);
    if cfg!(windows) {
        // the tar of Windows makes zips
        let tar = std::env::var_os("SystemRoot")
            .map_or("tar".into(), |r| Path::new(&r).join("System32/tar.exe"));
        sh(Command::new(tar)
            .args(["-a", "-cf"])
            .arg(&zip)
            .arg("castunion")
            .current_dir(&pack))
    } else {
        sh(Command::new("zip")
            .arg("-qr")
            .arg(&zip)
            .arg("castunion")
            .current_dir(&pack))
    }
}

pub fn macos(root: &Path, dist: &Path, ver: &str) -> Result {
    if cfg!(not(target_os = "macos")) {
        return Err("the macOS package is built on macOS".into());
    }
    cache_target()?;
    println!("== macos");
    let pkgroot = root.join("target/package/macos/root");
    fresh_dir(&pkgroot)?;
    install::run(&[
        "--destdir".into(),
        pkgroot.to_string_lossy().into_owned(),
        "--prefix".into(),
        "/usr/local".into(),
    ])?;
    let program = pkgroot.join("usr/local/bin/castunion");
    sh(Command::new(&program).arg("--version"))?;
    let arch = std::env::consts::ARCH;
    sh(Command::new("pkgbuild")
        .arg("--root")
        .arg(&pkgroot)
        .args([
            "--identifier",
            "io.github.lolig4.castunion",
            "--version",
            ver,
        ])
        .args(["--install-location", "/"])
        .arg(dist.join(format!("castunion-macos-{arch}.pkg"))))?;

    // The same program without a package, for install.sh
    let pack = root.join("target/package/macos/tar");
    fresh_dir(&pack.join("castunion"))?;
    copy(&program, &pack.join("castunion/castunion"))?;
    install::docs(root, &pack.join("castunion"))?;
    sh(Command::new("tar")
        .arg("-czf")
        .arg(dist.join(format!("castunion-macos-{arch}.tar.gz")))
        .arg("castunion")
        .current_dir(&pack))
}
