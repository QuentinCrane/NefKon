//! Windows case-only and no-hardlink relocation. Use same-volume, no-replace native renames
//! through private temporary names; no hard-link support is required.
use super::*;
use std::os::windows::fs::OpenOptionsExt;

pub(super) fn is_case_only(source: &Path, target: &Path) -> Result<bool> {
    if source.file_name() == target.file_name()
        || source
            .parent()
            .ok_or("missing source parent")?
            .canonicalize()?
            != target
                .parent()
                .ok_or("missing target parent")?
                .canonicalize()?
    {
        return Ok(false);
    }
    match target.canonicalize() {
        Ok(path) => Ok(source.canonicalize()? == path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn alias_or_vacant(source: &Path, target: &Path) -> Result<()> {
    match fs::symlink_metadata(target) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
        Ok(m) if m.is_file() || m.is_dir() => {
            if source.canonicalize().ok() == Some(target.canonicalize()?) {
                Ok(())
            } else {
                Err(format!("destination already exists: {}", target.display()).into())
            }
        }
        Ok(_) => Err("destination is a link or invalid path".into()),
    }
}

pub(super) fn pairs(source: &Path, target: &Path) -> Result<Vec<(PathBuf, PathBuf)>> {
    if !fs::symlink_metadata(source)?.is_file() {
        return Err("source must be regular photo file".into());
    }
    let root = source
        .parent()
        .ok_or("missing source directory")?
        .canonicalize()?;
    let version = |path: &Path| -> Result<PathBuf> {
        Ok(path
            .parent()
            .ok_or("missing parent")?
            .join("NefKon Versions")
            .join(path.file_name().ok_or("missing name")?))
    };
    let mut pairs = vec![(source.to_owned(), target.to_owned())];
    for (s, t) in [
        (recipe::path_for(source)?, recipe::path_for(target)?),
        (metadata(source)?, metadata(target)?),
        (version(source)?, version(target)?),
    ] {
        alias_or_vacant(&s, &t)?;
        match fs::symlink_metadata(&s) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
            Ok(m) if m.is_file() => {}
            Ok(m) if m.is_dir() && s == version(source)? => {
                for entry in fs::read_dir(&s)? {
                    let entry = entry?;
                    if !entry.file_type()?.is_file()
                        || !entry.path().extension().is_some_and(|v| v == "toml")
                    {
                        return Err("unknown version directory entry; preserve original".into());
                    }
                }
            }
            Ok(_) => return Err("record is a link or has invalid type".into()),
        }
        if !s.canonicalize()?.starts_with(&root)
            || !fs::symlink_metadata(s.parent().ok_or("missing record directory")?)?.is_dir()
        {
            return Err("record redirects outside photo directory".into());
        }
        pairs.push((s, t));
    }
    let masks_from = mask_assets::asset_dir(source)?;
    let masks_to = mask_assets::asset_dir(target)?;
    alias_or_vacant(&masks_from, &masks_to)?;
    // Validate all immutable assets and version references first, then move
    // the entire per-photo directory as one journalled native transaction.
    let _ = mask_inventory(source)?;
    if masks_from.try_exists()? {
        let shared = masks_from.parent().ok_or("missing masks root")?;
        check_record_directory(shared, &root)?;
        check_record_directory(&masks_from, &shared.canonicalize()?)?;
        pairs.push((masks_from, masks_to));
    }
    alias_or_vacant(
        &crate::nikon::sidecar_for(source).ok_or("missing sidecar")?,
        &crate::nikon::sidecar_for(target).ok_or("missing target sidecar")?,
    )?;
    Ok(pairs)
}

fn native_no_clobber(source: &Path, target: &Path) -> Result<()> {
    nefkon_windows_file_ops::move_path_no_replace(source, target)?;
    Ok(())
}

#[derive(Clone, Copy)]
enum State {
    Original,
    Temporary,
    Final,
}
struct Entry<'a> {
    source: &'a Path,
    target: &'a Path,
    temp: PathBuf,
    state: State,
}
impl Drop for Entry<'_> {
    fn drop(&mut self) {
        // Never recursively delete a recovery directory: in an unexpected
        // panic or rollback failure it can hold the user's original bytes.
        let _ = fs::remove_dir(&self.temp);
    }
}
impl Entry<'_> {
    fn intermediate(&self) -> PathBuf {
        self.temp.join("original")
    }
    fn stage(&mut self) -> Result<()> {
        native_no_clobber(self.source, &self.intermediate())?;
        self.state = State::Temporary;
        Ok(())
    }
    fn publish(&mut self) -> Result<()> {
        native_no_clobber(&self.intermediate(), self.target)?;
        self.state = State::Final;
        Ok(())
    }
    fn rollback(&mut self) -> Result<()> {
        if matches!(self.state, State::Final) {
            native_no_clobber(self.target, &self.intermediate())?;
            self.state = State::Temporary;
        }
        if matches!(self.state, State::Temporary) {
            native_no_clobber(&self.intermediate(), self.source)?;
            self.state = State::Original;
        }
        Ok(())
    }
}
pub(super) fn transfer(pairs: &[(PathBuf, PathBuf)]) -> Result<()> {
    let mut entries = Vec::new();
    for (source, target) in pairs {
        if source == target {
            continue;
        }
        alias_or_vacant(source, target)?;
        let m = fs::symlink_metadata(source)?;
        if m.is_file() {
            if m.permissions().readonly() {
                return Err("source is read-only".into());
            }
            // Reject files that another process is holding without DELETE sharing.
            OpenOptions::new().access_mode(0x0001_0000).open(source)?;
        } else if !m.is_dir() {
            return Err("invalid source type".into());
        }
        let temp = tempfile::Builder::new()
            .prefix(".nefkon-case-")
            .tempdir_in(source.parent().ok_or("missing source parent")?)?
            .keep();
        entries.push(Entry {
            source,
            target,
            temp,
            state: State::Original,
        });
    }
    let result = (|| -> Result<()> {
        for entry in &mut entries {
            entry.stage()?;
        }
        // Publish photo last, after all independent records are available.
        for entry in entries.iter_mut().rev() {
            entry.publish()?;
        }
        Ok(())
    })();
    if let Err(error) = result {
        let mut issues = Vec::new();
        for mut entry in entries.into_iter().rev() {
            if let Err(e) = entry.rollback() {
                let recovery = match entry.state {
                    State::Temporary => entry.intermediate(),
                    State::Final => entry.target.to_owned(),
                    State::Original => entry.source.to_owned(),
                };
                issues.push(format!("{}; recovery: {}", e, recovery.display()));
            }
        }
        return Err(format!("rename incomplete: {error}; {}", issues.join("; ")).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn case_only_rename_preserves_photo_recipe_metadata_and_versions() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let src = dir.path().join("Photo.NEF");
        let dst = dir.path().join("photo.nef");
        fs::write(&src, b"camera raw")?;
        recipe::save(
            &src,
            &Default::default(),
            crate::catalog::Edits {
                rating: 4,
                ..Default::default()
            },
        )?;
        recipe::save_version(&src, "version", Default::default())?;
        let xmp = metadata(&src)?;
        fs::create_dir_all(xmp.parent().unwrap())?;
        fs::write(xmp, b"metadata")?;
        assert_eq!(rename_photo(&src, "photo.nef")?, dst);
        assert!(
            fs::read_dir(dir.path())?
                .filter_map(|e| e.ok())
                .any(|e| e.file_name() == "photo.nef")
        );
        assert_eq!(fs::read(&dst)?, b"camera raw");
        assert_eq!(recipe::load(&dst)?.1.unwrap().rating, 4);
        assert_eq!(recipe::versions(&dst)?, ["version"]);
        assert_eq!(fs::read(metadata(&dst)?)?, b"metadata");
        Ok(())
    }

    #[test]
    fn native_same_volume_move_supports_no_hardlink_fallback() -> Result<()> {
        let d = tempfile::tempdir()?;
        let from = d.path().join("from");
        let to = d.path().join("to");
        fs::create_dir(&from)?;
        fs::create_dir(&to)?;
        assert!(nefkon_windows_file_ops::same_volume(&from, &to)?);
        let a = from.join("photo.NEF");
        let b = to.join("photo.NEF");
        let record = from.join("record.toml");
        let target = to.join("record.toml");
        fs::write(&a, b"raw")?;
        fs::write(&record, b"edit")?;
        transfer(&[(a.clone(), b.clone()), (record.clone(), target.clone())])?;
        assert!(!a.exists() && !record.exists());
        assert_eq!(fs::read(b)?, b"raw");
        assert_eq!(fs::read(target)?, b"edit");
        Ok(())
    }

    #[test]
    fn no_clobber_native_rename_keeps_both_existing_files() -> Result<()> {
        let d = tempfile::tempdir()?;
        let a = d.path().join("a");
        let b = d.path().join("b");
        fs::write(&a, b"source")?;
        fs::write(&b, b"foreign")?;
        assert!(native_no_clobber(&a, &b).is_err());
        assert_eq!(fs::read(a)?, b"source");
        assert_eq!(fs::read(b)?, b"foreign");
        Ok(())
    }
}
