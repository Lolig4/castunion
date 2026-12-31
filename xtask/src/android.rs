//! The APK, by the Gradle build in android/.
//!
//! With ANDROID_KEYSTORE_FILE, ANDROID_KEYSTORE_PASSWORD, ANDROID_KEY_ALIAS and
//! ANDROID_KEY_PASSWORD it is signed with the key of the releases, else with the debug key.

use crate::{copy, sh, Result};
use std::path::Path;
use std::process::Command;

pub fn package(root: &Path, dist: &Path) -> Result {
    println!("== android");
    if std::env::var_os("ANDROID_KEYSTORE_FILE").is_none() {
        println!(
            "no ANDROID_KEYSTORE_FILE: signed with the debug key, so not an update of a release"
        );
    }
    let dir = root.join("android");
    let gradlew = dir.join(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "gradlew"
    });
    let mut build = Command::new(gradlew);
    build
        .args([":app:assembleRelease", "--console=plain"])
        .current_dir(&dir);
    // Forward the decrypted bundled manifest (prepare_certs set this) as a Gradle property, so it
    // reaches cargo-ndk reliably even through a reused Gradle daemon with a stale environment.
    if let Some(f) = std::env::var_os("CASTUNION_CERTS_FILE") {
        let p = Path::new(&f);
        if p.is_file() {
            build.arg(format!("-PcastunionCertsFile={}", p.display()));
        }
    }
    sh(&mut build)?;
    copy(
        &dir.join("app/build/outputs/apk/release/app-release.apk"),
        &dist.join("castunion-android.apk"),
    )
}
