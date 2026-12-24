//! Copy-only directory/drive import. Never remove or overwrite originals or existing results.
use crate::{Result, catalog::Edits, decode, recipe};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};
#[derive(Debug, Default)]
pub struct Report {
    pub copied: usize,
    pub applied: usize,
    pub metadata: usize,
    pub cancelled: bool,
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
    progress: impl FnMut(usize, usize, &Path),
) -> Result<Report> {
    copy_with_options(source, destination, recursive, None, || false, progress)
}

pub fn copy_with_options(
    source: &Path,
    destination: &Path,
    recursive: bool,
    adjustments: Option<Edits>,
    cancelled: impl Fn() -> bool,
    progress: impl FnMut(usize, usize, &Path),
) -> Result<Report> {
    copy_with_preset(
        source,
        destination,
        recursive,
        adjustments,
        None,
        cancelled,
        progress,
    )
}
pub fn copy_with_preset(
    source: &Path,
    destination: &Path,
    recursive: bool,
    adjustments: Option<Edits>,
    preset: Option<&crate::xmp::preset::Preset>,
    cancelled: impl Fn() -> bool,
    mut progress: impl FnMut(usize, usize, &Path),
) -> Result<Report> {
    if let Some(preset) = preset {
        preset.validate()?;
    }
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
    if let Some(edit) = adjustments {
        edit.validate()?;
    }
    let files = match inventory_until(&root, recursive, &cancelled) {
        Err(_) if cancelled() => {
            return Ok(Report {
                cancelled: true,
                ..Default::default()
            });
        }
        result => result?,
    };
    let n = files.len();
    let mut report = Report::default();
    for (i, rel) in files.into_iter().enumerate() {
        if cancelled() {
            report.cancelled = true;
            break;
        }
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
            if preset.is_some() && crate::xmp::preset::Local::load(&dst)?.0.exists() {
                return Err("目标有遗留的独立 XMP，未复制照片".into());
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
            Ok(true) => {
                report.copied += 1;
                if let Some(preset) = preset {
                    match crate::xmp::preset::import(&root.join(&rel), &target.join(&rel), preset) {
                        Ok(()) => report.metadata += 1,
                        Err(e) => report
                            .errors
                            .push(format!("{} 已复制，未套用 XMP 预设：{e}", rel.display())),
                    }
                }
                if let Some(edit) = adjustments.filter(|_| decode::is_raw(&rel)) {
                    let photo = target.join(&rel);
                    let applied = (|| -> Result<()> {
                        let recipe_path = recipe::path_for(&photo)?;
                        let dir = recipe_path.parent().ok_or("invalid recipe path")?;
                        if dir.try_exists()? && !dir.canonicalize()?.starts_with(&target) {
                            return Err("recipe folder redirects outside destination".into());
                        }
                        recipe::save(
                            &photo,
                            &recipe::Snapshot::default(),
                            crate::catalog::Edits {
                                camera_fit: None,
                                ..edit.appearance()
                            },
                        )?;
                        Ok(())
                    })();
                    match applied {
                        Ok(()) => report.applied += 1,
                        Err(e) => report
                            .errors
                            .push(format!("{} 已复制，未套用调整：{e}", rel.display())),
                    }
                }
            }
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
    fn cancel_then_resume_applies_only_to_new_raws_and_keeps_old_records() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("input");
        let dst = tmp.path().join("out");
        fs::create_dir_all(&src).unwrap();
        for f in ["a.NEF", "b.NEF", "c.jpg", "d.NEF"] {
            fs::write(src.join(f), b"test").unwrap();
        }
        let e = Edits {
            ev: 0.75,
            rating: 4,
            label: 5,
            protected: true,
            ..Default::default()
        };
        let stop = std::cell::Cell::new(false);
        let r = copy_with_options(
            &src,
            &dst,
            false,
            Some(e),
            || stop.get(),
            |_, _, _| stop.set(true),
        )
        .unwrap();
        assert!(r.cancelled);
        assert_eq!((r.copied, r.applied), (1, 1));
        assert!(!dst.join("b.NEF").exists());
        assert_eq!(
            recipe::load(&dst.join("a.NEF")).unwrap().1,
            Some(e.appearance())
        );
        recipe::save(&dst.join("d.NEF"), &Default::default(), e).unwrap();
        let r = copy_with_options(
            &src,
            &dst,
            false,
            Some(Edits::default()),
            || false,
            |_, _, _| {},
        )
        .unwrap();
        assert_eq!(
            (r.copied, r.applied, r.skipped, r.errors.len()),
            (3, 1, 1, 1)
        );
        assert_eq!(recipe::load(&dst.join("d.NEF")).unwrap().1, Some(e));
        assert_eq!(
            recipe::load(&dst.join("a.NEF")).unwrap().1,
            Some(e.appearance())
        );
        assert!(recipe::load(&dst.join("c.jpg")).unwrap().1.is_none());
        assert_eq!(fs::read(dst.join("d.NEF")).unwrap(), b"test");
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
