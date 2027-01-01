//! Native provider checks. Inspect the slice the host will actually execute.
use super::{Fingerprint, LocalProvider, MAX_FILE, Result, enroll, save};
use sha2::{Digest, Sha256};
use std::{fs, io, os::unix::fs::MetadataExt, path::Path, process::Command};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileStamp {
    device: u64,
    inode: u64,
    len: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}
pub(crate) fn file_stamp(path: &Path) -> io::Result<FileStamp> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_file() {
        return Err(io::Error::other("not a file"));
    }
    stamp(&m)
}

fn stamp(m: &fs::Metadata) -> io::Result<FileStamp> {
    if m.ctime_nsec() == 0 || m.ino() == 0 {
        return Err(io::Error::other("no precise file identity"));
    }
    Ok(FileStamp {
        device: m.dev(),
        inode: m.ino(),
        len: m.len(),
        modified: (m.mtime(), m.mtime_nsec()),
        changed: (m.ctime(), m.ctime_nsec()),
    })
}

fn inspect(path: &Path, option: &str) -> Result<String> {
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    let output = Command::new("/usr/bin/otool")
        .args(["-arch", arch, option])
        .arg(path)
        .output()?;
    if !output.status.success() {
        return Err(format!("无法检查 {arch} Mach-O 文件，请检查架构及 Xcode 命令行工具").into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

pub(super) fn check_binary(path: &Path, kind: &str) -> Result<()> {
    let header = inspect(path, "-hv")?;
    let arch = if cfg!(target_arch = "aarch64") {
        "ARM64"
    } else {
        "X86_64"
    };
    if !header.lines().any(|line| {
        let mut words = line.split_whitespace();
        words.next() == Some("MH_MAGIC_64")
            && words.next() == Some(arch)
            && words.nth(2) == Some(kind)
    }) {
        return Err(format!("expected native Mach-O {kind} ({arch})").into());
    }
    Ok(())
}

pub(super) fn runtime_version(path: &Path) -> Result<String> {
    check_binary(path, "DYLIB")?;
    let libraries = inspect(path, "-L")?;
    let version = libraries
        .lines()
        .nth(1)
        .and_then(|s| s.split_once("current version "))
        .and_then(|(_, tail)| tail.split(')').next())
        .ok_or("missing Mach-O dylib version")?;
    Ok(format!("{version}.0"))
}

pub(super) fn check_adapter(path: &Path) -> Result<()> {
    if path
        .file_name()
        .is_none_or(|name| name != "nefkon-local-render")
        || fs::metadata(path)?.mode() & 0o111 == 0
    {
        return Err("请选择可执行的 Mac 适配器 nefkon-local-render".into());
    }
    check_binary(path, "EXECUTE")
}

pub fn register_selected(path: &Path, preference: &Path) -> Result<LocalProvider> {
    let provider = enroll(path)?;
    save(preference, Some(&provider))?;
    Ok(provider)
}

// A framework is a versioned tree with internal symlinks. Hash both their targets
// and all regular files in stable order, never following links during traversal.
pub(super) fn framework(root: &Path, name: &str) -> Result<Fingerprint> {
    let mut hash = Sha256::new();
    let mut bytes = 0;
    walk_framework(root, |path, meta| {
        let relative = path.strip_prefix(root)?.as_os_str().as_encoded_bytes();
        hash.update((relative.len() as u64).to_le_bytes());
        hash.update(relative);

        if meta.is_dir() {
            hash.update(b"d");
        } else if meta.is_symlink() {
            let target = fs::read_link(path)?;
            if target.is_absolute() || !path.canonicalize()?.starts_with(root) {
                return Err("framework link escapes dependency".into());
            }
            hash.update(b"l");
            hash.update(Sha256::digest(target.as_os_str().as_encoded_bytes()));
        } else if meta.is_file() {
            bytes += meta.len();
            if bytes > MAX_FILE {
                return Err("oversized framework resources".into());
            }
            hash.update(b"f");
            hash.update(crate::decode::file_digest(path)?);
        } else {
            return Err("unexpected framework entry".into());
        }
        Ok(())
    })?;
    if bytes == 0 {
        return Err("empty framework".into());
    }
    Ok(Fingerprint {
        name: name.into(),
        bytes,
        sha256: format!("{:x}", hash.finalize()),
    })
}

// Include every file, directory and link so replacing one nested resource
// invalidates the cached verification without hashing all dylibs per slider tick.
pub(crate) fn framework_stamps(root: &Path, stamps: &mut Vec<FileStamp>) -> Result<()> {
    stamps.push(stamp(&fs::symlink_metadata(root)?)?);
    walk_framework(root, |_, meta| {
        stamps.push(stamp(meta)?);
        Ok(())
    })
}

fn walk_framework(
    root: &Path,
    mut visit: impl FnMut(&Path, &fs::Metadata) -> Result<()>,
) -> Result<()> {
    let mut pending = vec![root.to_owned()];
    let mut count = 0;
    while let Some(dir) = pending.pop() {
        let mut entries = fs::read_dir(dir)?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            count += 1;
            let path = entry.path();
            let relative = path.strip_prefix(root)?.as_os_str().as_encoded_bytes();
            if count > 16384 || relative.len() > 1024 {
                return Err("oversized framework".into());
            }
            let meta = fs::symlink_metadata(&path)?;
            visit(&path, &meta)?;
            if meta.is_dir() {
                pending.push(path);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn framework_tracks_nested_edits_and_rejects_escaping_links() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?.join("Test.framework");
        fs::create_dir_all(root.join("Versions/A"))?;
        let path = root.join("Versions/A/file");
        fs::write(&path, b"data")?;
        std::os::unix::fs::symlink("Versions/A/file", root.join("Test"))?;
        let original = framework(&root, "Test.framework")?;
        let mut stamps = vec![];
        framework_stamps(&root, &mut stamps)?;
        fs::write(path, b"next")?;
        let mut next = vec![];
        framework_stamps(&root, &mut next)?;
        assert!(stamps != next);
        assert_ne!(framework(&root, "Test.framework")?, original);
        fs::write(d.path().join("outside"), b"data")?;
        std::os::unix::fs::symlink("../outside", root.join("link"))?;
        assert!(framework(&root, "Test.framework").is_err());
        Ok(())
    }

    #[test]
    fn windows_and_script_adapters_are_rejected() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("nefkon-local-render");
        fs::write(&path, b"#!/bin/sh\nexit 0")?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        assert!(enroll(&path).is_err());
        fs::write(&path, b"MZ")?;
        assert!(enroll(&path).is_err());
        Ok(())
    }
}
