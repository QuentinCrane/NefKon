//! Reversible photo/independent-record file operations with no-overwrite semantics.
use crate::{Result, mask_assets, recipe};
#[cfg(windows)]
mod case_rename;
#[cfg(windows)]
mod cross_volume;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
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
use crate::xmp::preset::local_path as metadata;
// An orphan record can silently supply adjustments to an unrelated photo.
// Check every destination, including record types absent from the source.
pub fn occupied_path(target: &Path) -> Result<Option<PathBuf>> {
    let parent = target.parent().ok_or("missing parent")?;
    if parent
        .components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case("NefKon Masks"))
    {
        return Err("photo destination cannot be inside the AI mask asset directory".into());
    }
    let masks_root = parent.join("NefKon Masks");
    match fs::symlink_metadata(&masks_root) {
        Ok(_) => check_record_directory(&masks_root, &parent.canonicalize()?)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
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
        mask_assets::asset_dir(target)?,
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

/// Read and validate the complete immutable per-photo asset inventory. Named
/// versions and undo snapshots can refer to assets outside the active recipe;
/// never garbage collect them as a side effect of a move or copy.
struct MaskInventory {
    files: Vec<PathBuf>,
    source_sha: Option<mask_assets::MaskAssetId>,
}

fn mask_inventory(source: &Path) -> Result<MaskInventory> {
    let mut referenced = std::collections::HashSet::new();
    let mut collect = |edit: crate::catalog::Edits| {
        referenced.extend(mask_assets::referenced_ids(&edit));
    };
    if let Some(edit) = recipe::load(source)?.1 {
        collect(edit);
    }
    for name in recipe::versions(source)? {
        collect(recipe::load_version(source, &name)?);
    }
    let dir = mask_assets::asset_dir(source)?;
    match fs::symlink_metadata(&dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && referenced.is_empty() => {
            return Ok(MaskInventory {
                files: vec![],
                source_sha: None,
            });
        }
        Err(e) => return Err(e.into()),
        Ok(_) => {}
    }
    let root = source
        .parent()
        .ok_or("missing source parent")?
        .canonicalize()?;
    let shared = dir.parent().ok_or("missing mask folder")?;
    check_record_directory(shared, &root)?;
    let shared = shared.canonicalize()?;
    check_record_directory(&dir, &shared)?;
    let hash = mask_assets::sha256_file(source)?;
    let mut files = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let id = mask_assets::id_from_filename(&entry.file_name())
            .ok_or("unknown mask directory entry; preserve original")?;
        if !entry.file_type()?.is_file() {
            return Err("mask asset must be a regular file".into());
        }
        mask_assets::verify_asset(source, id, hash)?;
        referenced.remove(&id);
        files.push(entry.path());
    }
    if !referenced.is_empty() {
        return Err("referenced AI mask is missing; preserve original photo".into());
    }
    Ok(MaskInventory {
        source_sha: (!files.is_empty()).then_some(hash),
        files,
    })
}

fn check_record_directory(dir: &Path, parent: &Path) -> Result<()> {
    let m = fs::symlink_metadata(dir)?;
    if !m.is_dir() || m.file_type().is_symlink() || dir.canonicalize()?.parent() != Some(parent) {
        return Err("record folder redirected outside photo library".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err("record folder reparse point".into());
        }
    }
    Ok(())
}

struct PhotoPlan {
    pairs: Vec<(PathBuf, PathBuf)>,
    mask_source_sha: Option<mask_assets::MaskAssetId>,
}

fn files(source: &Path, target: &Path) -> Result<Vec<(PathBuf, PathBuf)>> {
    Ok(photo_plan(source, target)?.pairs)
}

fn photo_plan(source: &Path, target: &Path) -> Result<PhotoPlan> {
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
    let target_masks = mask_assets::asset_dir(target)?;
    let inventory = mask_inventory(source)?;
    for from in inventory.files {
        let name = from.file_name().ok_or("invalid mask name")?;
        pairs.push((from.clone(), target_masks.join(name)));
    }
    if pairs.iter().any(|(_, t)| t.exists()) {
        return Err("target photo or independent record already exists".into());
    }
    Ok(PhotoPlan {
        pairs,
        mask_source_sha: inventory.source_sha,
    })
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
    crate::mask_assets::verify_references(source, &edits)?;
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
    let plan = photo_plan(source, &target)?;
    copy_planned(source, root, target, snapshot, plan)
}

fn copy_planned(
    source: &Path,
    root: &Path,
    target: PathBuf,
    snapshot: Option<(PathBuf, Vec<u8>)>,
    plan: PhotoPlan,
) -> Result<PathBuf> {
    let PhotoPlan {
        mut pairs,
        mask_source_sha: expected,
    } = plan;
    if let Some((path, _)) = &snapshot {
        pairs.retain(|(_, dst)| dst != path);
        pairs.push((recipe::path_for(source)?, path.clone()));
    }
    // Inventory already verified every asset against this exact original SHA.
    // Recheck paths upon opening and hash each complete staged file, instead
    // of reading all source contents twice before staging.
    let target_masks = mask_assets::asset_dir(&target)?;
    // Stage every file first. A failed read or invalid directory cannot publish a
    // partially copied photo. Commit the photo last so browsers see its records.
    let target_mask_ids = pairs
        .iter()
        .filter(|(_, t)| t.parent() == Some(target_masks.as_path()))
        .map(|(_, t)| {
            mask_assets::id_from_filename(t.file_name().unwrap())
                .expect("already validated mask name")
        })
        .collect::<std::collections::HashSet<_>>();
    let target_versions = target
        .parent()
        .unwrap()
        .join("NefKon Versions")
        .join(target.file_name().unwrap());
    let target_recipe = recipe::path_for(&target)?;
    let mut mask_dir_created = false;
    let mut staged = Vec::new();
    for (s, t) in pairs {
        let parent = t.parent().ok_or("missing target parent")?;
        if let Some(ancestor) = parent.ancestors().find(|dir| dir.exists())
            && !ancestor.canonicalize()?.starts_with(root)
        {
            return Err("target records redirect outside selected folder".into());
        }
        if parent == target_masks {
            let shared = target_masks.parent().ok_or("missing mask root")?;
            prepare_record_folder(root, shared)?;
            check_record_directory(shared, root)?;
            if !mask_dir_created {
                fs::create_dir(parent)?;
                mask_dir_created = true;
            }
            check_record_directory(parent, &shared.canonicalize()?)?;
        } else {
            fs::create_dir_all(parent)?;
        }
        if !parent.canonicalize()?.starts_with(root) {
            return Err("target records redirect outside selected folder".into());
        }
        let mut file = copy_stage(parent)?;
        if let Some((path, bytes)) = &snapshot
            && *path == t
        {
            file.write_all(bytes)?;
        } else if t.parent() == Some(target_masks.as_path()) {
            let id =
                mask_assets::id_from_filename(t.file_name().ok_or("missing target mask name")?)
                    .ok_or("invalid target mask filename")?;
            std::io::copy(
                &mut mask_assets::open_inventory_asset(source, id)?,
                &mut file,
            )?;
        } else {
            if s == source && !fs::symlink_metadata(&s)?.is_file() {
                return Err("source changed or is no longer a regular photo file".into());
            }
            std::io::copy(&mut File::open(&s)?, &mut file)?;
        }
        file.flush()?;
        file.as_file().sync_all()?;
        if let Some(expected_sha) = if s == source {
            expected
        } else if t.parent() == Some(target_masks.as_path()) {
            Some(
                mask_assets::id_from_filename(t.file_name().ok_or("missing mask name")?)
                    .ok_or("invalid target mask filename")?,
            )
        } else {
            None
        } && mask_assets::sha256_file(file.path())? != expected_sha
        {
            return Err("staged photo or mask changed during copy".into());
        }
        // A concurrent editor may have published a newer recipe while
        // the copy was staged. Never publish a photo whose staged recipe or
        // version references an asset outside the verified staged inventory.
        if t == target_recipe || t.parent() == Some(target_versions.as_path()) {
            let mut data = Vec::new();
            File::open(file.path())?
                .take(65537)
                .read_to_end(&mut data)?;
            if data.len() > 65536 {
                return Err("oversized staged recipe; original preserved".into());
            }
            let edit = recipe::decode_toml(&data)?;
            for id in mask_assets::referenced_ids(&edit) {
                if !target_mask_ids.contains(&id) {
                    return Err(
                        "staged recipe refers to an uncopied mask; original preserved".into(),
                    );
                }
            }
        }
        staged.push((file, t));
    }
    if let Err(error) = publish_copy(staged, |_| Ok(())) {
        // A version directory is not itself an owned file handle. Do not
        // remove it by path, because a concurrent writer may have replaced
        // or populated it. Explicitly report it if recovery may be needed.
        let version_dir = root
            .join("NefKon Versions")
            .join(target.file_name().ok_or("missing name")?);
        if mask_dir_created {
            return Err(format!(
                "{error}; verify retained mask directory {}",
                target_masks.display()
            )
            .into());
        }
        if version_dir.exists() {
            return Err(format!(
                "{error}; verify retained version directory {}",
                version_dir.display()
            )
            .into());
        }
        return Err(error);
    }
    Ok(target)
}

fn copy_stage(parent: &Path) -> Result<tempfile::NamedTempFile> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Open the exact new staging object with DELETE access; do not share
        // write access. The same handle follows its atomic publication and
        // can safely retire only that output on a later failure.
        Ok(tempfile::Builder::new().make_in(parent, |p| {
            OpenOptions::new()
                .read(true)
                .write(true)
                .access_mode(0x8000_0000 | 0x4000_0000 | 0x0001_0000)
                .share_mode(1 | 4)
                .create_new(true)
                .open(p)
        })?)
    }
    #[cfg(not(windows))]
    {
        Ok(tempfile::NamedTempFile::new_in(parent)?)
    }
}

fn publish_copy(
    staged: Vec<(tempfile::NamedTempFile, PathBuf)>,
    mut before_publish: impl FnMut(&Path) -> Result<()>,
) -> Result<()> {
    let mut published: Vec<(File, PathBuf)> = Vec::new();
    for (file, path) in staged.into_iter().rev() {
        let result = before_publish(&path)
            .and_then(|()| file.persist_noclobber(&path).map_err(|e| e.error.into()));
        match result {
            Ok(handle) => published.push((handle, path)),
            Err(error) => {
                let mut recovery = Vec::new();
                for (handle, created) in published.into_iter().rev() {
                    #[cfg(windows)]
                    let removed = nefkon_windows_file_ops::discard_created_file(&handle).is_ok();
                    #[cfg(not(windows))]
                    let removed = false;
                    drop(handle);
                    // An unknown/unverifiable path is never force-deleted. The
                    // recovery report identifies all outputs that might remain.
                    if !removed {
                        recovery.push(created.display().to_string());
                    }
                }
                return Err(format!(
                    "copy failed at {}: {error}; retained/recovery paths: {}",
                    path.display(),
                    recovery.join("; ")
                )
                .into());
            }
        }
    }
    Ok(())
}
pub fn rename_photo(source: &Path, new_name: &str) -> Result<PathBuf> {
    validate_leaf(new_name)?;
    relocate_checked(source, source.with_file_name(new_name), None, None)
}

pub(crate) fn relocate_checked(
    source: &Path,
    target: PathBuf,
    sidecar: Option<&crate::nikon::Snapshot>,
    transfer: Option<(PathBuf, PathBuf, &recipe::Snapshot)>,
) -> Result<PathBuf> {
    let new_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("missing name")?;
    validate_leaf(new_name)?;
    if source
        .extension()
        .map(|v| v.to_string_lossy().to_lowercase())
        != target
            .extension()
            .map(|v| v.to_string_lossy().to_lowercase())
    {
        return Err("rename must retain original extension".into());
    }
    #[cfg(windows)]
    let case_only = case_rename::is_case_only(source, &target)?;
    let original = crate::nikon::sidecar_for(source).ok_or("missing sidecar path")?;
    if sidecar.is_none() && original.try_exists()? {
        return Err("需单独确认同步重命名尼康旁文件".into());
    }
    // Respect active recipe and XMP writers at both names. Keep their lock
    // files at their original paths, just as the save routines do.
    let mut locks = Vec::new();
    let mut locked_paths = std::collections::HashSet::new();
    for photo in [source, &target] {
        for record in [recipe::path_for(photo)?, metadata(photo)?] {
            let path = record.with_extension("lock");
            match fs::symlink_metadata(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
                Ok(m) if !m.is_file() => return Err("记录锁路径异常".into()),
                _ => {}
            }
            if !fs::symlink_metadata(path.parent().ok_or("missing lock folder")?)?.is_dir() {
                return Err("记录锁目录已重定向".into());
            }
            if !locked_paths.insert(path.canonicalize()?) {
                continue;
            }
            let file = OpenOptions::new().read(true).write(true).open(&path)?;
            file.try_lock()
                .map_err(|_| "另一窗口正在保存配方或元数据，请稍后重试")?;
            locks.push(file);
        }
    }
    if recipe::load(source)?.1.is_some_and(|e| e.protected) {
        return Err("photo has independent protection enabled".into());
    }
    #[cfg(windows)]
    let mut pairs = if case_only {
        case_rename::pairs(source, &target)?
    } else {
        files(source, &target)?
    };
    #[cfg(not(windows))]
    let mut pairs = files(source, &target)?;
    if let Some(record) = sidecar {
        let record_dir = original.parent().ok_or("missing NKSC_PARAM")?;
        let source_root = source.parent().ok_or("missing parent")?.canonicalize()?;
        let canonical_dir = record_dir.canonicalize()?;
        if !fs::symlink_metadata(&original)?.is_file()
            || !fs::symlink_metadata(record_dir)?.is_dir()
            || canonical_dir.parent() != Some(source_root.as_path())
            || original.canonicalize()?.parent() != Some(canonical_dir.as_path())
        {
            return Err("旁文件路径已改变，拒绝重命名".into());
        }
        record.check_current()?;
        pairs.push((
            original,
            crate::nikon::sidecar_for(&target).ok_or("invalid destination")?,
        ));
    }
    // Try no-clobber hard links first. Only a volume boundary permits copying.
    let destination = target.parent().ok_or("missing destination")?;
    let root = destination.canonicalize()?;
    // Publish the profile record last, retire it first. The caller holds
    // sync.lock and supplies both paths within the same settings folder.
    let profile_count = usize::from(transfer.is_some());
    if let Some((old, new, saved)) = transfer {
        saved.verify(source)?;
        pairs.insert(0, (old, new));
    }
    #[cfg(windows)]
    if case_only {
        case_rename::transfer(&pairs)?;
        return Ok(target);
    }
    let photo_pairs = &pairs[profile_count..];
    #[cfg(windows)]
    for (s, _) in &pairs {
        use std::os::windows::fs::OpenOptionsExt;
        if fs::metadata(s)?.permissions().readonly() {
            return Err(format!("文件为只读，无法改名 {}", s.display()).into());
        }
        // A handle denying DELETE also prevents rolling back a newly made
        // hard link. Check this before publishing any of the new names.
        const DELETE: u32 = 0x0001_0000;
        OpenOptions::new()
            .access_mode(DELETE)
            .open(s)
            .map_err(|e| format!("文件被占用或没有改名权限 {}：{e}", s.display()))?;
    }
    // Only create shared record folders directly below the selected root.
    // The per-photo versions folder must be new, even on a retry.
    let source_versions = source
        .parent()
        .ok_or("missing parent")?
        .join("NefKon Versions");
    let old_versions = source_versions.join(source.file_name().ok_or("missing name")?);
    let versions = destination.join("NefKon Versions");
    let new_versions = versions.join(new_name);
    let old_masks = mask_assets::asset_dir(source)?;
    let new_masks = mask_assets::asset_dir(&target)?;
    let mut created_versions = false;
    let mut created_masks = false;
    // Preflight every destination before linking any bytes, so directory errors cannot leave aliases.
    for (_, t) in photo_pairs {
        let parent = t.parent().ok_or("missing renamed record directory")?;
        if parent == new_versions {
            created_versions = true;
            continue;
        }
        if parent == new_masks {
            created_masks = true;
            continue;
        }
        if parent != destination {
            prepare_record_folder(&root, parent)?;
        }
    }
    if created_versions {
        prepare_record_folder(&root, &versions)?;
        let source_root = source.parent().ok_or("missing source")?.canonicalize()?;
        if !fs::symlink_metadata(&source_versions)?.is_dir()
            || source_versions.canonicalize()?.parent() != Some(source_root.as_path())
            || !fs::symlink_metadata(&old_versions)?.is_dir()
        {
            return Err("version directory redirected".into());
        }
        fs::create_dir(&new_versions)?;
    }
    if created_masks {
        let shared = new_masks.parent().ok_or("missing mask destination root")?;
        prepare_record_folder(&root, shared)?;
        check_record_directory(shared, &root)?;
        // The per-photo directory must be absent (even an empty orphan is a conflict).
        fs::create_dir(&new_masks)?;
        check_record_directory(&new_masks, &shared.canonicalize()?)?;
    }
    let mut made: Vec<&Path> = Vec::new();
    // Publish the new photo after its records. Retire the old photo first.
    for (s, t) in pairs.iter().rev() {
        if let Err(e) = fs::hard_link(s, t) {
            #[cfg(windows)]
            if link_unavailable(&e) {
                // Some record/profile paths may have already been linked before
                // encountering a FAT/exFAT filesystem or volume boundary.
                for path in made.iter().rev() {
                    fs::remove_file(path)?;
                }
                // Native no-replace moves need no second full-photo copy on
                // FAT/exFAT, even on a nearly full card. A different mount
                // root or unknown volume uses verified copy/retire instead.
                let same_volume = pairs.iter().all(|(s, t)| {
                    s.parent().zip(t.parent()).is_some_and(|(a, b)| {
                        nefkon_windows_file_ops::same_volume(a, b).unwrap_or(false)
                    })
                });
                let result = if same_volume {
                    case_rename::transfer(&pairs)
                } else {
                    cross_volume::transfer(&pairs)
                };
                if created_versions {
                    let _ = fs::remove_dir(if result.is_ok() {
                        &old_versions
                    } else {
                        &new_versions
                    });
                }
                if created_masks {
                    let _ = fs::remove_dir(if result.is_ok() {
                        &old_masks
                    } else {
                        &new_masks
                    });
                }
                return result.map(|()| target);
            }
            for p in made.iter().rev() {
                let _ = fs::remove_file(p);
            }
            if created_versions {
                let _ = fs::remove_dir(&new_versions);
            }
            if created_masks {
                let _ = fs::remove_dir(&new_masks);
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
                if created_versions {
                    let _ = fs::remove_dir(&new_versions);
                }
            }
            if restored && created_masks {
                let _ = fs::remove_dir(&new_masks);
            }
            return Err(format!(
                "rename incomplete; data preserved in linked paths; restoration {restored}: {e}"
            )
            .into());
        }
        removed.push((s, t));
    }
    if created_versions {
        let _ = fs::remove_dir(old_versions);
    }
    if created_masks {
        let _ = fs::remove_dir(old_masks);
    }
    drop(locks);
    Ok(target)
}

#[cfg(windows)]
fn link_unavailable(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::CrossesDevices | std::io::ErrorKind::Unsupported
    ) || matches!(error.raw_os_error(), Some(1 | 17 | 50))
}

fn prepare_record_folder(root: &Path, dir: &Path) -> Result<()> {
    if dir.parent().ok_or("missing parent")?.canonicalize()? != root {
        return Err("record folder outside destination".into());
    }
    if !dir.try_exists()? {
        fs::create_dir(dir)?;
    }
    if !fs::symlink_metadata(dir)?.is_dir() || dir.canonicalize()?.parent() != Some(root) {
        return Err("目标记录目录已重定向，拒绝操作".into());
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture_mask(
        photo: &Path,
        label: &str,
        pixels: [u8; 4],
    ) -> Result<(crate::catalog::Edits, mask_assets::MaskAssetId)> {
        use crate::masks::{MaskOp, MaskShape};
        let id = mask_assets::store(
            photo,
            &mask_assets::MaskMetadata {
                source_sha256: mask_assets::sha256_file(photo)?,
                model_sha256: [7; 32],
                model_id: "fixture".into(),
                model_version: "v1".into(),
                label: label.into(),
                preprocess: "full-frame".into(),
                source_width: 4,
                source_height: 4,
                width: 2,
                height: 2,
            },
            &pixels,
        )?;
        let mut edit = crate::catalog::Edits::default();
        let layer = edit.masks.add_layer().ok_or("fixture layer")?;
        edit.masks
            .push_component(layer, MaskOp::Add, MaskShape::Raster { content_sha256: id })
            .ok_or("fixture component")?;
        edit.masks.layers[layer].adjustments.ev = 1.;
        Ok((edit, id))
    }

    #[test]
    fn mask_asset_handoff_save_as_and_relocation_preserve_history_and_orphans() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let src = new_folder(temp.path(), "source")?;
        let dst = new_folder(temp.path(), "destination")?;
        let ordinary = new_folder(temp.path(), "ordinary")?;
        let photo = src.join("Photo.NEF");
        fs::write(&photo, b"camera bytes")?;
        let (first, id1) = fixture_mask(&photo, "sky", [0, 30, 128, 255])?;
        let (second, id2) = fixture_mask(&photo, "person", [255, 1, 0, 0])?;
        recipe::save(&photo, &Default::default(), second)?;
        recipe::save_version(&photo, "historical", first)?;
        // An immutable unreferenced sidecar may still be required by a live
        // undo state. Preserve it, don't garbage-collect it during transfer.
        let (live, id3) = fixture_mask(&photo, "undo", [4, 5, 6, 7])?;
        let keep = |p: &Path| -> Result<()> {
            for id in [id1, id2, id3] {
                assert_eq!(
                    mask_assets::sha256_file(&mask_assets::asset_path(p, id)?)?,
                    id
                );
            }
            assert_eq!(recipe::load_version(p, "historical")?, first);
            mask_assets::MaskAssets::load(p, &first)?;
            if let Some(current) = recipe::load(p)?.1 {
                mask_assets::MaskAssets::load(p, &current)?;
            }
            Ok(())
        };
        let pure = crate::ingest::copy_directory(&src, &ordinary, true, |_, _, _| {})?;
        assert_eq!(pure.copied, 1);
        assert!(!mask_assets::asset_dir(&ordinary.join("Photo.NEF"))?.exists());
        let result = crate::ingest::copy_library(&src, &dst, true, || false, |_, _, _| {})?;
        assert_eq!(result.copied, 1);
        assert!(result.errors.is_empty());
        let copied = dst.join("Photo.NEF");
        keep(&copied)?;
        assert_eq!(recipe::load(&copied)?.1, Some(second));
        let saved = dst.join("Saved.NEF");
        save_as(&photo, &saved, live)?;
        keep(&saved)?;
        assert_eq!(recipe::load(&saved)?.1, Some(live));
        assert_eq!(recipe::load(&photo)?.1, Some(second));
        let renamed = rename_photo(&copied, "Renamed.NEF")?;
        assert!(!copied.exists());
        assert!(!mask_assets::asset_dir(&copied)?.exists());
        keep(&renamed)?;
        assert_eq!(recipe::load(&renamed)?.1, Some(second));
        let moved = src.join("Renamed.NEF");
        relocate_checked(&renamed, moved.clone(), None, None)?;
        assert!(!renamed.exists());
        assert!(!mask_assets::asset_dir(&renamed)?.exists());
        keep(&moved)?;
        assert_eq!(fs::read(&photo)?, b"camera bytes");
        assert_eq!(fs::read(&saved)?, b"camera bytes");
        assert_eq!(fs::read(&moved)?, b"camera bytes");
        Ok(())
    }

    #[test]
    fn raster_asset_tamper_and_wrong_source_prevent_publish() -> Result<()> {
        let d = tempfile::tempdir()?;
        let source = d.path().join("first.NEF");
        let other = d.path().join("other.NEF");
        fs::write(&source, b"first bytes")?;
        fs::write(&other, b"different camera bytes")?;
        let (mut edit, id) = fixture_mask(&source, "subject", [0, 0, 255, 128])?;
        let snapshot = recipe::save(&source, &Default::default(), edit)?;
        let original_recipe = fs::read(recipe::path_for(&source)?)?;
        let asset = mask_assets::asset_path(&source, id)?;
        let bytes = fs::read(&asset)?;
        let unrelated = mask_assets::asset_path(&other, id)?;
        fs::create_dir_all(unrelated.parent().unwrap())?;
        fs::write(&unrelated, &bytes)?;
        assert!(recipe::save(&other, &Default::default(), edit).is_err());
        assert!(recipe::save_version(&other, "wrong source", edit).is_err());
        assert!(!recipe::path_for(&other)?.exists());
        edit.masks.layers[0].disabled = true;
        fs::write(&asset, b"tampered")?;
        assert!(recipe::save(&source, &snapshot, edit).is_err());
        assert!(recipe::save_version(&source, "tampered", edit).is_err());
        assert_eq!(fs::read(recipe::path_for(&source)?)?, original_recipe);
        let output = d.path().join("Copy.NEF");
        assert!(save_as(&source, &output, edit).is_err());
        assert!(rename_photo(&source, "Copy.NEF").is_err());
        assert!(!output.exists());
        assert_eq!(fs::read(&source)?, b"first bytes");
        fs::write(&asset, &bytes)?;
        // Even an empty orphan destination mask directory cannot be reused.
        let orphan = mask_assets::asset_dir(&output)?;
        fs::create_dir_all(&orphan)?;
        assert!(save_as(&source, &output, edit).is_err());
        assert!(rename_photo(&source, "Copy.NEF").is_err());
        assert!(orphan.is_dir());
        assert_eq!(mask_assets::sha256_file(&asset)?, id);
        Ok(())
    }

    #[test]
    fn planned_copy_rejects_original_and_asset_changes_before_stage() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        let source_dir = new_folder(&root, "source")?;
        let destination = new_folder(&root, "destination")?;
        let source = source_dir.join("Photo.NEF");
        let original = b"camera bytes";
        fs::write(&source, original)?;
        let (edit, id) = fixture_mask(&source, "subject", [0, 64, 128, 255])?;
        recipe::save(&source, &Default::default(), edit)?;
        let asset = mask_assets::asset_path(&source, id)?;
        let unchanged_asset = fs::read(&asset)?;
        let unchanged_recipe = fs::read(recipe::path_for(&source)?)?;

        let first = destination.join("First.NEF");
        let plan = photo_plan(&source, &first)?;
        assert_eq!(
            plan.mask_source_sha,
            Some(mask_assets::sha256_file(&source)?)
        );
        fs::write(&source, b"Camera bytes")?; // same length, different bytes
        assert!(
            copy_planned(&source, &destination, first.clone(), None, plan)
                .unwrap_err()
                .to_string()
                .contains("staged photo or mask changed")
        );
        assert!(!first.exists());
        assert!(!recipe::path_for(&first)?.exists());
        assert_eq!(fs::read(&source)?, b"Camera bytes");
        fs::write(&source, original)?;

        let second = destination.join("Second.NEF");
        let plan = photo_plan(&source, &second)?;
        let mut invalid = unchanged_asset.clone();
        *invalid.last_mut().unwrap() ^= 1;
        fs::write(&asset, &invalid)?;
        assert!(
            copy_planned(&source, &destination, second.clone(), None, plan)
                .unwrap_err()
                .to_string()
                .contains("staged photo or mask changed")
        );
        assert!(!second.exists());
        assert!(!recipe::path_for(&second)?.exists());
        assert!(!mask_assets::asset_path(&second, id)?.exists());
        assert_eq!(fs::read(&source)?, original);
        assert_eq!(fs::read(&asset)?, invalid);
        assert_eq!(fs::read(recipe::path_for(&source)?)?, unchanged_recipe);

        fs::write(&asset, &unchanged_asset)?;
        let third = destination.join("Third.NEF");
        let plan = photo_plan(&source, &third)?;
        assert_eq!(
            copy_planned(&source, &destination, third.clone(), None, plan)?,
            third
        );
        assert_eq!(fs::read(&third)?, original);
        assert_eq!(fs::read(recipe::path_for(&third)?)?, unchanged_recipe);
        assert_eq!(
            fs::read(mask_assets::asset_path(&third, id)?)?,
            unchanged_asset
        );
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn case_only_rename_preserves_mask_assets_and_recipe_binding() -> Result<()> {
        let d = tempfile::tempdir()?;
        let source = d.path().join("Before.NEF");
        fs::write(&source, b"camera source")?;
        let (edit, id) = fixture_mask(&source, "sky", [0, 0, 200, 255])?;
        recipe::save(&source, &Default::default(), edit)?;
        recipe::save_version(&source, "version", edit)?;
        let renamed = rename_photo(&source, "before.nef")?;
        assert_eq!(renamed, d.path().join("before.nef"));
        assert_eq!(recipe::load(&renamed)?.1, Some(edit));
        assert_eq!(recipe::load_version(&renamed, "version")?, edit);
        mask_assets::MaskAssets::load(&renamed, &edit)?;
        assert_eq!(
            mask_assets::sha256_file(&mask_assets::asset_path(&renamed, id)?)?,
            id
        );
        Ok(())
    }

    #[test]
    fn copy_publish_late_collision_preserves_foreign_photo_and_reports_or_rolls_back() -> Result<()>
    {
        let d = tempfile::tempdir()?;
        let photo = d.path().join("photo.NEF");
        let edit = d.path().join("edit.toml");
        let mut staged_photo = copy_stage(d.path())?;
        staged_photo.write_all(b"raw")?;
        let mut staged_edit = copy_stage(d.path())?;
        staged_edit.write_all(b"edit")?;
        let result = publish_copy(
            vec![(staged_photo, photo.clone()), (staged_edit, edit.clone())],
            |path| {
                if path == photo {
                    fs::write(&photo, b"foreign")?;
                }
                Ok(())
            },
        );
        assert!(result.is_err());
        assert_eq!(fs::read(&photo)?, b"foreign");
        #[cfg(windows)]
        assert!(
            !edit.exists(),
            "the exact published edit should be rolled back"
        );
        #[cfg(not(windows))]
        {
            assert_eq!(fs::read(&edit)?, b"edit");
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains(edit.to_str().unwrap())
            );
        }
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn copy_rollback_never_deletes_concurrent_replacement_by_path() -> Result<()> {
        let d = tempfile::tempdir()?;
        let photo = d.path().join("photo.NEF");
        let edit = d.path().join("edit.toml");
        let moved = d.path().join("our-edit.toml");
        let mut staged_photo = copy_stage(d.path())?;
        staged_photo.write_all(b"raw")?;
        let mut staged_edit = copy_stage(d.path())?;
        staged_edit.write_all(b"edit")?;
        let result = publish_copy(
            vec![(staged_photo, photo.clone()), (staged_edit, edit.clone())],
            |path| {
                if path == photo {
                    nefkon_windows_file_ops::move_path_no_replace(&edit, &moved)?;
                    fs::write(&edit, b"foreign edit")?;
                    fs::write(&photo, b"foreign raw")?;
                }
                Ok(())
            },
        );
        assert!(result.is_err());
        assert_eq!(fs::read(&photo)?, b"foreign raw");
        assert_eq!(fs::read(&edit)?, b"foreign edit");
        assert!(!moved.exists());
        Ok(())
    }

    #[test]
    fn relocation_waits_for_active_source_and_target_editors() -> Result<()> {
        let d = tempfile::tempdir()?;
        let src = d.path().join("before.NEF");
        let dst = d.path().join("after.NEF");
        fs::write(&src, b"photo")?;
        for photo in [&src, &dst] {
            for record in [recipe::path_for(photo)?, metadata(photo)?] {
                fs::create_dir_all(record.parent().unwrap())?;
                let held = File::create(record.with_extension("lock"))?;
                held.try_lock()?;
                assert!(rename_photo(&src, "after.NEF").is_err());
                assert_eq!(fs::read(&src)?, b"photo");
                assert_eq!(occupied_path(&dst)?, None);
            }
        }
        assert_eq!(rename_photo(&src, "after.NEF")?, dst);
        Ok(())
    }
    #[test]
    fn move_preserves_sibling_and_all_independent_records() -> Result<()> {
        use crate::nikon::sync::RenamePlan;
        let d = tempfile::tempdir()?;
        let dest = new_folder(d.path(), "已选")?;
        let src = d.path().join("作品.NEF");
        let jpg = src.with_extension("JPG");
        fs::write(&src, b"raw")?;
        fs::write(&jpg, b"jpeg")?;
        let edits = crate::catalog::Edits {
            rating: 4,
            ..Default::default()
        };
        let saved = recipe::save(&src, &Default::default(), edits)?;
        recipe::save_version(&src, "初稿", edits)?;
        let xmp = metadata(&src)?;
        fs::create_dir_all(xmp.parent().unwrap())?;
        fs::write(&xmp, b"xmp")?;
        let plan = || RenamePlan::inspect(None, &src);
        for invalid in [d.path(), xmp.parent().unwrap(), Path::new("relative")] {
            assert!(plan()?.move_to(invalid, false, false).is_err());
        }
        let moved = plan()?.move_to(&dest, false, false)?;
        assert_eq!(fs::read(jpg)?, b"jpeg");
        assert_eq!(occupied_path(&src)?, None);
        saved.verify(&moved)?;
        assert_eq!(recipe::load_version(&moved, "初稿")?, edits);
        assert_eq!(fs::read(metadata(&moved)?)?, b"xmp");
        assert_eq!(
            RenamePlan::inspect(None, &moved)?.move_to(d.path(), false, false)?,
            src
        );
        Ok(())
    }
    #[test]
    fn versioned_rename_can_retry_after_collision_and_return_to_original_name() -> Result<()> {
        let d = tempfile::tempdir()?;
        let src = d.path().join("before.NEF");
        let dst = d.path().join("after.NEF");
        fs::write(&src, b"photo")?;
        recipe::save_version(&src, "first", Default::default())?;
        let old = d.path().join("old.toml");
        let occupied = d.path().join("occupied.toml");
        fs::write(&old, b"profile")?;
        fs::write(&occupied, b"foreign")?;
        // Simulate a collision at the last link, after publishing the photo.
        let transfer = (old.clone(), occupied.clone(), &recipe::Snapshot::default());
        assert!(relocate_checked(&src, dst.clone(), None, Some(transfer)).is_err());
        assert_eq!(fs::read(old)?, b"profile");
        assert_eq!(fs::read(occupied)?, b"foreign");
        assert_eq!(occupied_path(&dst)?, None);
        assert_eq!(rename_photo(&src, "after.NEF")?, dst);
        assert_eq!(rename_photo(&dst, "before.NEF")?, src);
        assert_eq!(recipe::versions(&src)?, ["first"]);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn record_folder_case_aliases_do_not_block_move() -> Result<()> {
        let d = tempfile::tempdir()?;
        let src = d.path().join("before.NEF");
        let out = d.path().join("destination");
        fs::write(&src, b"photo")?;
        fs::create_dir(&out)?;
        fs::create_dir(d.path().join("NEFKON VERSIONS"))?;
        fs::create_dir(out.join("NEFKON VERSIONS"))?;
        fs::create_dir(out.join("NEFKON EDITS"))?;
        recipe::save(
            &src,
            &Default::default(),
            crate::catalog::Edits {
                rating: 4,
                ..Default::default()
            },
        )?;
        recipe::save_version(&src, "version", Default::default())?;
        let dst = out.join("before.NEF");
        assert_eq!(relocate_checked(&src, dst.clone(), None, None)?, dst);
        assert!(!src.exists());
        assert_eq!(recipe::load(&dst)?.1.unwrap().rating, 4);
        assert_eq!(recipe::versions(&dst)?, ["version"]);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn windows_busy_record_prevents_publishing_aliases() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let d = tempfile::tempdir()?;
        let src = d.path().join("before.NEF");
        let dst = d.path().join("after.NEF");
        fs::write(&src, b"photo")?;
        let xmp = metadata(&src)?;
        fs::create_dir_all(xmp.parent().unwrap())?;
        fs::write(&xmp, b"metadata")?;
        let reader = OpenOptions::new().read(true).share_mode(1).open(&xmp)?;
        assert!(rename_photo(&src, "after.NEF").is_err());
        assert_eq!(occupied_path(&dst)?, None);
        assert_eq!(fs::read(&src)?, b"photo");
        drop(reader);
        assert_eq!(rename_photo(&src, "after.NEF")?, dst);
        assert_eq!(fs::read(metadata(&dst)?)?, b"metadata");
        Ok(())
    }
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
