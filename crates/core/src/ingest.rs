//! Copy-only directory/drive import. Never remove or overwrite originals or existing results.
use crate::{Result, decode};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};
#[derive(Debug, Default)]
pub struct Report {
    pub copied: usize,
    pub skipped: usize,
    pub errors: Vec<String>,
}
fn supported(p: &Path) -> bool {
    decode::is_raw(p)
        || p.extension().is_some_and(|e| {
            ["jpg", "jpeg", "tiff", "tif", "png"]
                .iter()
                .any(|x| e.eq_ignore_ascii_case(x))
        })
}
/// Directory traversal does not follow symlinks or canonical paths outside the selected source.
pub fn inventory(source: &Path, recursive: bool) -> Result<Vec<PathBuf>> {
    inventory_until(source, recursive, || false)
}

pub fn inventory_until(
    source: &Path,
    recursive: bool,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<PathBuf>> {
    let root = source.canonicalize()?;
    if !root.is_dir() {
        return Err("source must be a directory".into());
    }
    let mut pending = vec![root.clone()];
    let mut seen = std::collections::HashSet::new();
    let mut files = Vec::new();
    while let Some(dir) = pending.pop() {
        if cancelled() {
            return Err("inventory cancelled".into());
        }
        let canonical = dir.canonicalize()?;
        if !canonical.starts_with(&root) || !seen.insert(canonical.clone()) {
            continue;
        }
        for entry in fs::read_dir(&canonical)? {
            if cancelled() {
                return Err("inventory cancelled".into());
            }
            let entry = entry?;
            let ty = entry.file_type()?;
            let p = entry.path();
            if ty.is_symlink() {
                continue;
            }
            if ty.is_dir() && recursive {
                pending.push(p);
            } else if ty.is_file() && supported(&p) {
                files.push(p.strip_prefix(&root)?.to_owned());
            }
        }
    }
    files.sort();
    Ok(files)
}
pub fn copy_directory(
    source: &Path,
    destination: &Path,
    recursive: bool,
    mut progress: impl FnMut(usize, usize, &Path),
) -> Result<Report> {
    let root = source.canonicalize()?;
    // Do not create arbitrary directories inside source, directly or through links.
    let absolute = if destination.is_absolute() {
        destination.to_owned()
    } else {
        std::env::current_dir()?.join(destination)
    };
    let mut nearest = absolute.as_path();
    while !nearest.exists() {
        nearest = nearest.parent().ok_or("missing destination parent")?;
    }
    let base = nearest.canonicalize()?;
    if base.starts_with(&root) {
        return Err("destination must not be inside source".into());
    }
    fs::create_dir_all(&absolute)?;
    let target = absolute.canonicalize()?;
    if target.starts_with(&root) || root.starts_with(&target) {
        return Err("source and destination must be separate directories".into());
    }
    let files = inventory(&root, recursive)?;
    let n = files.len();
    let mut report = Report::default();
    for (i, rel) in files.into_iter().enumerate() {
        progress(i + 1, n, &rel);
        let result = (|| -> Result<bool> {
            let src = root.join(&rel);
            let src_real = src.canonicalize()?;
            if !src_real.starts_with(&root) || !fs::symlink_metadata(&src)?.is_file() {
                return Err("source path changed or is a link".into());
            }
            let dst = target.join(&rel);
            let parent = dst.parent().ok_or("invalid output")?;
            // Create and verify individual directory components before writing into them.
            let mut cur = target.clone();
            for part in parent.strip_prefix(&target)?.components() {
                cur.push(part.as_os_str());
                if !cur.try_exists()? {
                    fs::create_dir(&cur)?;
                }
                if !cur.canonicalize()?.starts_with(&target) {
                    return Err("destination subfolder redirects outside selected folder".into());
                }
            }
            if dst.try_exists()? {
                return Ok(false);
            }
            let mut input = File::open(src_real)?;
            let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
            std::io::copy(&mut input, &mut tmp)?;
            tmp.flush()?;
            tmp.as_file().sync_all()?;
            match tmp.persist_noclobber(&dst) {
                Ok(_) => Ok(true),
                Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
                Err(e) => Err(e.into()),
            }
        })();
        match result {
            Ok(true) => report.copied += 1,
            Ok(false) => report.skipped += 1,
            Err(e) => report.errors.push(format!("{}: {e}", rel.display())),
        }
    }
    Ok(report)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancelled_inventory_never_publishes_a_partial_listing() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("test.jpg"), b"sample").unwrap();
        let calls = std::cell::Cell::new(0);
        assert!(
            inventory_until(d.path(), true, || {
                calls.set(calls.get() + 1);
                calls.get() > 1
            })
            .is_err()
        );
        assert_eq!(
            inventory(d.path(), true).unwrap(),
            [PathBuf::from("test.jpg")]
        );
    }
    #[test]
    fn copy_only_nested_and_conflict() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("DCIM");
        let out = t.path().join("library");
        fs::create_dir_all(src.join("100NIKON")).unwrap();
        fs::write(src.join("a.NEF"), b"source").unwrap();
        fs::write(src.join("x.txt"), b"ignore").unwrap();
        fs::write(src.join("100NIKON/b.JPG"), b"nested").unwrap();
        fs::create_dir_all(&out).unwrap();
        fs::write(out.join("a.NEF"), b"existing").unwrap();
        assert_eq!(inventory(&src, false).unwrap().len(), 1);
        let result = copy_directory(&src, &out, true, |_, _, _| {}).unwrap();
        assert_eq!(
            (result.copied, result.skipped, result.errors.len()),
            (1, 1, 0)
        );
        assert_eq!(fs::read(src.join("a.NEF")).unwrap(), b"source");
        assert_eq!(fs::read(out.join("a.NEF")).unwrap(), b"existing");
        assert_eq!(fs::read(out.join("100NIKON/b.JPG")).unwrap(), b"nested");
        assert!(copy_directory(&src, &src.join("bad"), true, |_, _, _| {}).is_err());
        assert!(!src.join("bad").exists());
    }
}
