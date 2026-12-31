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
    sh(Command::new(gradlew)
        .args([":app:assembleRelease", "--console=plain"])
        .current_dir(&dir))?;
    copy(
        &dir.join("app/build/outputs/apk/release/app-release.apk"),
        &dist.join("castunion-android.apk"),
    )
}
