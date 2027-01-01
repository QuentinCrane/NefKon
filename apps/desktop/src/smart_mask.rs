use nefkon_core::{
    Result,
    catalog::Edits,
    decode,
    engine::{Mode, Quality, Registry},
    mask_assets::{self, MaskAssetId, MaskMetadata},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{BufRead, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

const MODEL_SHA: &str = "f41a80cd659d1ae2e4981f2423955d983d28657d747e965ddc980b7768042de1";
const MODEL_SIZE: u64 = 172_282_717;
const MODEL_ID: &str = "facebook/detr-resnet-50-panoptic";
const MODEL_VERSION: &str = "xenova-onnx-fp32-v1";
const PREPROCESS: &str = "whole-photo-srgb-exif-positive; detr-512x768; threshold-0.5; overlap-0.8";
const WORKER: &str = include_str!("smart_mask_worker.py");
const TOTAL_BYTES: usize = 32 * 1024 * 1024;
const MAX_MANIFEST: usize = 256 * 1024;
use crate::raster_reduce as source_raster;

const EDGE: u32 = 768;
static INFERENCE_SLOT: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Backend {
    #[default]
    Cpu,
    Cuda,
    CoreMl,
}
impl Backend {
    pub fn name(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Cuda => "cuda",
            Self::CoreMl => "coreml",
        }
    }
    fn provider(self) -> &'static str {
        match self {
            Self::Cpu => "CPUExecutionProvider",
            Self::Cuda => "CUDAExecutionProvider",
            Self::CoreMl => "CoreMLExecutionProvider",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub label: String,
    pub category_id: u32,
    pub isthing: bool,
    pub instance_index: Option<u32>,
    pub confidence: f64,
    pub coverage: f64,
    pub metadata: MaskMetadata,
    pub alpha: Vec<u8>,
}
#[derive(Debug)]
pub struct Inference {
    pub candidates: Vec<Candidate>,
    pub backend: Backend,
    pub provider_nodes: BTreeMap<String, u64>,
    pub load_ms: f64,
    pub inference_ms: f64,
    pub post_ms: f64,
    pub elapsed_ms: f64,
    pub cold_session: bool,
    pub selected_query_model: bool,
    pub host_elapsed_ms: f64,
    pub source_prepare_ms: f64,
    pub worker_start_ms: f64,
    pub compiled_cache: Option<String>,
    pub compiled_cache_ms: Option<f64>,
    pub peak_rss_bytes_observed: Option<u64>,
}

#[derive(Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
struct RuntimeConfig {
    python: Option<PathBuf>,
    dependencies: Option<PathBuf>,
    dll_paths: Vec<PathBuf>,
}
use nefkon_core::render::ai_runtime_config_path as runtime_config_path;
fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}
pub fn default_model_path() -> Option<PathBuf> {
    env_path("NEFKON_SMART_MASK_MODEL").or_else(|| {
        runtime_config_path()
            .and_then(|p| p.parent().map(Path::to_owned))
            .map(|p| p.join("smart-mask/detr-panoptic.onnx"))
    })
}
fn read_bounded(path: &Path, cap: usize) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > cap as u64 {
        return Err("invalid or oversized smart mask file".into());
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take((cap + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > cap || bytes.len() as u64 != meta.len() {
        return Err("smart mask file changed during read".into());
    }
    Ok(bytes)
}
fn parse_sha(value: &str) -> Result<MaskAssetId> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("invalid smart mask hash".into());
    }
    let mut id = [0; 32];
    for (i, out) in id.iter_mut().enumerate() {
        *out = u8::from_str_radix(&value[i * 2..i * 2 + 2], 16)?;
    }
    Ok(id)
}
fn digest(bytes: &[u8]) -> MaskAssetId {
    Sha256::digest(bytes).into()
}
fn check(cancelled: &dyn Fn() -> bool) -> Result<()> {
    if cancelled() {
        Err("smart mask cancelled".into())
    } else {
        Ok(())
    }
}
pub fn verify_model(path: &Path) -> Result<()> {
    if fs::symlink_metadata(path)?.len() != MODEL_SIZE
        || mask_assets::sha256_file(path)? != parse_sha(MODEL_SHA)?
    {
        return Err("smart mask model does not match the supported DETR ONNX version".into());
    }
    Ok(())
}
fn runtime() -> Result<(PathBuf, RuntimeConfig)> {
    let cfg = match runtime_config_path() {
        Some(p) if p.is_file() => {
            toml::from_str(std::str::from_utf8(&read_bounded(&p, 128 * 1024)?)?)?
        }
        _ => RuntimeConfig::default(),
    };
    let python = env_path("NEFKON_AI_PYTHON")
        .or_else(|| cfg.python.clone().filter(|p| !p.as_os_str().is_empty()))
        .ok_or("smart mask requires the configured local AI Python runtime")?;
    let python = if python.components().count() == 1 {
        python
    } else {
        std::path::absolute(python)?
    };
    Ok((python, cfg))
}

fn orient_dimensions([w, h]: [u32; 2], preview: [u32; 2]) -> Result<[u32; 2]> {
    if w == 0 || h == 0 || preview.contains(&0) {
        return Err("invalid smart mask original dimensions".into());
    }
    let error = |(x, y): (u32, u32)| {
        (i64::from(x) * i64::from(preview[1]) - i64::from(y) * i64::from(preview[0])).unsigned_abs()
    };
    let dims = if error((h, w)) < error((w, h)) {
        [h, w]
    } else {
        [w, h]
    };
    // Allow rounding by one preview pixel, but not a cropped or stretched image.
    if error((dims[0], dims[1])) > u64::from(dims[0].max(dims[1])) * 2 {
        return Err("smart mask source does not cover the full oriented image".into());
    }
    Ok(dims)
}

fn source_frame(
    photo: &Path,
    mode: Mode,
    registry: Option<&Registry>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<(image::RgbImage, [u32; 2])> {
    check(cancelled)?;
    if decode::is_raw(photo) {
        let fresh;
        let registry = match registry {
            Some(registry) => registry,
            None => {
                let independent = Registry::default();
                #[cfg(target_os = "macos")]
                let independent = crate::apple_raw::registry(independent);
                fresh = independent;
                &fresh
            }
        };
        let edits = Edits::default();
        let select = registry.select(mode, photo, &edits)?;
        let prepared = select.prepare(photo, Quality::Preview(EDGE))?;
        check(cancelled)?;
        let full = prepared
            .source_dimensions()
            .ok_or("smart mask source size is unavailable")?;
        let rgb = prepared.render_controlled(&edits, cancelled)?;
        let dims = orient_dimensions(full, [rgb.width(), rgb.height()])?;
        let rgb = image::DynamicImage::ImageRgb16(rgb).into_rgb8();
        if rgb.width().max(rgb.height()) > EDGE {
            return Err("smart mask RAW preview exceeds requested edge".into());
        }
        Ok((rgb, dims))
    } else {
        let (img, color) = decode::raster(photo, None)?;
        if color == decode::RasterColor::Unsupported {
            return Err("smart mask requires a usable RGB color profile".into());
        }
        let dims = [img.width(), img.height()];
        let rgb = match source_raster::downsample(&img, EDGE, cancelled) {
            Some(rgb) => rgb,
            None => {
                check(cancelled)?;
                img.thumbnail(EDGE, EDGE).into_rgb8()
            }
        };
        check(cancelled)?;
        Ok((rgb, dims))
    }
}
const PERSISTENT_WORKER: &str = include_str!("smart_mask_persistent.py");
const COREML_CACHE: &str = include_str!("smart_mask_coreml_cache.py");
const SESSION_IDLE: Duration = Duration::from_secs(15);
const IPC_LIMIT: usize = 65536;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(180);
static SESSIONS: Mutex<Option<PersistentChild>> = Mutex::new(None);
static REAPER: std::sync::OnceLock<()> = std::sync::OnceLock::new();
// The notification lock is deliberately separate from the session mutex.
// UI invalidation never waits for the inference or process cleanup lock.
static REAPER_WAKE: (Mutex<u64>, std::sync::Condvar) = (Mutex::new(0), std::sync::Condvar::new());
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[derive(Clone, PartialEq, Eq)]
struct SessionKey {
    model: PathBuf,
    size: u64,
    modified: std::time::SystemTime,
    file_identity: Option<(u64, u64)>,
    file_change: Option<(i64, i64)>,
    backend: Backend,
    python: PathBuf,
    config: RuntimeConfig,
    env_path: Option<std::ffi::OsString>,
}
impl SessionKey {
    fn new(
        model: PathBuf,
        backend: Backend,
        python: PathBuf,
        config: RuntimeConfig,
    ) -> Result<Self> {
        let meta = fs::symlink_metadata(&model)?;
        if !meta.is_file() || meta.len() != MODEL_SIZE {
            return Err("smart mask model is not the pinned supported file".into());
        }
        #[cfg(windows)]
        let (file_identity, file_change) = nefkon_desktop::file_snapshot_with_change(&model)
            .map(|(_, identity, change)| (identity, change.map(|v| (v, 0))))
            .unwrap_or((None, None));
        #[cfg(unix)]
        let (file_identity, file_change) = {
            use std::os::unix::fs::MetadataExt;
            (
                Some((meta.dev(), meta.ino())),
                Some((meta.ctime(), meta.ctime_nsec())),
            )
        };
        #[cfg(not(any(windows, unix)))]
        let (file_identity, file_change) = (None, None);
        Ok(Self {
            model,
            size: meta.len(),
            modified: meta.modified()?,
            file_identity,
            file_change,
            backend,
            python,
            config,
            env_path: std::env::var_os("PATH"),
        })
    }
}

struct PersistentChild {
    key: SessionKey,
    generation: u64,
    _root: tempfile::TempDir,
    root_path: PathBuf,
    provider_nodes: Option<BTreeMap<String, u64>>,
    selected_query_model: Option<bool>,
    child: std::process::Child,
    #[cfg(windows)]
    job: Option<nefkon_windows_worker_job::Job>,
    stdin: Option<std::process::ChildStdin>,
    replies: std::sync::mpsc::Receiver<std::result::Result<serde_json::Value, String>>,
    stderr: std::sync::Arc<Mutex<Vec<u8>>>,
    last_used: Instant,
}
fn bounded_line(reader: &mut impl std::io::BufRead) -> Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    let n = reader
        .take((IPC_LIMIT + 1) as u64)
        .read_until(b'\n', &mut bytes)?;
    if n == 0 {
        return Ok(None);
    }
    if bytes.len() > IPC_LIMIT || bytes.last() != Some(&b'\n') {
        return Err("smart mask protocol line oversized or truncated".into());
    }
    Ok(Some(bytes))
}
fn canonical_request_path(path: &Path) -> Result<PathBuf> {
    let path = path.canonicalize()?;
    #[cfg(windows)]
    {
        // Python pathlib resolves short TEMP aliases and normalizes ordinary
        // drive paths. Use the same filename spelling on both sides.
        let name = path.to_str().ok_or("smart mask temp path is not Unicode")?;
        if let Some(name) = name.strip_prefix(r"\\?\UNC\") {
            return Ok(PathBuf::from(format!(r"\\{name}")));
        }
        if let Some(name) = name.strip_prefix(r"\\?\") {
            return Ok(PathBuf::from(name));
        }
    }
    Ok(path)
}
fn verify_output_root(out: &Path, request: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(out)?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err("invalid smart mask output directory".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err("redirected smart mask output directory".into());
        }
    }
    if canonical_request_path(out)?.parent() != Some(canonical_request_path(request)?.as_path()) {
        return Err("smart mask output escaped request directory".into());
    }
    Ok(())
}
fn checked_cmd(key: &SessionKey, root: &Path, script: &Path) -> Result<Command> {
    let mut cmd = Command::new(&key.python);
    cmd.current_dir(root)
        .arg("-u")
        .arg(script)
        .arg("--model")
        .arg(&key.model)
        .arg("--backend")
        .arg(key.backend.name())
        .arg("--session-root")
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(test)]
    if let Some(path) = env_path("NEFKON_BENCH_CACHE_ROOT") {
        cmd.arg("--cache-root").arg(path);
    }
    cmd.env("PYTHONNOUSERSITE", "1")
        .env("PYTHONDONTWRITEBYTECODE", "1");
    if let Some(p) = key.config.dependencies.as_ref() {
        cmd.env("PYTHONPATH", std::path::absolute(p)?);
    }
    if !key.config.dll_paths.is_empty() {
        let mut paths = key
            .config
            .dll_paths
            .iter()
            .map(std::path::absolute)
            .collect::<std::io::Result<Vec<_>>>()?;
        if let Some(path) = key.env_path.as_ref() {
            paths.extend(std::env::split_paths(path));
        }
        cmd.env("PATH", std::env::join_paths(paths)?);
    }
    Ok(cmd)
}
impl PersistentChild {
    fn start(key: SessionKey, generation: u64, cancelled: &dyn Fn() -> bool) -> Result<Self> {
        check(cancelled)?;
        // A host-side hash is required when the session starts. The worker
        // independently reads immutable model bytes and verifies the same SHA.
        verify_model(&key.model)?;
        check(cancelled)?;
        let root = tempfile::tempdir()?;
        let root_path = canonical_request_path(root.path())?;
        let script = root_path.join("persistent.py");
        fs::write(&script, PERSISTENT_WORKER.as_bytes())?;
        fs::write(root_path.join("baseline.py"), WORKER.as_bytes())?;
        fs::write(
            root_path.join("smart_mask_coreml_cache.py"),
            COREML_CACHE.as_bytes(),
        )?;
        let mut cmd = checked_cmd(&key, &root_path, &script)?;
        #[cfg(windows)]
        let (job, mut child) = nefkon_windows_worker_job::Job::spawn(&mut cmd)?;
        #[cfg(not(windows))]
        let mut child = cmd.spawn()?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr_pipe = child.stderr.take();
        let (tx, replies) = std::sync::mpsc::sync_channel(2);
        let stderr = std::sync::Arc::new(Mutex::new(Vec::new()));
        let mut out = Self {
            key,
            generation,
            _root: root,
            root_path,
            provider_nodes: None,
            selected_query_model: None,
            child,
            #[cfg(windows)]
            job: Some(job),
            stdin,
            replies,
            stderr,
            last_used: Instant::now(),
        };
        let stdout = stdout.ok_or("smart mask worker missing stdout")?;
        let mut err_pipe = stderr_pipe.ok_or("smart mask worker missing stderr")?;
        if out.stdin.is_none() {
            return Err("smart mask worker missing stdin".into());
        }
        std::thread::spawn(move || {
            let mut reader = std::io::BufReader::new(stdout);
            loop {
                let value = match bounded_line(&mut reader) {
                    Ok(Some(bytes)) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
                    Ok(None) => break,
                    Err(e) => Err(e.to_string()),
                };
                let failed = value.is_err();
                if tx.send(value).is_err() || failed {
                    break;
                }
            }
        });
        let log = std::sync::Arc::clone(&out.stderr);
        std::thread::spawn(move || {
            let mut buffer = [0u8; 4096];
            while let Ok(n) = err_pipe.read(&mut buffer) {
                if n == 0 {
                    break;
                }
                if let Ok(mut bytes) = log.lock() {
                    bytes.extend_from_slice(&buffer[..n]);
                    if bytes.len() > 16384 {
                        let remove = bytes.len() - 16384;
                        bytes.drain(..remove);
                    }
                }
            }
        });
        let ready = out.wait_reply(None, cancelled)?;
        if ready.get("version").and_then(|v| v.as_u64()) != Some(1)
            || ready.get("ready").and_then(|v| v.as_bool()) != Some(true)
            || ready.get("backend").and_then(|v| v.as_str()) != Some(out.key.backend.name())
        {
            return Err("invalid smart mask session handshake".into());
        }
        Ok(out)
    }
    fn diagnostic(&self) -> String {
        self.stderr
            .lock()
            .ok()
            .map(|b| String::from_utf8_lossy(&b).trim().to_owned())
            .unwrap_or_default()
    }
    fn send(&mut self, request: &serde_json::Value) -> Result<()> {
        let mut bytes = serde_json::to_vec(request)?;
        bytes.push(b'\n');
        if bytes.len() > IPC_LIMIT {
            return Err("smart mask command exceeds IPC limit".into());
        }
        let stdin = self
            .stdin
            .as_mut()
            .ok_or("smart mask session stdin closed")?;
        stdin.write_all(&bytes)?;
        stdin.flush()?;
        Ok(())
    }
    fn wait_reply(
        &mut self,
        cancel_file: Option<&Path>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<serde_json::Value> {
        let start = Instant::now();
        loop {
            if cancelled() || start.elapsed() > REQUEST_TIMEOUT {
                if let Some(flag) = cancel_file {
                    let _ = File::create(flag);
                    // A session is always discarded after cancellation, even
                    // when ORT terminates cooperatively within the grace.
                    let _ = self.replies.recv_timeout(Duration::from_millis(250));
                }
                self.abort();
                return Err(if cancelled() {
                    "smart mask cancelled"
                } else {
                    "smart mask worker timed out"
                }
                .into());
            }
            match self.replies.recv_timeout(Duration::from_millis(20)) {
                Ok(Ok(value)) => return Ok(value),
                Ok(Err(e)) => return Err(format!("smart mask IPC: {e}").into()),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if self.child.try_wait()?.is_some() {
                        return Err(
                            format!("smart mask worker exited: {}", self.diagnostic()).into()
                        );
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(
                        format!("smart mask worker disconnected: {}", self.diagnostic()).into(),
                    );
                }
            }
        }
    }
    fn request(
        &mut self,
        dir: &tempfile::TempDir,
        id: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<serde_json::Value> {
        let source = dir.path().join("source.png");
        let output = dir.path().join("output");
        let cancel = dir.path().join("cancel");
        let value = serde_json::json!({
            "version":1,"request_id":id,
            "source_rgb":source.to_str().ok_or("non-Unicode smart mask temp source")?,
            "out_dir":output.to_str().ok_or("non-Unicode smart mask temp output")?,
            "cancel_file":cancel.to_str().ok_or("non-Unicode smart mask cancel file")?,
            "short_edge":512,"long_edge":768,"score_threshold":0.5
        });
        check(cancelled)?;
        self.send(&value)?;
        let reply = self.wait_reply(Some(&cancel), cancelled)?;
        if reply.get("request_id").and_then(|v| v.as_str()) != Some(id)
            || reply.get("ok").and_then(|v| v.as_bool()) != Some(true)
        {
            let message = reply
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("invalid or stale smart mask response");
            return Err(message.to_owned().into());
        }
        check(cancelled)?;
        self.last_used = Instant::now();
        Ok(reply)
    }
    fn abort(&mut self) {
        drop(self.stdin.take());
        #[cfg(windows)]
        drop(self.job.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Drop for PersistentChild {
    fn drop(&mut self) {
        self.abort();
    }
}
fn wake_reaper() {
    let (epoch, condvar) = &REAPER_WAKE;
    let mut epoch = epoch
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *epoch = epoch.wrapping_add(1);
    condvar.notify_one();
}
fn start_reaper() {
    REAPER.get_or_init(|| {
        std::thread::spawn(|| {
            use std::sync::atomic::Ordering;
            let (epoch, condvar) = &REAPER_WAKE;
            let mut observed = 0;
            loop {
                // The session mutex is never held when waiting on the
                // independent notification mutex (or vice versa).
                let remaining = {
                    let mut slot = match SESSIONS.lock() {
                        Ok(slot) => slot,
                        Err(poisoned) => {
                            drop(poisoned.into_inner().take());
                            return;
                        }
                    };
                    if slot.as_ref().is_some_and(|s| {
                        s.generation != GENERATION.load(Ordering::Acquire)
                            || s.last_used.elapsed() >= SESSION_IDLE
                    }) {
                        // Keep exclusive ownership while joining the child so
                        // a replacement cannot overlap the retired worker.
                        drop(slot.take());
                    }
                    slot.as_ref()
                        .map(|s| SESSION_IDLE.saturating_sub(s.last_used.elapsed()))
                };
                let mut signal = epoch
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                // Catch a notification issued between inspection of the
                // session and entering the wait: no lost wake is possible.
                if *signal == observed {
                    signal = if let Some(timeout) = remaining {
                        condvar
                            .wait_timeout(signal, timeout)
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .0
                    } else {
                        condvar
                            .wait(signal)
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                    };
                }
                observed = *signal;
            }
        });
    });
}
/// Invalidate the current worker and its active request without waiting for
/// child termination on the GUI thread. Use for backend/model changes and
/// mutually exclusive inference workflows.
pub fn retire() {
    use std::sync::atomic::Ordering;
    GENERATION.fetch_add(1, Ordering::AcqRel);
    wake_reaper();
}
/// App-exit only: cancel work and wait briefly for process containment cleanup.
pub fn shutdown() {
    use std::sync::TryLockError;
    retire();
    let deadline = Instant::now() + Duration::from_millis(700);
    loop {
        match SESSIONS.try_lock() {
            Ok(mut slot) => {
                drop(slot.take());
                wake_reaper();
                return;
            }
            Err(TryLockError::Poisoned(poisoned)) => {
                drop(poisoned.into_inner().take());
                wake_reaper();
                return;
            }
            Err(TryLockError::WouldBlock) => {}
        }
        if Instant::now() >= deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    category_id: u32,
    name: String,
    isthing: bool,
    instance_index: Option<u32>,
    confidence: f64,
    queries: Vec<u32>,
    file: String,
    coverage: f64,
    sha256: String,
    bytes: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Discarded {
    query: u32,
    category_id: u32,
    support: usize,
    won: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    #[serde(default)]
    request_id: Option<String>,
    #[serde(default)]
    cold: Option<bool>,
    #[serde(default)]
    selected_query_model: bool,
    #[serde(default)]
    model_hash_ms: Option<f64>,
    #[serde(default)]
    preprocess_ms: Option<f64>,
    #[serde(default)]
    profiling_ms: Option<f64>,
    #[serde(default)]
    write_ms: Option<f64>,
    #[serde(default)]
    provider_evidence: Option<String>,
    #[serde(default)]
    compiled_cache: Option<String>,
    #[serde(default)]
    compiled_cache_ms: Option<f64>,
    width: u32,
    height: u32,
    source_width: u32,
    source_height: u32,
    backend: String,
    provider_nodes: BTreeMap<String, u64>,
    model_sha256: String,
    source_sha256: String,
    score_threshold: f64,
    mask_threshold: f64,
    overlap_area_threshold: f64,
    load_ms: f64,
    inference_ms: f64,
    post_ms: f64,
    elapsed_ms: f64,
    peak_rss_bytes_observed: Option<u64>,
    discarded: Vec<Discarded>,
    items: Vec<Item>,
}
fn category_name(id: u32) -> Option<&'static str> {
    // The authoritative sparse COCO panoptic class map belongs to our pinned worker.
    let data = WORKER
        .lines()
        .find_map(|l| l.strip_prefix("CLASS_DATA='"))?
        .strip_suffix("'")?;
    data.split('|').find_map(|e| {
        let (key, value) = e.split_once(':')?;
        (key.parse::<u32>().ok() == Some(id)).then_some(value)
    })
}
struct ManifestIdentity {
    frame_sha: MaskAssetId,
    original_sha: MaskAssetId,
    frame: [u32; 2],
    dims: [u32; 2],
    backend: Backend,
}
fn read_manifest(dir: &Path) -> Result<Manifest> {
    Ok(serde_json::from_slice(&read_bounded(
        &dir.join("manifest.json"),
        MAX_MANIFEST,
    )?)?)
}
#[cfg(test)]
fn validate_manifest(
    dir: &Path,
    frame_sha: MaskAssetId,
    original_sha: MaskAssetId,
    frame: [u32; 2],
    dims: [u32; 2],
    backend: Backend,
    cancelled: &dyn Fn() -> bool,
) -> Result<Inference> {
    let manifest = read_manifest(dir)?;
    validate_manifest_data(
        dir,
        manifest,
        ManifestIdentity {
            frame_sha,
            original_sha,
            frame,
            dims,
            backend,
        },
        cancelled,
    )
}
fn valid_session_proof(
    previous: Option<&BTreeMap<String, u64>>,
    previous_selected: Option<bool>,
    current: &BTreeMap<String, u64>,
    current_selected: bool,
    cold: Option<bool>,
    backend: Backend,
) -> bool {
    match (previous, cold) {
        (None, Some(true)) => true,
        (Some(previous), Some(false)) => {
            previous == current && previous_selected == Some(current_selected)
        }
        // A failed optional Windows CPU graph can be replaced once by the
        // original, but only with a new ORT session/proof and same provider.
        (Some(_), Some(true)) => {
            cfg!(windows) && backend == Backend::Cpu
                && previous_selected == Some(true) && !current_selected
        }
        _ => false,
    }
}
fn validate_persistent_envelope(m: &Manifest, reply: &serde_json::Value, id: &str) -> Result<()> {
    let cold = m.cold.ok_or("missing smart session cold/warm metadata")?;
    if m.request_id.as_deref() != Some(id)
        || reply.get("request_id").and_then(|v| v.as_str()) != Some(id)
        || reply.get("cold").and_then(|v| v.as_bool()) != Some(cold)
        || reply.get("selected_query_model").and_then(|v| v.as_bool()).unwrap_or(false) != m.selected_query_model
        || reply.get("items").and_then(|v| v.as_u64()) != Some(m.items.len() as u64)
        || reply
            .get("inference_ms")
            .and_then(|v| v.as_f64())
            .is_none_or(|v| (v - m.inference_ms).abs() > 0.001)
        || m.provider_evidence.as_deref()
            != Some("first successful session run; same fixed session thereafter")
        || [m.model_hash_ms, m.preprocess_ms, m.profiling_ms, m.write_ms]
            .into_iter()
            .any(|v| v.is_none_or(|x| !x.is_finite() || !(0.0..=180000.).contains(&x)))
        || m.compiled_cache
            .as_deref()
            .is_some_and(|v| !matches!(v, "off" | "hit" | "miss" | "bypass" | "warm"))
        || m.compiled_cache_ms
            .is_some_and(|v| !v.is_finite() || !(0.0..=180000.).contains(&v))
        || (!cold
            && (m.load_ms != 0.
                || m.model_hash_ms != Some(0.)
                || m.compiled_cache_ms.is_some_and(|v| v != 0.)))
    {
        return Err("stale or invalid persistent smart mask worker result".into());
    }
    Ok(())
}
fn validate_manifest_data(
    dir: &Path,
    m: Manifest,
    identity: ManifestIdentity,
    cancelled: &dyn Fn() -> bool,
) -> Result<Inference> {
    check(cancelled)?;
    let ManifestIdentity {
        frame_sha,
        original_sha,
        frame,
        dims,
        backend,
    } = identity;
    let [fw, fh] = frame;
    if fw == 0 || fh == 0 {
        return Err("invalid smart mask frame dimensions".into());
    }
    let scale = (512.0 / f64::from(fw.min(fh))).min(768.0 / f64::from(fw.max(fh)));
    let valid_dim =
        |a: u32, b: u32| (f64::from(a) - (f64::from(b) * scale).max(1.0)).abs() <= 0.501;
    if m.version != 1
        || m.source_width != fw
        || m.source_height != fh
        || !(1..=EDGE).contains(&m.width)
        || !(1..=EDGE).contains(&m.height)
        || !valid_dim(m.width, fw)
        || !valid_dim(m.height, fh)
        || m.backend != backend.name()
        || (m.selected_query_model && !(cfg!(target_os = "macos") || (cfg!(windows) && backend == Backend::Cpu)))
        || parse_sha(&m.model_sha256)? != parse_sha(MODEL_SHA)?
        || parse_sha(&m.source_sha256)? != frame_sha
        || m.score_threshold != 0.5
        || m.mask_threshold != 0.5
        || m.overlap_area_threshold != 0.8
        || m.provider_nodes
            .get(backend.provider())
            .copied()
            .unwrap_or(0)
            == 0
        || m.provider_nodes.iter().any(|(k, &v)| {
            (k != backend.provider() && k != "CPUExecutionProvider") || v == 0 || v > 1_000_000
        })
        || [m.load_ms, m.inference_ms, m.post_ms, m.elapsed_ms]
            .iter()
            .any(|x| !x.is_finite() || *x < 0.0 || *x > 180_000.0)
        || m.items.len() > 100
        || m.discarded.len() > 100
    {
        return Err("invalid smart mask manifest identity or execution metadata".into());
    }
    let n = (m.width * m.height) as usize;
    if n * m.items.len() > TOTAL_BYTES {
        return Err("smart mask candidates exceed the memory budget".into());
    }
    let mut queries = HashSet::new();
    let mut categories = HashSet::new();
    let mut candidates = Vec::with_capacity(m.items.len());
    for d in &m.discarded {
        if d.query >= 100
            || category_name(d.category_id).is_none()
            || d.support > n
            || d.won > n
            || !queries.insert(d.query)
        {
            return Err("invalid smart mask discarded query".into());
        }
    }
    for (i, item) in m.items.into_iter().enumerate() {
        check(cancelled)?;
        let valid_queries =
            !item.queries.is_empty() && item.queries.iter().all(|&q| q < 100 && queries.insert(q));
        let valid_instance = if item.isthing {
            item.queries.len() == 1 && item.instance_index == item.queries.first().copied()
        } else {
            item.instance_index.is_none() && categories.insert(item.category_id)
        };
        let expected = format!("mask-{i:03}.gray8");
        if category_name(item.category_id) != Some(item.name.as_str())
            || item.isthing != (item.category_id <= 90)
            || !valid_queries
            || !valid_instance
            || item.file != expected
            || item.bytes != n
            || !item.confidence.is_finite()
            || !(0.5..=1.0).contains(&item.confidence)
            || !item.coverage.is_finite()
            || !(0.0..=1.0).contains(&item.coverage)
        {
            return Err("invalid smart mask candidate".into());
        }
        let alpha = read_bounded(&dir.join(&expected), n)?;
        if alpha.len() != n || digest(&alpha) != parse_sha(&item.sha256)? {
            return Err("smart mask candidate hash or length mismatch".into());
        }
        let coverage = alpha.iter().filter(|&&v| v != 0).count() as f64 / n as f64;
        if coverage == 0.0 || (coverage - item.coverage).abs() > 1e-9 {
            return Err("invalid smart mask coverage".into());
        }
        let metadata = MaskMetadata {
            source_sha256: original_sha,
            model_sha256: parse_sha(MODEL_SHA)?,
            model_id: MODEL_ID.into(),
            model_version: MODEL_VERSION.into(),
            label: item.name.clone(),
            preprocess: PREPROCESS.into(),
            source_width: dims[0],
            source_height: dims[1],
            width: m.width,
            height: m.height,
        };
        metadata.validate()?;
        candidates.push(Candidate {
            label: item.name,
            category_id: item.category_id,
            isthing: item.isthing,
            instance_index: item.instance_index,
            confidence: item.confidence,
            coverage,
            metadata,
            alpha,
        });
    }
    Ok(Inference {
        candidates,
        backend,
        provider_nodes: m.provider_nodes,
        load_ms: m.load_ms,
        inference_ms: m.inference_ms,
        post_ms: m.post_ms,
        elapsed_ms: m.elapsed_ms,
        cold_session: m.cold.unwrap_or(true),
        selected_query_model: m.selected_query_model,
        host_elapsed_ms: m.elapsed_ms,
        source_prepare_ms: 0.,
        worker_start_ms: 0.,
        compiled_cache: m.compiled_cache,
        compiled_cache_ms: m.compiled_cache_ms,
        peak_rss_bytes_observed: m.peak_rss_bytes_observed,
    })
}

/// Run an explicitly configured model without editing the source or writing mask assets.
pub fn infer(
    photo: &Path,
    mode: Mode,
    model: Option<&Path>,
    backend: Backend,
    registry: Option<&Registry>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<Inference> {
    use std::sync::{TryLockError, atomic::Ordering};
    let host_start = Instant::now();
    let generation = GENERATION.load(Ordering::Acquire);
    let cancelled = &|| cancelled() || GENERATION.load(Ordering::Acquire) != generation;
    // A superseded job may still be cancelling. The next current request
    // waits cooperatively rather than racing two model sessions.
    let _slot = loop {
        check(cancelled)?;
        match INFERENCE_SLOT.try_lock() {
            Ok(lock) => break lock,
            Err(TryLockError::WouldBlock) => {
                if host_start.elapsed() > REQUEST_TIMEOUT {
                    return Err("smart mask queue timed out".into());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(TryLockError::Poisoned(_)) => return Err("smart mask service unavailable".into()),
        }
    };
    let model = std::path::absolute(
        model
            .map(Path::to_owned)
            .or_else(default_model_path)
            .ok_or("smart mask model not configured")?,
    )?;
    let (python, cfg) = runtime()?;
    let key = SessionKey::new(model, backend, python, cfg)?;
    let prepare_source = || -> Result<_> {
        let prep = Instant::now();
        let original_sha = mask_assets::sha256_file(photo)?;
        let (rgb, dims) = source_frame(photo, mode, registry, cancelled)?;
        check(cancelled)?;
        Ok((
            original_sha,
            rgb,
            dims,
            prep.elapsed().as_secs_f64() * 1000.,
        ))
    };
    check(cancelled)?;
    start_reaper();
    let mut slot = SESSIONS
        .lock()
        .map_err(|_| "smart mask session service unavailable")?;
    if slot.as_ref().is_some_and(|s| {
        s.key != key || s.generation != generation || s.last_used.elapsed() >= SESSION_IDLE
    }) {
        drop(slot.take());
    }
    if slot
        .as_mut()
        .is_some_and(|s| !matches!(s.child.try_wait(), Ok(None)))
    {
        drop(slot.take());
    }
    // Cold: overlap only model hash + Python process handshake with RAW
    // preparation. ONNX model loading still starts after the source frame is
    // ready, so full model weights do not compete with the RAW decode peak.
    // The single inference slot and session lock retain exclusive ownership.
    let ((original_sha, rgb, dims, before_worker), worker_start_ms) = if slot.is_none() {
        let abort_start = std::sync::atomic::AtomicBool::new(false);
        let (source, boot) = std::thread::scope(|scope| {
            let abort = &abort_start;
            let handle = scope.spawn(move || {
                let start = Instant::now();
                let result = PersistentChild::start(key, generation, &|| {
                    cancelled() || abort.load(Ordering::Acquire)
                });
                (result, start.elapsed().as_secs_f64() * 1000.)
            });
            let source = prepare_source();
            if source.is_err() {
                abort_start.store(true, Ordering::Release);
            }
            (source, handle.join())
        });
        let (worker, elapsed) = boot.map_err(|_| "smart mask startup failed")?;
        // If the source failed, drop/abort even an already-handshaken worker.
        let source = source?;
        let worker = worker?;
        check(cancelled)?;
        *slot = Some(worker);
        (source, elapsed)
    } else {
        (prepare_source()?, 0.)
    };
    let frame = [rgb.width(), rgb.height()];
    let result = (|| -> Result<Inference> {
        let session = slot.as_mut().ok_or("smart mask session unavailable")?;
        let request = tempfile::Builder::new()
            .prefix("request-")
            .tempdir_in(&session.root_path)?;
        let id = request
            .path()
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix("request-"))
            .ok_or("invalid smart mask request directory")?
            .to_owned();
        let source = request.path().join("source.png");
        let prep = Instant::now();
        rgb.save_with_format(&source, image::ImageFormat::Png)?;
        drop(rgb);
        let source_sha = mask_assets::sha256_file(&source)?;
        let source_prepare_ms = before_worker + prep.elapsed().as_secs_f64() * 1000.;
        let reply = session.request(&request, &id, cancelled)?;
        check(cancelled)?;
        if mask_assets::sha256_file(photo)? != original_sha
            || mask_assets::sha256_file(&source)? != source_sha
        {
            return Err("smart mask source changed during inference".into());
        }
        let out = request.path().join("output");
        verify_output_root(&out, request.path())?;
        let manifest = read_manifest(&out)?;
        validate_persistent_envelope(&manifest, &reply, &id)?;
        if !valid_session_proof(
            session.provider_nodes.as_ref(),
            session.selected_query_model,
            &manifest.provider_nodes,
            manifest.selected_query_model,
            manifest.cold,
            backend,
        ) {
            return Err("smart mask worker changed its session provider proof".into());
        }
        session.selected_query_model = Some(manifest.selected_query_model);
        let mut result = validate_manifest_data(
            &out,
            manifest,
            ManifestIdentity {
                frame_sha: source_sha,
                original_sha,
                frame,
                dims,
                backend,
            },
            cancelled,
        )?;
        if result.cold_session {
            session.provider_nodes = Some(result.provider_nodes.clone());
        }
        result.source_prepare_ms = source_prepare_ms;
        result.worker_start_ms = worker_start_ms;
        result.host_elapsed_ms = host_start.elapsed().as_secs_f64() * 1000.;
        session.last_used = Instant::now();
        Ok(result)
    })();
    // Any timeout, cancellation, manifest/identity failure, provider failure
    // or stale reply poisons the session rather than falling back silently.
    if result.is_err() {
        drop(slot.take());
    }
    drop(slot);
    wake_reaper();
    result
}

/// Persist the chosen candidate only. Asset storage independently validates source identity.
pub fn persist(photo: &Path, candidate: &Candidate) -> Result<MaskAssetId> {
    if candidate.metadata.model_sha256 != parse_sha(MODEL_SHA)?
        || candidate.metadata.model_id != MODEL_ID
        || candidate.metadata.model_version != MODEL_VERSION
        || candidate.metadata.preprocess != PREPROCESS
    {
        return Err("smart mask candidate belongs to a different image or model".into());
    }
    mask_assets::store(photo, &candidate.metadata, &candidate.alpha)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn hex(bytes: MaskAssetId) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
    fn fixture(dir: &Path) -> Value {
        let rgb = [7; 32];
        let mut alpha = vec![0u8; 768 * 512];
        alpha[..768].fill(255);
        fs::write(dir.join("mask-000.gray8"), &alpha).unwrap();
        json!({
          "version":1,"width":768,"height":512,"source_width":768,"source_height":512,
          "backend":"cpu","provider_nodes":{"CPUExecutionProvider":40},
          "model_sha256":MODEL_SHA,"source_sha256":hex(rgb),
          "score_threshold":0.5,"mask_threshold":0.5,"overlap_area_threshold":0.8,
          "load_ms":12.0,"inference_ms":24.0,"post_ms":3.0,"elapsed_ms":45.0,
          "peak_rss_bytes_observed":123456,"discarded":[],
          "items":[{"category_id":187,"name":"sky-other-merged","isthing":false,"instance_index":null,
          "confidence":0.9,"queries":[3],"file":"mask-000.gray8","coverage":1.0/512.0,
          "sha256":hex(digest(&alpha)),"bytes":alpha.len()}]
        })
    }
    fn validate_fixture(dir: &Path, m: &Value) -> Result<Inference> {
        fs::write(dir.join("manifest.json"), serde_json::to_vec(m)?)?;
        validate_manifest(
            dir,
            [7; 32],
            [8; 32],
            [768, 512],
            [6000, 4000],
            Backend::Cpu,
            &|| false,
        )
    }
    #[test]
    fn selected_cpu_fallback_requires_fresh_provider_proof() {
        let selected = BTreeMap::from([("CPUExecutionProvider".into(), 1272)]);
        let original = BTreeMap::from([("CPUExecutionProvider".into(), 1254)]);
        assert!(valid_session_proof(None, None, &selected, true, Some(true), Backend::Cpu));
        assert!(valid_session_proof(Some(&selected), Some(true), &selected, true, Some(false), Backend::Cpu));
        assert!(!valid_session_proof(Some(&selected), Some(true), &original, false, Some(false), Backend::Cpu));
        assert_eq!(valid_session_proof(Some(&selected), Some(true), &original, false, Some(true), Backend::Cpu), cfg!(windows));
        assert!(!valid_session_proof(Some(&original), Some(false), &selected, true, Some(true), Backend::Cpu));
        assert!(!valid_session_proof(Some(&selected), Some(true), &original, false, Some(true), Backend::Cuda));
    }

    #[test]
    fn manifest_binds_source_backend_category_and_alpha() {
        let tmp = tempfile::tempdir().unwrap();
        let baseline = fixture(tmp.path());
        let result = validate_fixture(tmp.path(), &baseline).unwrap();
        assert_eq!(result.candidates.len(), 1);
        assert_eq!(result.candidates[0].metadata.source_sha256, [8; 32]);
        assert_eq!(result.candidates[0].metadata.source_width, 6000);
        for (field, bad) in [
            ("file", json!("../mask-000.gray8")),
            ("category_id", json!(92)),
            ("name", json!("person")),
            ("sha256", json!(hex([2; 32]))),
            ("confidence", json!(0.4)),
            ("coverage", json!(0.9)),
            ("bytes", json!(10)),
            ("queries", json!([100])),
        ] {
            let mut m = baseline.clone();
            m["items"][0][field] = bad;
            assert!(validate_fixture(tmp.path(), &m).is_err(), "{field}");
        }
        for (field, bad) in [
            ("source_sha256", json!(hex([3; 32]))),
            ("model_sha256", json!(hex([4; 32]))),
            ("source_width", json!(512)),
            ("width", json!(512)),
            ("backend", json!("cuda")),
            ("provider_nodes", json!({"CUDAExecutionProvider":1})),
        ] {
            let mut m = baseline.clone();
            m[field] = bad;
            assert!(validate_fixture(tmp.path(), &m).is_err(), "{field}");
        }
        let mut duplicated = baseline.clone();
        duplicated["discarded"] = json!([{"query":3,"category_id":187,"support":1,"won":0}]);
        assert!(validate_fixture(tmp.path(), &duplicated).is_err());
        fs::write(tmp.path().join("mask-000.gray8"), [0u8; 10]).unwrap();
        assert!(validate_fixture(tmp.path(), &baseline).is_err());
    }
    #[test]
    fn smart_persistent_protocol_bounded_frames_and_stale_replies() {
        let mut reader = std::io::Cursor::new(b"{\"ok\":true}\n{\"ok\":false}\n");
        assert_eq!(
            bounded_line(&mut reader).unwrap().unwrap(),
            b"{\"ok\":true}\n"
        );
        assert_eq!(
            bounded_line(&mut reader).unwrap().unwrap(),
            b"{\"ok\":false}\n"
        );
        assert!(bounded_line(&mut reader).unwrap().is_none());
        assert!(bounded_line(&mut std::io::Cursor::new(b"truncated")).is_err());
        let mut oversized = vec![b'x'; IPC_LIMIT];
        oversized.push(b'\n');
        assert!(bounded_line(&mut std::io::Cursor::new(oversized)).is_err());

        let tmp = tempfile::tempdir().unwrap();
        let mut manifest = fixture(tmp.path());
        manifest["request_id"] = json!("abc");
        manifest["cold"] = json!(true);
        manifest["model_hash_ms"] = json!(100.);
        manifest["preprocess_ms"] = json!(20.);
        manifest["profiling_ms"] = json!(5.);
        manifest["write_ms"] = json!(3.);
        manifest["provider_evidence"] =
            json!("first successful session run; same fixed session thereafter");
        let reply = json!({"ok":true,"request_id":"abc","items":1,"cold":true,"inference_ms":24.});
        let parsed = |m: &Value| serde_json::from_value::<Manifest>(m.clone()).unwrap();
        assert!(validate_persistent_envelope(&parsed(&manifest), &reply, "abc").is_ok());
        let mut mismatched = reply.clone();
        mismatched["selected_query_model"] = json!(true);
        assert!(validate_persistent_envelope(&parsed(&manifest), &mismatched, "abc").is_err());
        assert!(validate_persistent_envelope(&parsed(&manifest), &reply, "other").is_err());
        let mut stale = reply.clone();
        stale["items"] = json!(2);
        assert!(validate_persistent_envelope(&parsed(&manifest), &stale, "abc").is_err());
        let mut warm_reply = reply.clone();
        warm_reply["cold"] = json!(false);
        manifest["cold"] = json!(false);
        assert!(validate_persistent_envelope(&parsed(&manifest), &warm_reply, "abc").is_err());
        manifest["load_ms"] = json!(0.);
        manifest["model_hash_ms"] = json!(0.);
        assert!(validate_persistent_envelope(&parsed(&manifest), &warm_reply, "abc").is_ok());
        manifest["provider_evidence"] = json!("unverified warm provider");
        assert!(validate_persistent_envelope(&parsed(&manifest), &warm_reply, "abc").is_err());
    }
    #[test]
    fn full_oriented_dimensions_and_category_contract() {
        assert_eq!(
            orient_dimensions([5568, 3712], [512, 768]).unwrap(),
            [3712, 5568]
        );
        assert_eq!(
            orient_dimensions([5568, 3712], [768, 512]).unwrap(),
            [5568, 3712]
        );
        assert!(orient_dimensions([5568, 3712], [640, 640]).is_err());
        assert_eq!(category_name(1), Some("person"));
        assert_eq!(category_name(192), Some("mountain-merged"));
        assert_eq!(category_name(187), Some("sky-other-merged"));
        assert_eq!(category_name(12), None);
    }
    #[test]
    #[ignore = "requires a configured local model and runtime"]
    fn cold_worker_start_cancel_and_bad_source_leave_no_session() -> Result<()> {
        use std::sync::atomic::{AtomicBool, Ordering};
        retire();
        let tmp = tempfile::tempdir()?;
        let bad = tmp.path().join("broken.NEF");
        fs::write(&bad, b"not a camera file")?;
        assert!(
            infer(&bad, Mode::CameraMatched, None, Backend::Cpu, None, &|| {
                false
            })
            .is_err()
        );
        assert!(SESSIONS.lock().unwrap().is_none());
        let photo =
            PathBuf::from(std::env::var_os("NEFKON_BENCH_NEF").ok_or("missing RAW fixture")?);
        let cancel = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(10));
                cancel.store(true, Ordering::Release);
            });
            assert!(
                infer(
                    &photo,
                    Mode::CameraMatched,
                    None,
                    Backend::Cpu,
                    None,
                    &|| { cancel.load(Ordering::Acquire) }
                )
                .is_err()
            );
        });
        assert!(SESSIONS.lock().unwrap().is_none());
        Ok(())
    }

    #[test]
    fn cancellation_and_wrong_original_do_not_write_assets() {
        let tmp = tempfile::tempdir().unwrap();
        let m = fixture(tmp.path());
        assert!(
            validate_manifest(
                tmp.path(),
                [7; 32],
                [8; 32],
                [768, 512],
                [6000, 4000],
                Backend::Cpu,
                &|| true
            )
            .is_err()
        );
        let mut result = validate_fixture(tmp.path(), &m).unwrap();
        let photo = tmp.path().join("photo.jpg");
        fs::write(&photo, b"other image").unwrap();
        assert!(persist(&photo, &result.candidates[0]).is_err());
        assert!(!mask_assets::asset_dir(&photo).unwrap().exists());
        result.candidates[0].metadata.source_sha256 = mask_assets::sha256_file(&photo).unwrap();
        let a = persist(&photo, &result.candidates[0]).unwrap();
        let b = persist(&photo, &result.candidates[0]).unwrap();
        assert_eq!(a, b);
    }
}
