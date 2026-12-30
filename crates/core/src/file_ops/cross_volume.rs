//! Stage every copy before publishing, keep recovery copies/links until all sources retire.
use super::*;
use crate::decode::file_digest;
use std::os::windows::fs::OpenOptionsExt;
use tempfile::{NamedTempFile, TempDir};

struct Entry<'a> {
    source: &'a Path,
    target: &'a Path,
    digest: String,
    backup: TempDir,
    stage: Option<NamedTempFile>,
    source_guard: Option<File>,
    target_guard: Option<File>,
    published: Option<File>,
}

impl<'a> Entry<'a> {
    fn prepare(source: &'a Path, target: &'a Path, force_copy_backup: bool) -> Result<Self> {
        let guard = OpenOptions::new()
            .read(true)
            .share_mode(1 | 4)
            .open(source)?;
        let backup = tempfile::Builder::new()
            .prefix(".nefkon-move-")
            .tempdir_in(source.parent().ok_or("missing source directory")?)?;
        let original = backup.path().join("original");
        if force_copy_backup {
            copy_backup(source, &original)?;
        } else if let Err(error) = fs::hard_link(source, &original) {
            if !super::link_unavailable(&error) {
                return Err(error.into());
            }
            copy_backup(source, &original)?;
        }
        let stage = tempfile::NamedTempFile::new_in(target.parent().ok_or("missing destination")?)?
            .into_temp_path();
        fs::copy(&original, &stage)?;
        OpenOptions::new().write(true).open(&stage)?.sync_all()?;
        // Preserve native fs::copy metadata behavior, then bind the verified
        // stage to a handle which denies writes but permits its publication.
        let staged_handle = OpenOptions::new()
            .read(true)
            .share_mode(1 | 4)
            .open(&stage)?;
        let original_handle = File::open(&original)?;
        if !nefkon_windows_file_ops::same_open_file(&guard, &File::open(source)?)? {
            return Err("source object changed during staging".into());
        }
        let digest = handle_digest(&guard)?;
        if handle_digest(&original_handle)? != digest || handle_digest(&staged_handle)? != digest {
            return Err(format!("跨分区复制校验失败 {}", source.display()).into());
        }
        Ok(Self {
            source,
            target,
            digest,
            backup,
            stage: Some(NamedTempFile::from_parts(staged_handle, stage)),
            source_guard: Some(guard),
            target_guard: None,
            published: None,
        })
    }

    fn publish(&mut self) -> Result<()> {
        let published = self
            .stage
            .take()
            .ok_or("missing staged file")?
            .persist_noclobber(self.target)?;
        self.published = Some(published);
        let guard = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(self.target)?;
        let original = self.published.as_ref().ok_or("missing published handle")?;
        // Lock the real published name against writes/deletion until every
        // source is retired. If replacement preceded lock acquisition, abort.
        if !nefkon_windows_file_ops::same_open_file(original, &guard)?
            || handle_digest(&guard)? != self.digest
        {
            return Err(format!("目标文件校验失败 {}", self.target.display()).into());
        }
        self.target_guard = Some(guard);
        Ok(())
    }

    fn unpublish(&mut self) -> Result<()> {
        if let Some(handle) = self.published.take() {
            // Release deletion-deny guard, but retire ONLY our retained
            // published object, never a concurrent replacement at target.
            self.target_guard = None;
            nefkon_windows_file_ops::retire_opened_file(&handle)?;
        }
        Ok(())
    }
}

fn handle_digest(file: &File) -> Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::{Read, Seek};
    let mut file = file.try_clone()?;
    file.rewind()?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 128 * 1024];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        digest.update(&buffer[..n]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

fn copy_backup(source: &Path, target: &Path) -> Result<()> {
    use std::os::windows::fs::FileTimesExt;
    let mut input = File::open(source)?;
    let metadata = input.metadata()?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)?;
    std::io::copy(&mut input, &mut file)?;
    // A FAT/exFAT recovery copy must preserve the camera file's reported
    // dates, otherwise subsequent native copy/sort sees the import time.
    let mut times = fs::FileTimes::new();
    if let Ok(value) = metadata.accessed() {
        times = times.set_accessed(value);
    }
    if let Ok(value) = metadata.modified() {
        times = times.set_modified(value);
    }
    if let Ok(value) = metadata.created() {
        times = times.set_created(value);
    }
    file.set_times(times)?;
    file.sync_all()?;
    if file_digest(source)? != file_digest(target)? {
        return Err("recovery copy verification failed".into());
    }
    Ok(())
}

fn restore(entry: &Entry<'_>, force_copy_backup: bool) -> Result<()> {
    let backup = entry.backup.path().join("original");
    if !force_copy_backup {
        match fs::hard_link(&backup, entry.source) {
            Ok(()) => return Ok(()),
            Err(error) if super::link_unavailable(&error) => {}
            Err(error) => return Err(error.into()),
        }
    }
    // Never overwrite a new occupant of the original path, even during rollback.
    let stage =
        tempfile::NamedTempFile::new_in(entry.source.parent().ok_or("missing source parent")?)?;
    fs::copy(&backup, stage.path())?;
    stage.as_file().sync_all()?;
    if file_digest(stage.path())? != entry.digest {
        return Err("recovery copy verification failed".into());
    }
    stage.persist_noclobber(entry.source)?;
    Ok(())
}

pub(super) fn transfer(pairs: &[(PathBuf, PathBuf)]) -> Result<()> {
    execute_guarded(
        pairs,
        |entry| {
            nefkon_windows_file_ops::retire_opened_file(
                entry.source_guard.as_ref().ok_or("missing source handle")?,
            )?;
            Ok(())
        },
        false,
    )
}

#[cfg(test)]
fn execute(
    pairs: &[(PathBuf, PathBuf)],
    retire: impl FnMut(&Path) -> std::io::Result<()>,
) -> Result<()> {
    execute_with_backup(pairs, retire, false)
}

#[cfg(test)]
fn execute_with_backup(
    pairs: &[(PathBuf, PathBuf)],
    mut retire: impl FnMut(&Path) -> std::io::Result<()>,
    force_copy_backup: bool,
) -> Result<()> {
    execute_guarded(pairs, |entry| Ok(retire(entry.source)?), force_copy_backup)
}

fn execute_guarded(
    pairs: &[(PathBuf, PathBuf)],
    mut retire: impl FnMut(&Entry<'_>) -> Result<()>,
    force_copy_backup: bool,
) -> Result<()> {
    let mut entries = pairs
        .iter()
        .map(|(s, t)| Entry::prepare(s, t, force_copy_backup))
        .collect::<Result<Vec<_>>>()?;
    let mut removed = 0;
    let attempt = (|| -> Result<()> {
        for entry in entries.iter_mut().rev() {
            entry.publish()?;
        }
        for entry in &mut entries {
            let guard = entry.source_guard.as_ref().ok_or("missing source handle")?;
            if !fs::symlink_metadata(entry.source)?.is_file()
                || !nefkon_windows_file_ops::same_open_file(guard, &File::open(entry.source)?)?
                || handle_digest(guard)? != entry.digest
            {
                return Err(format!("原文件已变化 {}", entry.source.display()).into());
            }
            retire(entry)?;
            entry.source_guard = None;
            removed += 1;
        }
        Ok(())
    })();
    if let Err(error) = attempt {
        let mut issues = Vec::new();
        for entry in entries[..removed].iter().rev() {
            if let Err(e) = restore(entry, force_copy_backup) {
                issues.push(format!("无法恢复 {}，{e}", entry.source.display()));
            }
        }
        if issues.is_empty() {
            for entry in &mut entries {
                if let Err(e) = entry.unpublish() {
                    issues.push(format!("请检查 {}，{e}", entry.target.display()));
                }
            }
        } else {
            for entry in entries.into_iter().take(removed) {
                issues.push(format!(
                    "{} 的原件保留在 {}",
                    entry.source.display(),
                    entry.backup.keep().join("original").display()
                ));
            }
        }
        return Err(format!("跨分区移动失败，{error} {}", issues.join("\n")).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(root: &Path) -> Vec<(PathBuf, PathBuf)> {
        ["photo.NEF", "recipe.toml", "photo.NEF.nksc"]
            .into_iter()
            .map(|name| {
                let src = root.join(name);
                fs::write(&src, name).unwrap();
                (src, root.join(format!("new-{name}")))
            })
            .collect()
    }
    #[test]
    fn exact_handle_transfer_retires_original_and_preserves_destination() -> Result<()> {
        let d = tempfile::tempdir()?;
        let pairs = sample(d.path());
        transfer(&pairs)?;
        for (source, target) in pairs {
            assert!(!source.exists());
            assert_eq!(
                fs::read_to_string(&target)?,
                source.file_name().unwrap().to_str().unwrap()
            );
        }
        Ok(())
    }

    #[test]
    fn copy_backup_preserves_source_modification_date() -> Result<()> {
        use std::time::{Duration, UNIX_EPOCH};
        let d = tempfile::tempdir()?;
        let source = d.path().join("source.NEF");
        let target = d.path().join("target.NEF");
        fs::write(&source, b"raw")?;
        let when = UNIX_EPOCH + Duration::from_secs(1_650_000_000);
        OpenOptions::new()
            .write(true)
            .open(&source)?
            .set_times(fs::FileTimes::new().set_modified(when))?;
        let mut entry = Entry::prepare(&source, &target, true)?;
        assert_eq!(
            fs::metadata(entry.backup.path().join("original"))?.modified()?,
            when
        );
        entry.publish()?;
        assert_eq!(fs::metadata(&target)?.modified()?, when);
        entry.unpublish()?;
        assert_eq!(fs::metadata(&source)?.modified()?, when);
        Ok(())
    }

    #[test]
    fn target_rollback_never_re_resolves_concurrent_replacement() -> Result<()> {
        let d = tempfile::tempdir()?;
        let source = d.path().join("source.NEF");
        let target = d.path().join("target.NEF");
        let displaced = d.path().join("displaced.NEF");
        fs::write(&source, b"original")?;
        let mut entry = Entry::prepare(&source, &target, false)?;
        entry.publish()?;
        entry.target_guard = None; // Inject race exactly at release before rollback.
        nefkon_windows_file_ops::move_path_no_replace(&target, &displaced)?;
        fs::write(&target, b"foreign")?;
        entry.unpublish()?;
        assert_eq!(fs::read(&target)?, b"foreign");
        assert_eq!(fs::read(&source)?, b"original");
        assert!(!displaced.exists());
        Ok(())
    }

    #[test]
    fn retirement_guard_rejects_equal_byte_replacement_and_preserves_both() -> Result<()> {
        let d = tempfile::tempdir()?;
        let source = d.path().join("source.NEF");
        let target = d.path().join("target.NEF");
        let displaced = d.path().join("displaced-original.NEF");
        fs::write(&source, b"same bytes")?;
        let mut entry = Entry::prepare(&source, &target, false)?;
        entry.publish()?;
        nefkon_windows_file_ops::move_path_no_replace(&source, &displaced)?;
        fs::write(&source, b"same bytes")?;
        assert!(!nefkon_windows_file_ops::same_open_file(
            entry.source_guard.as_ref().unwrap(),
            &File::open(&source)?
        )?);
        entry.unpublish()?;
        assert_eq!(fs::read(&source)?, b"same bytes");
        assert_eq!(fs::read(&displaced)?, b"same bytes");
        assert!(!target.exists());
        Ok(())
    }

    #[test]
    fn failure_retiring_any_member_restores_the_entire_original_set() {
        for failed in 0..3 {
            let d = tempfile::tempdir().unwrap();
            let pairs = sample(d.path());
            let mut calls = 0;
            let result = execute(&pairs, |p| {
                calls += 1;
                if p == pairs[failed].0 {
                    Err(std::io::ErrorKind::PermissionDenied.into())
                } else {
                    fs::remove_file(p)
                }
            });
            assert!(result.is_err());
            assert_eq!(calls, failed + 1, "{result:?}");
            for (src, dst) in pairs {
                assert_eq!(
                    fs::read_to_string(&src).unwrap(),
                    src.file_name().unwrap().to_str().unwrap()
                );
                assert!(!dst.exists());
            }
            assert_eq!(fs::read_dir(d.path()).unwrap().count(), 3);
        }
    }
    #[test]
    fn no_hardlink_filesystem_uses_verified_copies_and_restores_on_retire_failure() {
        let d = tempfile::tempdir().unwrap();
        let pairs = sample(d.path());
        let result = execute_with_backup(
            &pairs,
            |path| {
                if path == pairs[1].0 {
                    Err(std::io::ErrorKind::PermissionDenied.into())
                } else {
                    fs::remove_file(path)
                }
            },
            true,
        );
        assert!(result.is_err());
        for (src, dst) in &pairs {
            assert_eq!(
                fs::read_to_string(src).unwrap(),
                src.file_name().unwrap().to_str().unwrap()
            );
            assert!(!dst.exists());
        }
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 3);
        execute_with_backup(&pairs, |p| fs::remove_file(p), true).unwrap();
        for (src, dst) in pairs {
            assert!(!src.exists());
            assert_eq!(
                fs::read_to_string(dst).unwrap(),
                src.file_name().unwrap().to_str().unwrap()
            );
        }
    }

    #[test]
    fn rollback_does_not_replace_a_new_occupant_of_the_source_name() {
        let d = tempfile::tempdir().unwrap();
        let pairs = sample(d.path());
        let result = execute(&pairs, |p| {
            if p == pairs[1].0 {
                fs::write(&pairs[0].0, b"new occupant")?;
                return Err(std::io::ErrorKind::PermissionDenied.into());
            }
            fs::remove_file(p)
        });
        let message = result.unwrap_err().to_string();
        assert_eq!(fs::read(&pairs[0].0).unwrap(), b"new occupant");
        for (src, dst) in &pairs {
            assert_eq!(
                fs::read_to_string(dst).unwrap(),
                src.file_name().unwrap().to_str().unwrap()
            );
        }
        let backup = fs::read_dir(d.path())
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path().join("original")))
            .find(|p| p.is_file())
            .unwrap();
        assert!(message.contains(backup.to_str().unwrap()));
        assert_eq!(fs::read(backup).unwrap(), b"photo.NEF");
    }

    #[test]
    fn interrupted_staging_leaves_all_existing_files_untouched() {
        let d = tempfile::tempdir().unwrap();
        let mut pairs = sample(d.path());
        pairs[2].1 = d.path().join("missing/record");
        assert!(transfer(&pairs).is_err());
        for (src, dst) in pairs {
            assert_eq!(
                fs::read_to_string(&src).unwrap(),
                src.file_name().unwrap().to_str().unwrap()
            );
            assert!(!dst.exists());
        }
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 3);
    }

    #[test]
    fn late_target_collision_preserves_foreign_bytes_and_rolls_back_new_records() {
        let d = tempfile::tempdir().unwrap();
        let pairs = sample(d.path());
        fs::write(&pairs[0].1, b"foreign").unwrap();
        assert!(transfer(&pairs).is_err());
        assert_eq!(fs::read(&pairs[0].1).unwrap(), b"foreign");
        assert!(pairs.iter().all(|(s, _)| s.exists()));
        assert!(pairs[1..].iter().all(|(_, t)| !t.exists()));
    }
}
