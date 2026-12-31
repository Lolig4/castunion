//! Build and packaging commands: `cargo xtask help`.
//!
//! Only the standard library, so it starts quickly and needs nothing but cargo.

#![forbid(unsafe_code)]

mod android;
mod certs;
mod images;
mod install;
mod native;
mod package;
mod version;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

pub type Result<T = ()> = std::result::Result<T, String>;

const HELP: &str = "\
cargo xtask <command>

  install                            build castunion and put it into ~/.local/bin
  package [--ref REF] [KIND ...]     build the packages of this system and test-install them
                                     on Linux: arch, debian, fedora, windows in containers (default: all four)
                                     on Windows: the installer and the zip; on macOS: the .pkg
                                     everywhere: android, the APK (needs the Android SDK, NDK and cargo-ndk)
  package --local [--ref REF]        Linux: this system's own package, without a container
                                     (Fedora, Debian, Arch and distributions based on them)
  check-version [VERSION]            the tag fits the version in Cargo.toml; reminds of old build images
  update-images                      renew the compilers and libraries of the Linux package builds
  certs [OUT]                        decrypt the bundled certs.json (needs CASTUNION_CERTS_PASSPHRASE)
  install --destdir DIR [--prefix P] build castunion and lay it out there (used by the packages)
  debian-changelog                   debian/changelog for this version (used by the Debian package)

Containers need podman or docker.  Packages land in dist/.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (cmd, rest) = match args.split_first() {
        Some((c, r)) => (c.as_str(), r),
        None => ("help", &[][..]),
    };
    let done = match cmd {
        "certs" => certs::run(rest),
        "package" => prepare_certs().and_then(|()| package::run(rest)),
        "check-version" => version::check(rest.first().map(String::as_str)).and_then(|v| {
            println!("version {v}");
            images::remind()
        }),
        "update-images" => images::update(),
        "install" => prepare_certs().and_then(|()| install::run(rest)),
        "debian-changelog" => {
            version::current().map(|v| print!("{}", package::debian_changelog(&v)))
        }
        "help" | "-h" | "--help" => {
            println!("{HELP}");
            Ok(())
        }
        other => Err(format!("unknown command {other:?}\n\n{HELP}")),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Repository root.  Found at run time so that a moved checkout keeps working.
pub fn root() -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_default();
    cwd.ancestors()
        .find(|d| d.join("xtask/Cargo.toml").is_file())
        .map_or_else(
            || Path::new(env!("CARGO_MANIFEST_DIR")).join(".."),
            Path::to_path_buf,
        )
}

/// Decrypt the bundled certs.json (when a passphrase is available) and point the build at it
/// via `CASTUNION_CERTS_FILE`, so `castunion-bundled-certs` embeds it. A no-op on a plain
/// developer build with no passphrase set.
fn prepare_certs() -> Result {
    if let Some(path) = certs::prepare(&root())? {
        std::env::set_var("CASTUNION_CERTS_FILE", path);
    }
    Ok(())
}

/// Run a command and fail unless it succeeds.
pub fn sh(cmd: &mut Command) -> Result {
    let name = cmd.get_program().to_string_lossy().into_owned();
    match cmd.status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("{name} failed ({s})")),
        Err(e) => Err(format!("cannot run {name}: {e}")),
    }
}

/// Run a command and return its trimmed standard output.
pub fn output(cmd: &mut Command) -> Result<String> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    let out = cmd
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("cannot run {name}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{name} failed ({})", out.status));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// True if the command runs and succeeds; what it prints is dropped.
pub fn works(cmd: &mut Command) -> bool {
    cmd.stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// `podman` if there is one, else `docker`.
pub fn container_runtime() -> Result<&'static str> {
    ["podman", "docker"]
        .into_iter()
        .find(|rt| works(Command::new(rt).arg("--version")))
        .ok_or_else(|| "podman or docker is needed".into())
}

/// `cargo`, with sccache in front of the compilers if it is installed: it recognises unchanged
/// code by its content, so a fresh source tree does not start from zero.  And with a fixed
/// SOURCE_DATE_EPOCH: rpmbuild, makepkg and dpkg give every build a new one, and build scripts
/// that look at it (cc, so aws-lc) compile everything again.
pub fn cargo() -> Command {
    let mut c = Command::new("cargo");
    if std::env::var_os("RUSTC_WRAPPER").is_none()
        && works(Command::new("sccache").arg("--version"))
    {
        c.env("RUSTC_WRAPPER", "sccache");
    }
    c.env("SOURCE_DATE_EPOCH", "1798675200");
    c
}

/// The release programs cargo built in `dir`, also when built for another system.
pub fn out_dir(dir: &Path) -> PathBuf {
    let target =
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| dir.join("target"), PathBuf::from);
    match std::env::var_os("CARGO_BUILD_TARGET") {
        Some(triple) => target.join(triple).join("release"),
        None => target.join("release"),
    }
}

pub fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn write(path: &Path, text: &str) -> Result {
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn copy(from: &Path, to: &Path) -> Result {
    std::fs::copy(from, to)
        .map(|_| ())
        .map_err(|e| format!("{} to {}: {e}", from.display(), to.display()))
}

/// An empty folder, whatever was there before.
pub fn fresh_dir(dir: &Path) -> Result {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))
}
