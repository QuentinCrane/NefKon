//! Vendor-neutral, explicitly configured local RGB16 process provider.
//! No SDK dependencies, bindings, bundled runtime, path scanning, or shell.
use super::{Independent, Prepared, Provider, Quality, Source};
use crate::{Result, Rgb16, catalog::Edits, decode};
use std::{
    fs::{self, File},
    io::{BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

pub(super) struct ExternalWorker {
    executable: PathBuf,
}
impl ExternalWorker {
    pub(super) fn explicit(path: PathBuf) -> Result<Self> {
        if !path.is_absolute() {
            return Err("external renderer requires an absolute executable path".into());
        }
        let executable = path.canonicalize()?;
        if !executable.is_file() {
            return Err("external renderer is not a regular file".into());
        }
        Ok(Self { executable })
    }
}
fn supports_edits(e: &Edits) -> bool {
    if e.validate().is_err() {
        return false;
    }
    let mut e = e.effective();
    // Non-rendering metadata and dormant AI settings must not change routing.
    e.rating = 0;
    e.label = 0;
    e.protected = false;
    e.disabled_groups = 0;
    if e.ai_denoise == 0 {
        e.ai_model = 0;
        e.ai_detail = 0;
        e.ai_last_amount = 0;
    }
    if e.grain == 0. {
        e.grain_seed = 0;
    }
    e == Edits {
        ev: e.ev,
        native_wb: e.native_wb,
        native_kelvin: e.native_kelvin,
        native_picture: e.native_picture,
        native_adl: e.native_adl,
        native_process: e.native_process,
        native_tint: e.native_tint,
        native_pc_contrast: e.native_pc_contrast,
        native_pc_saturation: e.native_pc_saturation,
        native_pc_brightness: e.native_pc_brightness,
        native_pc_hue: e.native_pc_hue,
        native_pc_sharpness: e.native_pc_sharpness,
        native_pc_clarity: e.native_pc_clarity,
        native_pc_mid_sharp: e.native_pc_mid_sharp,
        native_flex_tone: e.native_flex_tone,
        native_flex_mixer: e.native_flex_mixer,
        native_flex_grading: e.native_flex_grading,
        native_flex_shared: e.native_flex_shared,
        native_nr: e.native_nr,
        native_dehaze: e.native_dehaze,
        native_portrait: e.native_portrait,
        native_grain: e.native_grain,
        ..Default::default()
    }
}
impl Provider for ExternalWorker {
    fn id(&self) -> &'static str {
        "local RGB16 worker"
    }
    fn supports(&self, path: &Path, edits: &Edits) -> bool {
        let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("");
        self.executable.is_file()
            && (ext.eq_ignore_ascii_case("nef") || ext.eq_ignore_ascii_case("nrw"))
            && supports_edits(edits)
    }
    fn prepare(&self, path: &Path, quality: Quality) -> Result<Box<dyn Prepared>> {
        Ok(Box::new(ExternalPrepared::new(
            self.executable.clone(),
            path,
            quality,
            false,
        )))
    }
    fn prepare_automatic(&self, path: &Path, quality: Quality) -> Result<Box<dyn Prepared>> {
        Ok(Box::new(ExternalPrepared::new(
            self.executable.clone(),
            path,
            quality,
            true,
        )))
    }
}
struct ExternalPrepared {
    executable: PathBuf,
    source: PathBuf,
    quality: Quality,
    automatic: bool,
    actual: Mutex<Option<Source>>,
    dimensions: Mutex<Option<[u32; 2]>>,
}
impl ExternalPrepared {
    fn new(executable: PathBuf, source: &Path, quality: Quality, automatic: bool) -> Self {
        Self {
            executable,
            source: source.to_owned(),
            quality,
            automatic,
            actual: Mutex::new(None),
            dimensions: Mutex::new(None),
        }
    }
    fn execute(&self, e: &Edits, profile: &[u8]) -> Result<Rgb16> {
        if !supports_edits(e) {
            return Err("worker does not support this effective edit".into());
        }
        let scratch = tempfile::Builder::new()
            .prefix("nefkon-external-")
            .tempdir()?;
        let path = scratch
            .path()
            .join(self.source.file_name().ok_or("missing RAW name")?);
        let before = decode::file_digest(&self.source)?;
        fs::copy(&self.source, &path)?;
        if decode::file_digest(&path)? != before || decode::file_digest(&self.source)? != before {
            return Err("RAW changed while making external worker copy".into());
        }
        let icc = scratch.path().join("working.icc");
        fs::write(&icc, profile)?;
        let output = scratch.path().join("render.rgb16");
        let edge = match self.quality {
            Quality::Full => 0,
            Quality::Preview(edge) => edge,
        };
        let mut cmd = Command::new(&self.executable);
        let effective = e.effective();
        let request = crate::native_raw::request(&effective)?;
        let options = scratch.path().join("controls.txt");
        let protocol = if request.is_empty() {
            "--nefkon-render-v1"
        } else {
            fs::write(&options, &request)?;
            "--nefkon-render-v2"
        };
        cmd.arg(protocol)
            .arg(&path)
            .arg(e.effective().ev.to_string())
            .arg(edge.to_string())
            .arg(&icc)
            .arg(&output);
        if !request.is_empty() {
            cmd.arg(&options);
        }
        cmd.current_dir(scratch.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let (job, mut child) = nefkon_windows_worker_job::Job::spawn(&mut cmd)?;
        let started = Instant::now();
        loop {
            if let Some(status) = child.try_wait()? {
                if !status.success() {
                    return Err(format!("external worker process failed: {status}").into());
                }
                break;
            }
            if started.elapsed() > Duration::from_secs(120) {
                drop(job);
                let _ = child.wait();
                return Err("external worker timed out".into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(job);
        let result = read_frame(&output, profile, edge)?;
        if decode::file_digest(&path)? != before || decode::file_digest(&self.source)? != before {
            return Err("RAW changed during external rendering".into());
        }
        if self.quality == Quality::Full {
            *self.dimensions.lock().map_err(|_| "external result lock")? =
                Some([result.width(), result.height()]);
        }
        Ok(result)
    }
}
impl Prepared for ExternalPrepared {
    fn description(&self) -> &str {
        "本地外部 RGB16 显影"
    }
    fn actual_source(&self) -> Option<Source> {
        self.actual.lock().ok()?.clone()
    }
    fn source_dimensions(&self) -> Option<[u32; 2]> {
        *self.dimensions.lock().ok()?
    }
    fn render(&self, e: &Edits) -> Result<Rgb16> {
        self.render_profile(e, None)
    }
    fn render_target(&self, e: &Edits, target: &crate::color::Target) -> Result<Option<Rgb16>> {
        if self.quality != Quality::Full {
            return Ok(None);
        }
        self.render_profile(e, Some(target)).map(Some)
    }
}

impl ExternalPrepared {
    fn render_profile(&self, e: &Edits, target: Option<&crate::color::Target>) -> Result<Rgb16> {
        let srgb;
        let profile = if let Some(target) = target {
            target.icc()
        } else {
            srgb = moxcms::ColorProfile::new_srgb().encode()?;
            &srgb
        };
        *self.actual.lock().map_err(|_| "external result lock")? = None;
        *self.dimensions.lock().map_err(|_| "external result lock")? = None;
        match self.execute(e, profile) {
            Ok(image) => Ok(image),
            Err(error) if self.automatic => {
                let data = Independent.prepare(&self.source, self.quality)?;
                let mut result = data.render(e).map_err(|fallback| {
                    format!("external worker failed: {error}; Rust fallback failed: {fallback}")
                })?;
                *self.actual.lock().map_err(|_| "external result lock")? = Some(Source {
                    provider: "rust",
                    fallback: Some(if crate::native_raw::active(&e.effective()) {
                        "native controls approximated in Rust after worker failure"
                    } else {
                        "external worker failed"
                    }),
                });
                *self.dimensions.lock().map_err(|_| "external result lock")? =
                    data.source_dimensions();
                if let Some(target) = target {
                    target.convert(&mut result)?;
                }
                Ok(result)
            }
            Err(error) => Err(error),
        }
    }
}

fn read_frame(path: &Path, profile: &[u8], edge: u32) -> Result<Rgb16> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err("worker output is not regular".into());
    }
    let mut input = BufReader::new(File::open(path)?);
    let mut header = [0u8; 20];
    input.read_exact(&mut header)?;
    if &header[..8] != b"NFRGB16\0" {
        return Err("invalid RGB16 worker magic".into());
    }
    let w = u32::from_le_bytes(header[8..12].try_into()?);
    let h = u32::from_le_bytes(header[12..16].try_into()?);
    let n = u32::from_le_bytes(header[16..20].try_into()?) as usize;
    if w == 0
        || h == 0
        || w > 32768
        || h > 32768
        || (edge > 0 && w.max(h) > edge + 2)
        || n != profile.len()
        || n > 4 * 1024 * 1024
    {
        return Err("invalid RGB16 worker dimensions/profile".into());
    }
    let count = (w as usize)
        .checked_mul(h as usize)
        .and_then(|x| x.checked_mul(3))
        .ok_or("frame overflow")?;
    if count > 300_000_000 || input.get_ref().metadata()?.len() != 20 + n as u64 + count as u64 * 2
    {
        return Err("invalid RGB16 worker length".into());
    }
    let mut tag = vec![0u8; n];
    input.read_exact(&mut tag)?;
    if tag != profile {
        return Err("worker returned a different working ICC".into());
    }
    let mut pixels = Vec::<u16>::new();
    pixels.try_reserve_exact(count)?;
    let mut block = [0u8; 65536];
    let mut remaining = count;
    while remaining > 0 {
        let len = remaining.min(block.len() / 2);
        input.read_exact(&mut block[..len * 2])?;
        pixels.extend(
            block[..len * 2]
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]])),
        );
        remaining -= len;
    }
    Rgb16::from_raw(w, h, pixels).ok_or_else(|| "invalid RGB16 worker raster".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn supports_only_actual_supported_edits() {
        assert!(supports_edits(&Edits {
            ev: 1.,
            rating: 4,
            ..Default::default()
        }));
        assert!(supports_edits(&Edits {
            ev: 1.,
            disabled_groups: 4,
            ..Default::default()
        }));
        assert!(supports_edits(&Edits {
            native_wb: 3,
            native_kelvin: 5500,
            native_picture: 3,
            native_adl: 4,
            ..Default::default()
        }));
        assert!(!supports_edits(&Edits {
            style: 2,
            ..Default::default()
        }));
        assert!(!supports_edits(&Edits {
            raw_denoise: 50,
            ..Default::default()
        }));
    }
    #[test]
    fn rejects_wrong_icc_truncation_and_oversized_worker_output() {
        let f = tempfile::NamedTempFile::new().unwrap();
        let mut good = b"NFRGB16\0".to_vec();
        for x in [1u32, 1, 3] {
            good.extend(x.to_le_bytes());
        }
        good.extend(b"abc");
        for x in [0u16, 513, 65535] {
            good.extend(x.to_le_bytes());
        }
        fs::write(f.path(), &good).unwrap();
        assert_eq!(
            read_frame(f.path(), b"abc", 1).unwrap().into_raw(),
            vec![0, 513, 65535]
        );
        assert!(read_frame(f.path(), b"abd", 1).is_err());
        fs::write(f.path(), &good[..good.len() - 1]).unwrap();
        assert!(read_frame(f.path(), b"abc", 1).is_err());
        good[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        fs::write(f.path(), &good).unwrap();
        assert!(read_frame(f.path(), b"abc", 0).is_err());
    }
}
