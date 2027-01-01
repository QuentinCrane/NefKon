//! Verified local preview process. One isolated RAW copy, bounded
//! lifetime, one request in flight. Results never publish after cancellation.
use super::{Edits, Result, Rgb16, Snapshot, decode, read_frame};
#[cfg(target_os = "macos")]
use crate::local_provider::macos::{FileStamp, file_stamp as copy_stamp};
#[cfg(windows)]
use nefkon_windows_file_ops::{FileStamp, local_preview_stamp as copy_stamp};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

pub(super) struct Session {
    child: Child,
    #[cfg(windows)]
    job: Option<nefkon_windows_worker_job::Job>,
    input: ChildStdin,
    replies: Receiver<String>,
    scratch: tempfile::TempDir,
    source: PathBuf,
    source_hash: String,
    fingerprint: String,
    profile: Vec<u8>,
    edge: u32,
    next: u64,
    pending: Option<(u64, Instant)>,
    copied_stamp: FileStamp,
}
impl Drop for Session {
    fn drop(&mut self) {
        #[cfg(windows)]
        drop(self.job.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Session {
    pub(super) fn new(
        executable: &Path,
        source: &Path,
        before: &Snapshot,
        fingerprint: String,
        profile: &[u8],
        edge: u32,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self> {
        let scratch = tempfile::Builder::new()
            .prefix("nefkon-native-preview-")
            .tempdir()?;
        let isolated = scratch
            .path()
            .join(source.file_name().ok_or("missing RAW name")?);
        before.verify(source, cancelled)?;
        fs::copy(source, &isolated)?;
        if decode::file_digest_controlled(&isolated, cancelled)? != before.hash {
            return Err("RAW changed while copying preview source".into());
        }
        let copied_stamp = copy_stamp(&isolated)?;
        before.verify(source, cancelled)?;
        let icc = scratch.path().join("working.icc");
        fs::write(&icc, profile)?;
        let mut command = Command::new(executable);
        command
            .arg("--nefkon-preview-v3")
            .arg(&isolated)
            .arg(edge.to_string())
            .arg(icc)
            .arg(scratch.path())
            .current_dir(scratch.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(target_os = "macos")]
        let mut child = command.spawn()?;
        #[cfg(windows)]
        let (job, mut child) = nefkon_windows_worker_job::Job::spawn(&mut command)?;
        let (Some(input), Some(out)) = (child.stdin.take(), child.stdout.take()) else {
            #[cfg(windows)]
            drop(job);
            let _ = child.kill();
            let _ = child.wait();
            return Err("preview pipe unavailable".into());
        };
        let (tx, replies) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = BufReader::new(out);
            loop {
                let mut line = String::new();
                match (&mut reader).take(257).read_line(&mut line) {
                    Ok(n) if n > 0 && n <= 256 => {
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                    _ => break,
                }
            }
        });
        Ok(Self {
            child,
            #[cfg(windows)]
            job: Some(job),
            input,
            replies,
            scratch,
            source: isolated,
            source_hash: before.hash.clone(),
            fingerprint,
            profile: profile.to_vec(),
            edge,
            next: 0,
            pending: None,
            copied_stamp,
        })
    }
    pub(super) fn matches(
        &mut self,
        before: &Snapshot,
        fingerprint: &str,
        profile: &[u8],
        edge: u32,
    ) -> bool {
        self.source_hash == before.hash
            && self.fingerprint == fingerprint
            && self.profile == profile
            && self.edge == edge
            && self.child.try_wait().is_ok_and(|s| s.is_none())
            && copy_stamp(&self.source).is_ok_and(|s| s == self.copied_stamp)
    }
    pub(super) fn cancelled_pending(&self) -> bool {
        self.pending.is_some()
    }
    fn paths(&self, id: u64) -> (PathBuf, PathBuf) {
        (
            self.scratch.path().join(format!("request-{id}.txt")),
            self.scratch.path().join(format!("request-{id}.rgb16")),
        )
    }
    fn completed(&mut self, cancelled: &dyn Fn() -> bool) -> Result<u64> {
        let (id, start) = self.pending.ok_or("missing pending preview request")?;
        loop {
            if cancelled() {
                return Err("render cancelled".into());
            }
            if start.elapsed() > Duration::from_secs(120) {
                return Err("preview worker timed out".into());
            }
            match self.replies.recv_timeout(Duration::from_millis(10)) {
                Ok(line) => {
                    if line.trim() != format!("OK {id}") {
                        return Err("preview worker protocol error".into());
                    }
                    self.pending = None;
                    return Ok(id);
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("preview worker exited".into());
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }
    fn discard(&self, id: u64) {
        let (request, output) = self.paths(id);
        let _ = fs::remove_file(request);
        let _ = fs::remove_file(output);
    }
    pub(super) fn render(&mut self, edit: &Edits, cancelled: &dyn Fn() -> bool) -> Result<Rgb16> {
        // A superseded render may still be inside the SDK. It has no access
        // to the original, cannot publish, and is drained before latest work.
        if self.pending.is_some() {
            let id = self.completed(cancelled)?;
            self.discard(id);
        }
        if cancelled() {
            return Err("render cancelled".into());
        }
        let id = self
            .next
            .checked_add(1)
            .ok_or("preview sequence overflow")?;
        self.next = id;
        let (request, output) = self.paths(id);
        let options = crate::native_raw::request(&edit.effective())?;
        fs::write(&request, format!("{}\n{}", edit.effective().ev, options))?;
        writeln!(self.input, "{id}")?;
        self.input.flush()?;
        self.pending = Some((id, Instant::now()));
        let finished = self.completed(cancelled)?;
        debug_assert_eq!(finished, id);
        if cancelled() {
            self.discard(id);
            return Err("render cancelled".into());
        }
        if copy_stamp(&self.source)? != self.copied_stamp {
            return Err("preview source copy changed".into());
        }
        let result = read_frame(&output, &self.profile, self.edge);
        self.discard(id);
        result
    }
}
