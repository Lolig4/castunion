//! Build castunion and put it in place: for the packages (`--destdir`), or for the user who runs it.

use crate::{cargo, copy, out_dir, root, sh, Result};
use std::fs;
use std::path::{Path, PathBuf};

/// What every package brings along: the file in the repository and its name there.
pub const DOCS: [(&str, &str); 5] = [
    ("LICENSE", "LICENSE"),
    ("NOTICE", "NOTICE"),
    ("crates/castunion-playfair/LICENSE", "LICENSE.GPL-3.0"),
    ("docs/ATTRIBUTION.md", "ATTRIBUTION.md"),
    ("README.md", "README.md"),
];

pub fn run(args: &[String]) -> Result {
    let (mut dest, mut prefix) = (None, "/usr".to_string());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--destdir" => {
                dest = Some(PathBuf::from(it.next().ok_or("--destdir needs a folder")?));
            }
            "--prefix" => prefix = it.next().ok_or("--prefix needs a folder")?.clone(),
            other => {
                return Err(format!(
                    "unknown option {other:?}: install | install --destdir DIR [--prefix P]"
                ))
            }
        }
    }
    let root = root();
    match dest {
        Some(dest) => package(
            &root,
            &std::path::absolute(dest).map_err(|e| e.to_string())?,
            &prefix,
        ),
        None => user(&root),
    }
}

/// castunion, built in release.  Returns the program.
pub fn castunion(tree: &Path) -> Result<PathBuf> {
    sh(cargo()
        .args(["build", "--release", "--locked", "-p", "castunion-cli"])
        .current_dir(tree))?;
    let windows = cfg!(windows)
        || std::env::var("CARGO_BUILD_TARGET").is_ok_and(|target| target.contains("windows"));
    Ok(out_dir(tree).join(if windows {
        "castunion.exe"
    } else {
        "castunion"
    }))
}

/// Like install.sh, from the checkout.
fn user(root: &Path) -> Result {
    if cfg!(windows) {
        return Err("on Windows, `cargo xtask package` makes the installer in dist".into());
    }
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    let bin = Path::new(&home).join(".local/bin");
    fs::create_dir_all(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let to = bin.join("castunion");
    let built = castunion(root)?;
    // a program that runs can be replaced, but not overwritten
    let _ = fs::remove_file(&to);
    copy(&built, &to)?;
    println!("{}", to.display());
    Ok(())
}

/// The layout of a package under `dest`: PREFIX/bin/castunion and PREFIX/share/doc/castunion.
fn package(root: &Path, dest: &Path, prefix: &str) -> Result {
    let built = castunion(&fixed_tree(root)?)?;
    let prefix = dest.join(prefix.trim_start_matches('/'));
    let (bin, doc) = (prefix.join("bin"), prefix.join("share/doc/castunion"));
    for dir in [&bin, &doc] {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    copy(&built, &bin.join("castunion"))?;
    docs(root, &doc)
}

pub fn docs(root: &Path, to: &Path) -> Result {
    DOCS.iter()
        .try_for_each(|(from, name)| copy(&root.join(from), &to.join(name)))
}

/// Where to compile.  The package builds unpack the sources into a folder named after the
/// version, and every unpacked file is new to cargo: everything would be compiled again.  With
/// CASTUNION_BUILD_ROOT (set by `cargo xtask package`) the sources go to that fixed place, which
/// is kept: only files whose content changed are copied, so cargo builds again only what changed.
fn fixed_tree(root: &Path) -> Result<PathBuf> {
    let Some(fixed) = std::env::var_os("CASTUNION_BUILD_ROOT").map(PathBuf::from) else {
        return Ok(root.to_path_buf());
    };
    sync(root, &fixed)?;
    Ok(fixed)
}

/// Make `to` the same as `from`, without .git and target, touching only files whose content differs.
fn sync(from: &Path, to: &Path) -> Result {
    let err = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    fs::create_dir_all(to).map_err(|e| err(to, e))?;
    let skip = |name: &std::ffi::OsStr| name == ".git" || name == "target";
    for e in fs::read_dir(to).map_err(|e| err(to, e))?.flatten() {
        let (name, there) = (e.file_name(), e.path());
        if skip(&name) {
            continue; // cargo's cache stays
        }
        let source = from.join(&name);
        if !source.exists() || source.is_dir() != there.is_dir() {
            let removed = if there.is_dir() {
                fs::remove_dir_all(&there)
            } else {
                fs::remove_file(&there)
            };
            removed.map_err(|e| err(&there, e))?;
        }
    }
    for e in fs::read_dir(from).map_err(|e| err(from, e))?.flatten() {
        let name = e.file_name();
        if skip(&name) {
            continue;
        }
        let (source, there) = (e.path(), to.join(&name));
        if source.is_dir() {
            sync(&source, &there)?;
        } else if fs::read(&there).ok() != Some(fs::read(&source).map_err(|e| err(&source, e))?) {
            copy(&source, &there)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_copies_changes_and_removes_what_is_gone() {
        let dir = std::env::temp_dir().join(format!("castunion-xtask-{}", std::process::id()));
        let (from, to) = (dir.join("from"), dir.join("to"));
        fs::create_dir_all(from.join("a")).unwrap();
        fs::create_dir_all(to.join("target")).unwrap();
        fs::write(from.join("a/new"), "1").unwrap();
        fs::write(to.join("old"), "0").unwrap();
        sync(&from, &to).unwrap();
        assert_eq!(fs::read_to_string(to.join("a/new")).unwrap(), "1");
        assert!(!to.join("old").exists());
        assert!(to.join("target").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn docs_exist() {
        for (from, _) in DOCS {
            assert!(root().join(from).is_file(), "{from}");
        }
    }
}
