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
    crate::catalog::is_photo(p)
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
    let report = inventory_report(source, recursive, cancelled, |p| fs::read_dir(p))?;
    if let Some(error) = report.errors.first() {
        return Err(error.clone().into());
    }
    Ok(report.files)
}

#[derive(Default)]
struct Inventory {
    files: Vec<PathBuf>,
    errors: Vec<String>,
}

// Drive roots commonly contain inaccessible system folders. A failed child
// must not prevent importing the other photos; root failure remains fatal.
fn inventory_report(
    source: &Path,
    recursive: bool,
    cancelled: impl Fn() -> bool,
    read_dir: impl Fn(&Path) -> std::io::Result<fs::ReadDir>,
) -> Result<Inventory> {
    let root = source.canonicalize()?;
    if !root.is_dir() {
        return Err("source must be a directory".into());
    }
    let mut pending = vec![root.clone()];
    let mut seen = std::collections::HashSet::new();
    let mut report = Inventory::default();
    while let Some(dir) = pending.pop() {
        if cancelled() {
            return Err("inventory cancelled".into());
        }
        let is_root = dir == root;
        let canonical = match dir.canonicalize() {
            Ok(path) => path,
            Err(error) if !is_root => {
                report.errors.push(format!("{}: {error}", dir.display()));
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        if !canonical.starts_with(&root) || !seen.insert(canonical.clone()) {
            continue;
        }
        let children = match read_dir(&canonical) {
            Ok(children) => children,
            Err(error) if !is_root => {
                report.errors.push(format!("{}: {error}", dir.display()));
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        for entry in children {
            if cancelled() {
                return Err("inventory cancelled".into());
            }
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    report.errors.push(format!("{}: {error}", dir.display()));
                    continue;
                }
            };
            // The selected source root itself may be dot-hidden; only its
            // automatically discovered descendants are excluded.
            if crate::catalog::is_dot_hidden_name(&entry.file_name()) {
                continue;
            }
            let p = entry.path();
            let ty = match entry.file_type() {
                Ok(ty) => ty,
                Err(error) => {
                    report.errors.push(format!("{}: {error}", p.display()));
                    continue;
                }
            };
            if ty.is_symlink() {
                continue;
            }
            if ty.is_dir() && recursive {
                // Immutable mask sidecars are not photos or a separate import
                // tree. Only copy_library follows them alongside their owner.
                if !entry.file_name().eq_ignore_ascii_case("NefKon Masks") {
                    pending.push(p);
                }
            } else if ty.is_file() && supported(&p) {
                report.files.push(p.strip_prefix(&root)?.to_owned());
            }
        }
    }
    report.files.sort();
    Ok(report)
}

// An existing result is a normal resume skip. An orphan record is a
// collision: importing a different photo would silently attach its old edits.
fn already_imported(dst: &Path) -> Result<bool> {
    match crate::file_ops::occupied_path(dst)? {
        Some(path) if path == dst => Ok(true),
        Some(path) => Err(format!("目标存在独立记录，未复制照片：{}", path.display()).into()),
        None => Ok(false),
    }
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
    progress: impl FnMut(usize, usize, &Path),
) -> Result<Report> {
    copy_with_mode(
        source,
        destination,
        recursive,
        TransferMode::Original {
            adjustments: adjustments.as_ref(),
            preset,
        },
        cancelled,
        progress,
    )
}

/// Preserve independent edit recipes, named versions and local metadata.
/// Existing photos are skipped without backfilling or changing their records.
pub fn copy_library(
    source: &Path,
    destination: &Path,
    recursive: bool,
    cancelled: impl Fn() -> bool,
    progress: impl FnMut(usize, usize, &Path),
) -> Result<Report> {
    copy_with_mode(
        source,
        destination,
        recursive,
        TransferMode::PreserveRecords,
        cancelled,
        progress,
    )
}

enum TransferMode<'a> {
    Original {
        adjustments: Option<&'a Edits>,
        preset: Option<&'a crate::xmp::preset::Preset>,
    },
    PreserveRecords,
}

fn copy_with_mode(
    source: &Path,
    destination: &Path,
    recursive: bool,
    mode: TransferMode<'_>,
    cancelled: impl Fn() -> bool,
    mut progress: impl FnMut(usize, usize, &Path),
) -> Result<Report> {
    let (adjustments, preset, preserve_records) = match mode {
        TransferMode::Original {
            adjustments,
            preset,
        } => (adjustments.copied(), preset, false),
        TransferMode::PreserveRecords => (None, None, true),
    };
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
        if edit.masks.components[..edit.masks.count as usize]
            .iter()
            .any(|c| matches!(c.shape, crate::masks::MaskShape::Raster { .. }))
        {
            return Err(
                "AI mask belongs to its original photo; remove it from the import preset".into(),
            );
        }
    }
    let inventory = match inventory_report(&root, recursive, &cancelled, |p| fs::read_dir(p)) {
        Err(_) if cancelled() => {
            return Ok(Report {
                cancelled: true,
                ..Default::default()
            });
        }
        result => result?,
    };
    let n = inventory.files.len();
    let mut report = Report {
        errors: inventory.errors,
        ..Default::default()
    };
    for (i, rel) in inventory.files.into_iter().enumerate() {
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
            if already_imported(&dst)? {
                return Ok(false);
            }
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
            if preserve_records {
                // Stage every independent record with the photo and publish it last.
                if already_imported(&dst)? {
                    return Ok(false);
                }
                crate::file_ops::copy_photo(&src, parent)?;
                return Ok(true);
            }
            let mut input = File::open(src_real)?;
            let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
            std::io::copy(&mut input, &mut tmp)?;
            tmp.flush()?;
            tmp.as_file().sync_all()?;
            // A separate writer might have created a record while the photo
            // was staged. Recheck before atomically publishing its name.
            if already_imported(&dst)? {
                return Ok(false);
            }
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
    fn restricted_child_does_not_prevent_inventory_of_accessible_photos() {
        let d = tempfile::tempdir().unwrap();
        let protected = d.path().join("restricted");
        fs::create_dir(&protected).unwrap();
        fs::write(protected.join("hidden.NEF"), b"private").unwrap();
        fs::write(d.path().join("valid.NEF"), b"sample").unwrap();
        fs::write(d.path().join("._valid.NEF"), b"metadata").unwrap();
        let report = inventory_report(
            d.path(),
            true,
            || false,
            |dir| {
                if dir.file_name().is_some_and(|n| n == "restricted") {
                    Err(std::io::ErrorKind::PermissionDenied.into())
                } else {
                    fs::read_dir(dir)
                }
            },
        )
        .unwrap();
        assert_eq!(report.files, [PathBuf::from("valid.NEF")]);
        assert_eq!(report.errors.len(), 1);
        assert!(report.errors[0].contains("restricted"));
        assert!(
            inventory_report(
                d.path(),
                true,
                || false,
                |_| Err(std::io::ErrorKind::PermissionDenied.into())
            )
            .is_err()
        );
    }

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
            (2, 1, 1, 1)
        );
        assert_eq!(recipe::load(&dst.join("d.NEF")).unwrap().1, Some(e));
        assert_eq!(
            recipe::load(&dst.join("a.NEF")).unwrap().1,
            Some(e.appearance())
        );
        assert!(recipe::load(&dst.join("c.jpg")).unwrap().1.is_none());
        assert!(!dst.join("d.NEF").exists());
        assert_eq!(fs::read(src.join("d.NEF")).unwrap(), b"test");
    }
    #[test]
    fn orphan_records_never_attach_to_imported_photo() -> Result<()> {
        let root = tempfile::tempdir()?;
        let src = root.path().join("input");
        let out = root.path().join("output");
        fs::create_dir(&src)?;
        fs::create_dir(&out)?;
        for (i, name) in ["recipe.NEF", "meta.NEF", "nikon.NEF", "version.NEF"]
            .into_iter()
            .enumerate()
        {
            let input = src.join(name);
            let output = out.join(name);
            fs::write(&input, b"camera bytes")?;
            let orphan = match i {
                0 => recipe::path_for(&output)?,
                1 => crate::xmp::preset::local_path(&output)?,
                2 => crate::nikon::sidecar_for(&output).ok_or("missing sidecar")?,
                _ => out.join("NefKon Versions").join(name).join("saved.toml"),
            };
            fs::create_dir_all(orphan.parent().unwrap())?;
            fs::write(&orphan, b"existing orphan")?;
            let result = copy_directory(&src, &out, false, |_, _, _| {})?;
            assert_eq!(result.copied, 0);
            assert_eq!(result.errors.len(), i + 1);
            assert!(!output.exists());
            assert_eq!(fs::read(&input)?, b"camera bytes");
            assert_eq!(fs::read(&orphan)?, b"existing orphan");
        }
        Ok(())
    }

    #[test]
    fn library_handoff_keeps_records_and_original_import_unchanged() -> Result<()> {
        let t = tempfile::tempdir()?;
        let src = t.path().join("input");
        let dst = t.path().join("library");
        let ordinary = t.path().join("ordinary");
        fs::create_dir_all(src.join("nested"))?;
        let edits = Edits {
            ev: 0.75,
            rating: 4,
            label: 5,
            protected: true,
            ..Default::default()
        };
        let previous = Edits { ev: -0.5, ..edits };
        for relative in ["a.NEF", "nested/b.JPG", "nested/c.tif"] {
            let photo = src.join(relative);
            fs::write(&photo, relative.as_bytes())?;
            if relative != "nested/c.tif" {
                recipe::save(&photo, &Default::default(), edits)?;
                recipe::save_version(&photo, "First draft", previous)?;
                let metadata = crate::xmp::preset::local_path(&photo)?;
                fs::create_dir_all(metadata.parent().unwrap())?;
                fs::write(metadata, b"<x:xmpmeta xmlns:x='adobe:ns:meta/'/>")?;
            }
        }
        let private = crate::nikon::sidecar_for(&src.join("a.NEF")).unwrap();
        fs::create_dir_all(private.parent().unwrap())?;
        fs::write(&private, b"private")?;
        let r = copy_directory(&src, &ordinary, true, |_, _, _| {})?;
        assert_eq!((r.copied, r.skipped, r.errors.len()), (3, 0, 0));
        assert!(recipe::load(&ordinary.join("a.NEF"))?.1.is_none());
        assert!(recipe::versions(&ordinary.join("a.NEF"))?.is_empty());
        assert!(!crate::xmp::preset::local_path(&ordinary.join("a.NEF"))?.exists());
        let r = copy_library(&src, &dst, true, || false, |_, _, _| {})?;
        assert_eq!(
            (r.copied, r.skipped, r.errors.len(), r.applied, r.metadata),
            (3, 0, 0, 0, 0)
        );
        for relative in ["a.NEF", "nested/b.JPG", "nested/c.tif"] {
            let source = src.join(relative);
            let target = dst.join(relative);
            assert_eq!(fs::read(&source)?, fs::read(&target)?);
            if relative == "nested/c.tif" {
                assert!(recipe::load(&target)?.1.is_none());
                continue;
            }
            assert_eq!(recipe::load(&target)?.1, Some(edits));
            let (snapshot, source_edits) = recipe::load(&source)?;
            assert_eq!(source_edits, Some(edits));
            snapshot.verify(&target)?;
            assert_eq!(recipe::load_version(&target, "First draft")?, previous);
            assert_eq!(recipe::load_version(&source, "First draft")?, previous);
            assert_eq!(
                fs::read(crate::xmp::preset::local_path(&source)?)?,
                fs::read(crate::xmp::preset::local_path(&target)?)?,
            );
        }
        assert_eq!(fs::read(&private)?, b"private");
        assert!(
            !crate::nikon::sidecar_for(&dst.join("a.NEF"))
                .unwrap()
                .exists()
        );
        let r = copy_library(&src, &dst, true, || false, |_, _, _| {})?;
        assert_eq!((r.copied, r.skipped, r.errors.len()), (0, 3, 0));
        Ok(())
    }

    #[test]
    fn library_handoff_skips_existing_photos_and_rejects_orphan_records() -> Result<()> {
        let t = tempfile::tempdir()?;
        let src = t.path().join("input");
        let dst = t.path().join("output");
        fs::create_dir_all(&src)?;
        fs::create_dir_all(&dst)?;
        for name in ["existing.NEF", "orphan.JPG", "valid.NEF"] {
            fs::write(src.join(name), b"original")?;
            recipe::save(
                &src.join(name),
                &Default::default(),
                Edits {
                    ev: 1.0,
                    ..Default::default()
                },
            )?;
        }
        fs::write(dst.join("existing.NEF"), b"existing")?;
        let orphan = crate::xmp::preset::local_path(&dst.join("orphan.JPG"))?;
        fs::create_dir_all(orphan.parent().unwrap())?;
        fs::write(&orphan, b"existing metadata")?;
        let r = copy_library(&src, &dst, true, || false, |_, _, _| {})?;
        assert_eq!((r.copied, r.skipped, r.errors.len()), (1, 1, 1));
        assert_eq!(fs::read(dst.join("existing.NEF"))?, b"existing");
        assert!(recipe::load(&dst.join("existing.NEF"))?.1.is_none());
        assert_eq!(fs::read(&orphan)?, b"existing metadata");
        assert!(!dst.join("orphan.JPG").exists());
        assert!(recipe::load(&dst.join("valid.NEF"))?.1.is_some());
        Ok(())
    }

    #[test]
    fn library_handoff_cancel_then_resume_preserves_complete_records() -> Result<()> {
        let t = tempfile::tempdir()?;
        let src = t.path().join("input");
        let dst = t.path().join("output");
        fs::create_dir_all(&src)?;
        let edits = Edits {
            ev: 1.0,
            ..Default::default()
        };
        for name in ["a.NEF", "b.JPG", "c.tif"] {
            fs::write(src.join(name), b"original")?;
            recipe::save(&src.join(name), &Default::default(), edits)?;
        }
        let stop = std::cell::Cell::new(false);
        let r = copy_library(&src, &dst, true, || stop.get(), |_, _, _| stop.set(true))?;
        assert!(r.cancelled);
        assert_eq!((r.copied, r.skipped, r.errors.len()), (1, 0, 0));
        assert_eq!(recipe::load(&dst.join("a.NEF"))?.1, Some(edits));
        assert!(!dst.join("b.JPG").exists());
        let r = copy_library(&src, &dst, true, || false, |_, _, _| {})?;
        assert_eq!((r.copied, r.skipped, r.errors.len()), (2, 1, 0));
        Ok(())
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
