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
    io::Read,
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
    pub peak_rss_bytes_observed: Option<u64>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RuntimeConfig {
    python: Option<PathBuf>,
    dependencies: Option<PathBuf>,
    dll_paths: Vec<PathBuf>,
}
fn runtime_config_path() -> Option<PathBuf> {
    env_path("NEFKON_AI_CONFIG").or_else(|| {
        if cfg!(windows) {
            env_path("LOCALAPPDATA").map(|p| p.join("NefKonAI/runtime.toml"))
        } else if cfg!(target_os = "macos") {
            env_path("HOME").map(|p| p.join("Library/Application Support/NefKonAI/runtime.toml"))
        } else {
            env_path("XDG_CONFIG_HOME")
                .or_else(|| env_path("HOME").map(|p| p.join(".config")))
                .map(|p| p.join("NefKonAI/runtime.toml"))
        }
    })
}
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

fn source_frame(photo: &Path, cancelled: &dyn Fn() -> bool) -> Result<(image::RgbImage, [u32; 2])> {
    check(cancelled)?;
    if decode::is_raw(photo) {
        let registry = Registry::default();
        let edits = Edits::default();
        let select = registry.select(Mode::CameraMatched, photo, &edits)?;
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
        let rgb = img.thumbnail(EDGE, EDGE).into_rgb8();
        check(cancelled)?;
        Ok((rgb, dims))
    }
}
fn run_worker(
    mut cmd: Command,
    cancel_file: &Path,
    log: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<()> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(File::create(log)?);
    #[cfg(windows)]
    let (job, mut child) = nefkon_windows_worker_job::Job::spawn(&mut cmd)?;
    #[cfg(not(windows))]
    let mut child = cmd.spawn()?;
    let start = Instant::now();
    let outcome = loop {
        if cancelled() || start.elapsed() > Duration::from_secs(180) {
            let _ = File::create(cancel_file);
            let grace = Instant::now();
            while grace.elapsed() < Duration::from_millis(250) {
                match child.try_wait() {
                    Ok(Some(_)) | Err(_) => break,
                    Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                }
            }
            break Err(if cancelled() {
                "smart mask cancelled"
            } else {
                "smart mask worker timed out"
            }
            .into());
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break Ok(()),
            Ok(Some(_)) => {
                let message = read_bounded(log, 16 * 1024)
                    .ok()
                    .map(|b| String::from_utf8_lossy(&b).trim().to_owned())
                    .unwrap_or_default();
                break Err(format!("smart mask worker failed: {message}").into());
            }
            Err(e) => break Err(e.into()),
            Ok(None) => std::thread::sleep(Duration::from_millis(30)),
        }
    };
    // Closing the Windows Job kills the Python process tree, including launchers.
    #[cfg(windows)]
    drop(job);
    let _ = child.kill();
    let _ = child.wait();
    outcome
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
fn validate_manifest(
    dir: &Path,
    frame_sha: MaskAssetId,
    original_sha: MaskAssetId,
    frame: [u32; 2],
    dims: [u32; 2],
    backend: Backend,
    cancelled: &dyn Fn() -> bool,
) -> Result<Inference> {
    check(cancelled)?;
    let manifest: Manifest =
        serde_json::from_slice(&read_bounded(&dir.join("manifest.json"), MAX_MANIFEST)?)?;
    let m = manifest;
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
        peak_rss_bytes_observed: m.peak_rss_bytes_observed,
    })
}

/// Run an explicitly configured model without editing the source or writing mask assets.
pub fn infer(
    photo: &Path,
    model: Option<&Path>,
    backend: Backend,
    cancelled: &dyn Fn() -> bool,
) -> Result<Inference> {
    let _slot = INFERENCE_SLOT
        .try_lock()
        .map_err(|_| "smart mask inference already running")?;
    check(cancelled)?;
    let model = std::path::absolute(
        model
            .map(Path::to_owned)
            .or_else(default_model_path)
            .ok_or("smart mask model not configured")?,
    )?;
    verify_model(&model)?;
    check(cancelled)?;
    let (python, cfg) = runtime()?;
    let original_sha = mask_assets::sha256_file(photo)?;
    let (rgb, dims) = source_frame(photo, cancelled)?;
    let frame = [rgb.width(), rgb.height()];
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("source.png");
    rgb.save_with_format(&source, image::ImageFormat::Png)?;
    drop(rgb);
    let source_sha = mask_assets::sha256_file(&source)?;
    let worker = temp.path().join("worker.py");
    fs::write(&worker, WORKER.as_bytes())?;
    let out = temp.path().join("output");
    let cancel = temp.path().join("cancel");
    let log = temp.path().join("stderr.log");
    let mut cmd = Command::new(python);
    cmd.current_dir(temp.path())
        .arg("-u")
        .arg(&worker)
        .arg("--model")
        .arg(&model)
        .arg("--source-rgb")
        .arg(&source)
        .arg("--out-dir")
        .arg(&out)
        .arg("--cancel-file")
        .arg(&cancel)
        .args([
            "--backend",
            backend.name(),
            "--short-edge",
            "512",
            "--long-edge",
            "768",
        ]);
    cmd.env("PYTHONNOUSERSITE", "1")
        .env("PYTHONDONTWRITEBYTECODE", "1");
    if let Some(p) = cfg.dependencies {
        cmd.env("PYTHONPATH", std::path::absolute(p)?);
    }
    if !cfg.dll_paths.is_empty() {
        let mut paths = cfg
            .dll_paths
            .into_iter()
            .map(std::path::absolute)
            .collect::<std::io::Result<Vec<_>>>()?;
        if let Some(path) = std::env::var_os("PATH") {
            paths.extend(std::env::split_paths(&path));
        }
        cmd.env("PATH", std::env::join_paths(paths)?);
    }
    check(cancelled)?;
    run_worker(cmd, &cancel, &log, cancelled)?;
    check(cancelled)?;
    verify_model(&model)?;
    if mask_assets::sha256_file(photo)? != original_sha
        || mask_assets::sha256_file(&source)? != source_sha
    {
        return Err("smart mask source changed during inference".into());
    }
    validate_manifest(
        &out,
        source_sha,
        original_sha,
        frame,
        dims,
        backend,
        cancelled,
    )
}

/// Persist the chosen candidate only. Asset storage independently validates source identity.
pub fn persist(photo: &Path, candidate: &Candidate) -> Result<MaskAssetId> {
    if candidate.metadata.model_sha256 != parse_sha(MODEL_SHA)?
        || candidate.metadata.model_id != MODEL_ID
        || candidate.metadata.model_version != MODEL_VERSION
        || candidate.metadata.preprocess != PREPROCESS
        || candidate.metadata.source_sha256 != mask_assets::sha256_file(photo)?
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
