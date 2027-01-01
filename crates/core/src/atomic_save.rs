//! Bounded retry of an already-synced temporary file under the caller's lock.
//! Windows readers which omit FILE_SHARE_DELETE can briefly block replacement.
use crate::Result;
use std::{path::Path, time::Duration};
use tempfile::NamedTempFile;

pub(crate) fn publish(
    tmp: NamedTempFile,
    target: &Path,
    overwrite: bool,
    revalidate: impl FnMut() -> Result<()>,
) -> Result<()> {
    publish_with_wait(tmp, target, overwrite, revalidate, std::thread::sleep)
}

fn publish_with_wait(
    mut tmp: NamedTempFile,
    target: &Path,
    overwrite: bool,
    mut revalidate: impl FnMut() -> Result<()>,
    mut wait: impl FnMut(Duration),
) -> Result<()> {
    let mut delays = [4, 8, 16, 32].into_iter();
    loop {
        let publication = if overwrite {
            tmp.persist(target)
        } else {
            tmp.persist_noclobber(target)
        };
        match publication {
            Ok(_) => return Ok(()),
            Err(failed) => {
                // Access denied, sharing violation, or lock violation. Do not
                // change permissions, overwrite a collision, or retry on Unix.
                if !cfg!(windows)
                    || !matches!(failed.error.raw_os_error(), Some(5 | 32 | 33))
                    || (!overwrite && target.symlink_metadata().is_ok())
                {
                    return Err(failed.error.into());
                }
                let Some(delay) = delays.next() else {
                    return Err(failed.error.into());
                };
                tmp = failed.file;
                wait(Duration::from_millis(delay));
                // Never publish after a competing change or invalidated asset.
                revalidate()?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Write};

    fn staged(dir: &Path) -> NamedTempFile {
        let mut tmp = NamedTempFile::new_in(dir).unwrap();
        tmp.write_all(b"new").unwrap();
        tmp.as_file().sync_all().unwrap();
        tmp
    }

    #[test]
    fn creation_collision_never_replaces_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("existing");
        fs::write(&target, b"old").unwrap();
        assert!(
            publish_with_wait(
                staged(dir.path()),
                &target,
                false,
                || panic!("no retry"),
                |_| panic!("no wait")
            )
            .is_err()
        );
        assert_eq!(fs::read(&target).unwrap(), b"old");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(windows)]
    fn block_delete(path: &Path) -> fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(path)
            .unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn released_windows_reader_retries_synced_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("existing");
        fs::write(&target, b"old").unwrap();
        let mut held = Some(block_delete(&target));
        let mut checks = 0;
        let mut delays = Vec::new();
        publish_with_wait(
            staged(dir.path()),
            &target,
            true,
            || {
                checks += 1;
                assert_eq!(fs::read(&target).unwrap(), b"old");
                Ok(())
            },
            |delay| {
                delays.push(delay.as_millis());
                drop(held.take());
            },
        )
        .unwrap();
        assert_eq!(delays, [4]);
        assert_eq!(checks, 1);
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn changed_snapshot_during_wait_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("existing");
        fs::write(&target, b"old").unwrap();
        let mut held = Some(block_delete(&target));
        let result = publish_with_wait(
            staged(dir.path()),
            &target,
            true,
            || {
                if fs::read(&target)? != b"old" {
                    return Err("external change".into());
                }
                Ok(())
            },
            |_| {
                drop(held.take());
                fs::write(&target, b"external").unwrap();
            },
        );
        assert_eq!(result.unwrap_err().to_string(), "external change");
        assert_eq!(fs::read(&target).unwrap(), b"external");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn persistent_windows_denial_is_bounded_and_preserves_previous_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("existing");
        fs::write(&target, b"old").unwrap();
        let _held = block_delete(&target);
        let mut delays = Vec::new();
        let result = publish_with_wait(
            staged(dir.path()),
            &target,
            true,
            || {
                assert_eq!(fs::read(&target).unwrap(), b"old");
                Ok(())
            },
            |delay| delays.push(delay.as_millis()),
        );
        let error = result.unwrap_err();
        assert!(matches!(
            error
                .downcast_ref::<std::io::Error>()
                .and_then(std::io::Error::raw_os_error),
            Some(5 | 32 | 33)
        ));
        assert_eq!(delays, [4, 8, 16, 32]);
        assert_eq!(fs::read(&target).unwrap(), b"old");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
