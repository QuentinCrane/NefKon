//! Reversible photo/independent-record file operations with no-overwrite semantics.
use crate::{Result, recipe};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};
pub fn validate_leaf(s: &str) -> Result<()> {
    if s.is_empty()
        || s == "."
        || s == ".."
        || s.ends_with(['.', ' '])
        || s.chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
    {
        return Err("invalid file/folder name".into());
    }
    let base = s
        .split('.')
        .next()
        .unwrap_or(s)
        .trim_end()
        .to_ascii_uppercase();
    if matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && base.as_bytes()[3].is_ascii_digit())
    {
        return Err("reserved Windows name".into());
    }
    Ok(())
}
pub fn new_folder(parent: &Path, name: &str) -> Result<PathBuf> {
    validate_leaf(name)?;
    let p = parent.join(name);
    fs::create_dir(&p)?;
    Ok(p)
}
fn metadata(p: &Path) -> Result<PathBuf> {
    let mut n = p.file_name().ok_or("missing photo name")?.to_owned();
    n.push(".xmp");
    Ok(p.parent()
        .ok_or("missing parent")?
        .join("NefKon Metadata")
        .join(n))
}
// An orphan record can silently supply adjustments to an unrelated photo.
// Check every destination, including record types absent from the source.
pub fn occupied_path(target: &Path) -> Result<Option<PathBuf>> {
    let name = target.file_name().ok_or("missing destination name")?;
    let versions = target
        .parent()
        .ok_or("missing parent")?
        .join("NefKon Versions")
        .join(name);
    for path in [
        target.to_owned(),
        recipe::path_for(target)?,
        metadata(target)?,
        versions,
        crate::nikon::sidecar_for(target).ok_or("invalid target")?,
    ] {
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
            Ok(_) => return Ok(Some(path)),
        }
    }
    Ok(None)
}

fn vacant(target: &Path) -> Result<()> {
    if let Some(path) = occupied_path(target)? {
        return Err(format!("目标照片或记录已存在，未覆盖 {}", path.display()).into());
    }
    Ok(())
}

fn files(source: &Path, target: &Path) -> Result<Vec<(PathBuf, PathBuf)>> {
    if !fs::symlink_metadata(source)?.is_file() {
        return Err("source must be regular photo file".into());
    }
    let root = source
        .parent()
        .ok_or("missing source directory")?
        .canonicalize()?;
    vacant(target)?;
    let mut pairs = vec![(source.to_owned(), target.to_owned())];
    for (s, t) in [
        (recipe::path_for(source)?, recipe::path_for(target)?),
        (metadata(source)?, metadata(target)?),
    ] {
        if s.try_exists()? {
            if !fs::symlink_metadata(&s)?.is_file() || !s.canonicalize()?.starts_with(&root) {
                return Err("record is a link or outside photo directory".into());
            }
            pairs.push((s, t));
        }
    }
    let source_versions = source
        .parent()
        .ok_or("missing source dir")?
        .join("NefKon Versions")
        .join(source.file_name().ok_or("missing name")?);
    let target_versions = target
        .parent()
        .ok_or("missing target dir")?
        .join("NefKon Versions")
        .join(target.file_name().ok_or("missing name")?);
    if source_versions.exists() {
        if !source_versions.canonicalize()?.starts_with(&root) {
            return Err("version folder redirects outside photo directory".into());
        }
        if target_versions.exists() {
            return Err("target version directory already exists".into());
        }
        for e in fs::read_dir(&source_versions)? {
            let e = e?;
            if e.file_type()?.is_file() && e.path().extension().is_some_and(|v| v == "toml") {
                pairs.push((e.path(), target_versions.join(e.file_name())));
            } else {
                return Err("unknown version directory entry; preserve original".into());
            }
        }
    }
    if pairs.iter().any(|(_, t)| t.exists()) {
        return Err("target photo or independent record already exists".into());
    }
    Ok(pairs)
}
pub fn copy_photo(source: &Path, dest: &Path) -> Result<PathBuf> {
    if !dest.is_dir() {
        return Err("select existing target folder".into());
    }
    let root = dest.canonicalize()?;
    let target = root.join(source.file_name().ok_or("missing filename")?);
    copy_to(source, &root, target, None)
}

/// Store the source raster and an editable independent recipe under a new name.
/// Nikon private sidecars are never synthesized or renamed.
pub fn save_as(source: &Path, target: &Path, edits: crate::catalog::Edits) -> Result<PathBuf> {
    let leaf = target
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("missing destination name")?;
    validate_leaf(leaf)?;
    let ext = source.extension().ok_or("missing source extension")?;
    if !target
        .extension()
        .is_some_and(|v| v.eq_ignore_ascii_case(ext))
    {
        return Err("save as must retain original extension".into());
    }
    let parent = target
        .parent()
        .filter(|p| p.is_absolute() && p.is_dir())
        .ok_or("choose an existing destination folder")?;
    let root = parent.canonicalize()?;
    let dest = root.join(leaf);
    let target_recipe = recipe::path_for(&dest)?;
    copy_to(
        source,
        &root,
        dest,
        Some((target_recipe, recipe::encoded(edits)?)),
    )?;
    Ok(target.to_owned())
}

fn copy_to(
    source: &Path,
    root: &Path,
    target: PathBuf,
    snapshot: Option<(PathBuf, Vec<u8>)>,
) -> Result<PathBuf> {
    let mut pairs = files(source, &target)?;
    if let Some((path, _)) = &snapshot {
        pairs.retain(|(_, dst)| dst != path);
        pairs.push((recipe::path_for(source)?, path.clone()));
    }
    // Stage every file first. A failed read or invalid directory cannot publish a
    // partially copied photo. Commit the photo last so browsers see its records.
    let mut staged = Vec::new();
    for (s, t) in pairs {
        let parent = t.parent().ok_or("missing target parent")?;
        if let Some(ancestor) = parent.ancestors().find(|dir| dir.exists())
            && !ancestor.canonicalize()?.starts_with(root)
        {
            return Err("target records redirect outside selected folder".into());
        }
        fs::create_dir_all(parent)?;
        if !parent.canonicalize()?.starts_with(root) {
            return Err("target records redirect outside selected folder".into());
        }
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        if let Some((path, bytes)) = &snapshot
            && *path == t
        {
            file.write_all(bytes)?;
        } else {
            std::io::copy(&mut File::open(&s)?, &mut file)?;
        }
        file.flush()?;
        file.as_file().sync_all()?;
        staged.push((file, t));
    }
    for (count, (file, path)) in staged.into_iter().rev().enumerate() {
        file.persist_noclobber(&path).map_err(|e| {
            format!(
                "copy failed at {} after {count} new files (existing copies retained): {e}",
                path.display()
            )
        })?;
    }
    Ok(target)
}
pub fn rename_photo(source: &Path, new_name: &str) -> Result<PathBuf> {
    rename_checked(source, new_name, None)
}

pub(crate) fn rename_checked(
    source: &Path,
    new_name: &str,
    sidecar: Option<&crate::nikon::Snapshot>,
) -> Result<PathBuf> {
    validate_leaf(new_name)?;
    let target = source.parent().ok_or("missing parent")?.join(new_name);
    if source
        .extension()
        .map(|v| v.to_string_lossy().to_lowercase())
        != target
            .extension()
            .map(|v| v.to_string_lossy().to_lowercase())
    {
        return Err("rename must retain original extension".into());
    }
    let original = crate::nikon::sidecar_for(source).ok_or("missing sidecar path")?;
    if sidecar.is_none() && original.try_exists()? {
        return Err("需单独确认同步重命名尼康旁文件".into());
    }
    let old_lock = recipe::path_for(source)?.with_extension("lock");
    let lock = if old_lock.exists() {
        let f = OpenOptions::new().read(true).write(true).open(&old_lock)?;
        f.try_lock().map_err(|_| "independent recipe busy")?;
        Some(f)
    } else {
        None
    };
    if recipe::load(source)?.1.is_some_and(|e| e.protected) {
        return Err("photo has independent protection enabled".into());
    }
    let mut pairs = files(source, &target)?;
    if let Some(record) = sidecar {
        if !fs::symlink_metadata(&original)?.is_file()
            || !fs::symlink_metadata(original.parent().ok_or("missing NKSC_PARAM")?)?.is_dir()
            || original.canonicalize()?.parent()
                != Some(
                    source
                        .parent()
                        .ok_or("missing parent")?
                        .canonicalize()?
                        .join("NKSC_PARAM")
                        .as_path(),
                )
        {
            return Err("旁文件路径已改变，拒绝重命名".into());
        }
        record.check_current()?;
        pairs.push((
            original,
            crate::nikon::sidecar_for(&target).ok_or("invalid destination")?,
        ));
    }
    // Atomic no-clobber hard links on the same filesystem. Do not fall back to unsafe overwrite.
    let root = source
        .parent()
        .ok_or("missing photo directory")?
        .canonicalize()?;
    // Preflight every destination before linking any bytes, so directory errors cannot leave aliases.
    for (_, t) in &pairs {
        let parent = t.parent().ok_or("missing renamed record directory")?;
        fs::create_dir_all(parent)?;
        if !parent.canonicalize()?.starts_with(&root) {
            return Err("rename record path redirects outside photo folder".into());
        }
    }
    let mut made: Vec<&Path> = Vec::new();
    // Publish the new photo after its records. Retire the old photo first.
    for (s, t) in pairs.iter().rev() {
        if let Err(e) = fs::hard_link(s, t) {
            for p in made.iter().rev() {
                let _ = fs::remove_file(p);
            }
            return Err(format!("rename cannot safely create target link: {e}").into());
        }
        made.push(t);
    }
    // New links already hold every byte. If an unlink fails, keep new links and restore missing old links.
    let mut removed: Vec<(&Path, &Path)> = Vec::new();
    for (s, t) in &pairs {
        if let Err(e) = fs::remove_file(s) {
            let mut restored = true;
            for (old, new) in removed.iter().rev() {
                restored &= fs::hard_link(new, old).is_ok();
            }
            if restored {
                for dest in made.iter().rev() {
                    let _ = fs::remove_file(dest);
                }
            }
            return Err(format!(
                "rename incomplete; data preserved in linked paths; restoration {restored}: {e}"
            )
            .into());
        }
        removed.push((s, t));
    }
    drop(lock);
    Ok(target)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn save_as_keeps_source_and_carries_versions_metadata_and_live_edits() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("原片.NEF");
        let target = dir.path().join("新副本.NEF");
        fs::write(&source, b"raw bytes").unwrap();
        let old = crate::catalog::Edits {
            ev: 0.5,
            ..Default::default()
        };
        let new = crate::catalog::Edits {
            ev: 1.,
            rating: 4,
            ..old
        };
        recipe::save(&source, &recipe::Snapshot::default(), old).unwrap();
        recipe::save_version(&source, "底稿", old).unwrap();
        let x = metadata(&source).unwrap();
        fs::create_dir_all(x.parent().unwrap()).unwrap();
        fs::write(x, b"metadata").unwrap();
        save_as(&source, &target, new).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"raw bytes");
        assert_eq!(fs::read(metadata(&target).unwrap()).unwrap(), b"metadata");
        assert_eq!(recipe::load_version(&target, "底稿").unwrap(), old);
        assert_eq!(recipe::load(&target).unwrap().1, Some(new));
        assert_eq!(recipe::load(&source).unwrap().1, Some(old));
        assert!(save_as(&source, &target, old).is_err());
        assert_eq!(recipe::load(&target).unwrap().1, Some(new));
        assert!(save_as(&source, &target.with_extension("jpg"), new).is_err());
        let orphan = dir.path().join("孤立.NEF");
        fs::write(recipe::path_for(&orphan).unwrap(), b"unrelated").unwrap();
        assert!(save_as(&source, &orphan, old).is_err());
        assert!(!orphan.exists());
    }

    #[test]
    fn orphan_targets_never_attach_to_unrelated_photos() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("first.NEF");
        let target = dir.path().join("other.NEF");
        fs::write(&source, b"unchanged").unwrap();
        for orphan in [
            recipe::path_for(&target).unwrap(),
            metadata(&target).unwrap(),
            crate::nikon::sidecar_for(&target).unwrap(),
            dir.path().join("NefKon Versions/other.NEF/v1.toml"),
        ] {
            fs::create_dir_all(orphan.parent().unwrap()).unwrap();
            fs::write(&orphan, b"foreign").unwrap();
            assert!(rename_photo(&source, "other.NEF").is_err());
            assert!(save_as(&source, &target, Default::default()).is_err());
            assert_eq!(fs::read(&orphan).unwrap(), b"foreign");
            assert_eq!(fs::read(&source).unwrap(), b"unchanged");
            assert!(!target.exists());
            fs::remove_file(orphan).unwrap();
        }
    }
    #[test]
    fn safe_new_copy_rename_records() {
        let d = tempfile::tempdir().unwrap();
        let from = new_folder(d.path(), "source").unwrap();
        let to = new_folder(d.path(), "target").unwrap();
        assert!(new_folder(d.path(), "CON").is_err());
        assert!(new_folder(d.path(), "source").is_err());
        let old = from.join("a.NEF");
        fs::write(&old, b"original").unwrap();
        let side = recipe::path_for(&old).unwrap();
        fs::create_dir_all(side.parent().unwrap()).unwrap();
        let (snap, _) = recipe::load(&old).unwrap();
        recipe::save(
            &old,
            &snap,
            crate::catalog::Edits {
                ev: 0.5,
                ..Default::default()
            },
        )
        .unwrap();
        let recipe_bytes = fs::read(&side).unwrap();
        let x = metadata(&old).unwrap();
        fs::create_dir_all(x.parent().unwrap()).unwrap();
        fs::write(&x, b"metadata").unwrap();
        let copied = copy_photo(&old, &to).unwrap();
        assert_eq!(fs::read(&copied).unwrap(), b"original");
        assert_eq!(
            fs::read(recipe::path_for(&copied).unwrap()).unwrap(),
            recipe_bytes
        );
        assert_eq!(fs::read(metadata(&copied).unwrap()).unwrap(), b"metadata");
        assert!(copy_photo(&old, &to).is_err());
        assert_eq!(fs::read(&old).unwrap(), b"original");
        assert!(rename_photo(&copied, "bad.jpg").is_err());
        let (snap, old_edit) = recipe::load(&copied).unwrap();
        let mut edit = old_edit.unwrap();
        edit.protected = true;
        let snap = recipe::save(&copied, &snap, edit).unwrap();
        assert!(rename_photo(&copied, "protected.NEF").is_err());
        edit.protected = false;
        recipe::save(&copied, &snap, edit).unwrap();
        let target = rename_photo(&copied, "renamed.NEF").unwrap();
        assert!(!copied.exists());
        assert_eq!(fs::read(&target).unwrap(), b"original");
        assert_eq!(
            fs::read(recipe::path_for(&target).unwrap()).unwrap(),
            recipe_bytes
        );
        assert_eq!(fs::read(metadata(&target).unwrap()).unwrap(), b"metadata");
        assert!(old.exists());
    }
}
