//! Stage every copy before publishing, keep recovery links until all sources retire.
use super::*;
use crate::decode::file_digest;
use std::os::windows::fs::OpenOptionsExt;
use tempfile::{TempDir, TempPath};

struct Entry<'a> {
    source: &'a Path,
    target: &'a Path,
    digest: String,
    backup: TempDir,
    stage: Option<TempPath>,
    source_guard: Option<File>,
    target_guard: Option<File>,
    published: bool,
}

impl<'a> Entry<'a> {
    fn prepare(source: &'a Path, target: &'a Path) -> Result<Self> {
        let guard = OpenOptions::new()
            .read(true)
            .share_mode(1 | 4)
            .open(source)?;
        let backup = tempfile::Builder::new()
            .prefix(".nefkon-move-")
            .tempdir_in(source.parent().ok_or("missing source directory")?)?;
        let original = backup.path().join("original");
        fs::hard_link(source, &original)?;
        let stage = tempfile::NamedTempFile::new_in(target.parent().ok_or("missing destination")?)?
            .into_temp_path();
        fs::copy(&original, &stage)?;
        OpenOptions::new().write(true).open(&stage)?.sync_all()?;
        let digest = file_digest(&original)?;
        if file_digest(&stage)? != digest {
            return Err(format!("跨分区复制校验失败 {}", source.display()).into());
        }
        Ok(Self {
            source,
            target,
            digest,
            backup,
            stage: Some(stage),
            source_guard: Some(guard),
            target_guard: None,
            published: false,
        })
    }

    fn publish(&mut self) -> Result<()> {
        self.stage
            .take()
            .ok_or("missing staged file")?
            .persist_noclobber(self.target)?;
        self.published = true;
        self.target_guard = Some(
            OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(self.target)?,
        );
        if file_digest(self.target)? != self.digest {
            return Err(format!("目标文件校验失败 {}", self.target.display()).into());
        }
        Ok(())
    }

    fn unpublish(&mut self) -> Result<()> {
        if self.published {
            if !fs::symlink_metadata(self.target)?.is_file()
                || file_digest(self.target)? != self.digest
            {
                return Err("目标内容已变化，保留文件".into());
            }
            self.target_guard = None;
            fs::remove_file(self.target)?;
        }
        Ok(())
    }
}

pub(super) fn transfer(pairs: &[(PathBuf, PathBuf)]) -> Result<()> {
    execute(pairs, |path| fs::remove_file(path))
}

fn execute(
    pairs: &[(PathBuf, PathBuf)],
    mut retire: impl FnMut(&Path) -> std::io::Result<()>,
) -> Result<()> {
    let mut entries = pairs
        .iter()
        .map(|(s, t)| Entry::prepare(s, t))
        .collect::<Result<Vec<_>>>()?;
    let mut removed = 0;
    let attempt = (|| -> Result<()> {
        for entry in entries.iter_mut().rev() {
            entry.publish()?;
        }
        for entry in &mut entries {
            if !fs::symlink_metadata(entry.source)?.is_file()
                || file_digest(entry.source)? != entry.digest
            {
                return Err(format!("原文件已变化 {}", entry.source.display()).into());
            }
            retire(entry.source)?;
            entry.source_guard = None;
            removed += 1;
        }
        Ok(())
    })();
    if let Err(error) = attempt {
        let mut issues = Vec::new();
        for entry in entries[..removed].iter().rev() {
            if let Err(e) = fs::hard_link(entry.backup.path().join("original"), entry.source) {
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
