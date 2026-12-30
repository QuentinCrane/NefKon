//! Revalidate an enrolled provider if any exact runtime file identity changes.
//! No directory discovery: only explicitly registered manifest entries are read.
use crate::{
    Result, decode,
    local_provider::{self, LocalProvider},
};
use nefkon_windows_file_ops::{FileStamp, file_stamp};
use std::{path::PathBuf, sync::Mutex};

#[derive(PartialEq, Eq)]
pub(super) struct Identity {
    pub fingerprint: String,
    stamps: Option<Vec<FileStamp>>,
}
pub(super) struct Guard {
    executable: PathBuf,
    registered: Option<LocalProvider>,
    verified: Mutex<Option<Vec<FileStamp>>>,
}
impl Guard {
    pub(super) fn new(executable: PathBuf, registered: Option<LocalProvider>) -> Self {
        Self {
            executable,
            registered,
            verified: Mutex::new(None),
        }
    }
    fn stamps(&self, provider: &LocalProvider) -> Option<Vec<FileStamp>> {
        let root = self.executable.parent()?;
        let mut files = vec![file_stamp(&self.executable).ok()?];
        for dep in &provider.dependencies {
            // The manifest is cryptographically verified before this result is trusted.
            let path = root.join(&dep.name);
            if path.parent() != Some(root) {
                return None;
            }
            let actual = path.canonicalize().ok()?;
            if actual.parent() != Some(root) {
                return None;
            }
            files.push(file_stamp(&actual).ok()?);
        }
        Some(files)
    }
    pub(super) fn identity(&self) -> Result<Identity> {
        let Some(provider) = self.registered.as_ref() else {
            // Legacy explicit process override has no enumerated runtime manifest.
            let stamp = file_stamp(&self.executable).ok();
            let fingerprint = decode::file_digest(&self.executable)?;
            if stamp.is_some() && stamp != file_stamp(&self.executable).ok() {
                return Err("external worker changed during verification".into());
            }
            return Ok(Identity {
                fingerprint,
                stamps: stamp.map(|s| vec![s]),
            });
        };
        let mut verified = self.verified.lock().map_err(|_| "provider stamp lock")?;
        let before = self.stamps(provider);
        // An unavailable ChangeTime never authorizes reuse of an old verification.
        if before.is_none() || *verified != before {
            local_provider::verify(provider)?;
            let after = self.stamps(provider);
            if before.is_some() && before != after {
                return Err("registered runtime changed during verification".into());
            }
            *verified = if before.is_some() { after } else { None };
        }
        let mut fingerprint = provider.adapter_sha256.clone();
        for d in &provider.dependencies {
            fingerprint.push_str(&d.sha256);
        }
        Ok(Identity {
            fingerprint,
            stamps: verified.clone(),
        })
    }
}
