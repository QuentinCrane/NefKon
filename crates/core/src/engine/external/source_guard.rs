//! Memory-only SHA cache for exact, verified local NTFS source identity.
//! Full-size delivery and unsupported files still hash the actual bytes.
#[cfg(target_os = "macos")]
use crate::local_provider::macos::{FileStamp, file_stamp as local_preview_stamp};
use crate::{Result, decode};
#[cfg(windows)]
use nefkon_windows_file_ops::{FileStamp, local_preview_stamp};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Mutex,
};

const MAX_IDENTITIES: usize = 16;
#[derive(Default)]
pub(super) struct Hashes(Mutex<VecDeque<(PathBuf, FileStamp, String)>>);
pub(super) struct Snapshot {
    pub hash: String,
    stamp: Option<FileStamp>,
}
impl Snapshot {
    pub(super) fn verify(&self, path: &Path, cancelled: &dyn Fn() -> bool) -> Result<()> {
        if cancelled() {
            return Err("source verification cancelled".into());
        }
        // If a file identity changes, full hashing is required even when size/mtime match.
        if self.stamp.is_some() && local_preview_stamp(path).ok() == self.stamp {
            return Ok(());
        }
        if decode::file_digest_controlled(path, cancelled)? != self.hash {
            return Err("RAW changed during external rendering".into());
        }
        Ok(())
    }
}
impl Hashes {
    pub(super) fn snapshot(
        &self,
        path: &Path,
        interactive: bool,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Snapshot> {
        if cancelled() {
            return Err("source verification cancelled".into());
        }
        let before = interactive
            .then(|| local_preview_stamp(path).ok())
            .flatten();
        if let Some(stamp) = before {
            let hit = {
                let mut entries = self.0.lock().map_err(|_| "source digest cache lock")?;
                entries
                    .iter()
                    .position(|(p, s, _)| p == path && *s == stamp)
                    .and_then(|i| {
                        let entry = entries.remove(i)?;
                        let hash = entry.2.clone();
                        entries.push_front(entry);
                        Some(hash)
                    })
            };
            if let Some(hash) = hit
                && local_preview_stamp(path).ok() == before
            {
                return Ok(Snapshot {
                    hash,
                    stamp: before,
                });
            }
        }
        let hash = decode::file_digest_controlled(path, cancelled)?;
        if before.is_some() && local_preview_stamp(path).ok() != before {
            return Err("RAW changed while verifying".into());
        }
        if let Some(stamp) = before {
            let mut entries = self.0.lock().map_err(|_| "source digest cache lock")?;
            entries.retain(|(p, _, _)| p != path);
            entries.push_front((path.to_owned(), stamp, hash.clone()));
            entries.truncate(MAX_IDENTITIES);
        }
        Ok(Snapshot {
            hash,
            stamp: before,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{File, FileTimes};
    #[test]
    fn same_size_mtime_restoration_and_replacement_cannot_authorize_old_digest() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("photo.NEF");
        std::fs::write(&photo, b"first").unwrap();
        let hashes = Hashes::default();
        let one = hashes.snapshot(&photo, true, &|| false).unwrap();
        assert_eq!(
            hashes.snapshot(&photo, true, &|| false).unwrap().hash,
            one.hash
        );
        let old_time = std::fs::metadata(&photo).unwrap().modified().unwrap();
        std::fs::write(&photo, b"other").unwrap();
        File::options()
            .write(true)
            .open(&photo)
            .unwrap()
            .set_times(FileTimes::new().set_modified(old_time))
            .unwrap();
        assert!(one.verify(&photo, &|| false).is_err());
        let two = hashes.snapshot(&photo, true, &|| false).unwrap();
        assert_ne!(two.hash, one.hash);
        let replacement = dir.path().join("new.NEF");
        std::fs::write(&replacement, b"third").unwrap();
        File::options()
            .write(true)
            .open(&replacement)
            .unwrap()
            .set_times(FileTimes::new().set_modified(old_time))
            .unwrap();
        std::fs::remove_file(&photo).unwrap();
        std::fs::rename(&replacement, &photo).unwrap();
        assert!(two.verify(&photo, &|| false).is_err());
        let three = hashes.snapshot(&photo, true, &|| false).unwrap();
        assert_ne!(three.hash, two.hash);
        assert_eq!(
            hashes.snapshot(&photo, false, &|| false).unwrap().hash,
            three.hash
        );
        assert!(hashes.snapshot(&photo, true, &|| true).is_err());
    }
}
