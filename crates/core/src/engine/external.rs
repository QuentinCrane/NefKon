//! Vendor-neutral, explicitly configured local RGB16 process provider.
//! No SDK dependencies, bindings, bundled runtime, path scanning, or shell.
use super::{Independent, Prepared, Provider, Quality, Source};
mod preview_cache;
mod runtime_guard;
mod source_guard;
mod preview_session;
use crate::{Result, Rgb16, catalog::Edits, decode};
use preview_cache::{Cache, Key};
use runtime_guard::Guard;
use source_guard::{Hashes, Snapshot};
use std::{
    fs::{self, File},
    io::{BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};

pub(super) struct ExternalWorker {
    executable: PathBuf,
    guard: Arc<Guard>,
    cache: Arc<Mutex<Cache>>,
    source_hashes: Arc<Hashes>,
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
        Ok(Self {
            guard: Arc::new(Guard::new(executable.clone(), None)),
            cache: Arc::new(Mutex::new(Cache::default())),
            source_hashes: Arc::default(),
            executable,
        })
    }
    pub(super) fn registered(provider: crate::local_provider::LocalProvider) -> Result<Self> {
        let mut worker = Self::explicit(provider.adapter.clone())?;
        if worker.executable != provider.adapter {
            return Err("registered adapter path changed".into());
        }
        worker.guard = Arc::new(Guard::new(worker.executable.clone(), Some(provider)));
        Ok(worker)
    }
}
fn split_edits(e: &Edits) -> Result<(Edits, Edits)> {
    e.validate()?;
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
    // These operate on sensor data/camera color, not on an already developed RGB raster.
    if e.raw_denoise != 0 || e.ai_denoise != 0 || e.camera_fit.is_some() {
        return Err("sensor-domain edits require the independent engine".into());
    }
    let base = Edits {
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
    };
    let mut post = e;
    post.ev = Edits::default().ev;
    post.native_wb = Edits::default().native_wb;
    post.native_kelvin = Edits::default().native_kelvin;
    post.native_picture = Edits::default().native_picture;
    post.native_adl = Edits::default().native_adl;
    // The native SDK already rendered ADL; independent balance is a separate post stage.
    post.dynamic_tone_explicit = false;
    post.native_process = Edits::default().native_process;
    post.native_tint = Edits::default().native_tint;
    post.native_pc_contrast = Edits::default().native_pc_contrast;
    post.native_pc_saturation = Edits::default().native_pc_saturation;
    post.native_pc_brightness = Edits::default().native_pc_brightness;
    post.native_pc_hue = Edits::default().native_pc_hue;
    post.native_pc_sharpness = Edits::default().native_pc_sharpness;
    post.native_pc_clarity = Edits::default().native_pc_clarity;
    post.native_pc_mid_sharp = Edits::default().native_pc_mid_sharp;
    post.native_flex_tone = Edits::default().native_flex_tone;
    post.native_flex_mixer = Edits::default().native_flex_mixer;
    post.native_flex_grading = Edits::default().native_flex_grading;
    post.native_flex_shared = Edits::default().native_flex_shared;
    post.native_nr = Edits::default().native_nr;
    post.native_dehaze = Edits::default().native_dehaze;
    post.native_portrait = Edits::default().native_portrait;
    post.native_grain = Edits::default().native_grain;
    Ok((base, post))
}
// moxcms encodes the current timestamp on every call. The working
// transfer curves and primaries are constant; canonicalize only creation
// metadata, retaining the existing CICP/tag content. This both avoids ICC
// rebuilds and makes same-color-space session identity truly stable.
fn external_working_profile() -> Result<&'static [u8]> {
    static PROFILE:std::sync::OnceLock<std::result::Result<Vec<u8>,String>>=std::sync::OnceLock::new();
    PROFILE.get_or_init(|| {
        let mut bytes=moxcms::ColorProfile::new_srgb().encode().map_err(|e|e.to_string())?;
        bytes[24..36].copy_from_slice(&[0x07,0xeb,0,1,0,1,0,0,0,0,0,0]);
        Ok(bytes)
    }).as_ref().map(Vec::as_slice).map_err(|e|e.clone().into())
}
fn supports_edits(e: &Edits) -> bool {
    split_edits(e).is_ok_and(|(_, post)| post == Edits::default())
}
impl Provider for ExternalWorker {
    fn id(&self) -> &'static str {
        "local RGB16 worker"
    }
    fn requires_verified_render(&self) -> bool {
        true
    }
    fn supports(&self, path: &Path, edits: &Edits) -> bool {
        let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("");
        self.executable.is_file()
            && (ext.eq_ignore_ascii_case("nef") || ext.eq_ignore_ascii_case("nrw"))
            && supports_edits(edits)
    }
    fn supports_automatic(&self, path: &Path, edits: &Edits) -> bool {
        let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("");
        self.executable.is_file()
            && (ext.eq_ignore_ascii_case("nef") || ext.eq_ignore_ascii_case("nrw"))
            && split_edits(edits).is_ok()
    }
    fn capabilities(
        &self,
        source: &Path,
        selected: crate::native_capabilities::Selection,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<crate::native_capabilities::Capabilities> {
        if cancelled() {
            return Err("capability request cancelled".into());
        }
        let runtime = self.guard.identity()?;
        let scratch = tempfile::Builder::new()
            .prefix("nefkon-native-cap-")
            .tempdir()?;
        let raw = scratch
            .path()
            .join(source.file_name().ok_or("missing RAW filename")?);
        let before = self.source_hashes.snapshot(source, true, cancelled)?;
        fs::copy(source, &raw)?;
        if decode::file_digest_controlled(&raw, cancelled)? != before.hash
            || before.verify(source, cancelled).is_err()
        {
            return Err("RAW changed while copying".into());
        }
        let options = scratch.path().join("options.txt");
        fs::write(&options, selected.request()?)?;
        let output = scratch.path().join("capabilities.toml");
        let mut cmd = Command::new(&self.executable);
        cmd.arg("--nefkon-probe-v1")
            .arg(&raw)
            .arg(&output)
            .arg(&options)
            .current_dir(scratch.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if cancelled() {
            return Err("capability request cancelled".into());
        }
        let status =
            crate::local_provider::run_worker(&mut cmd, Duration::from_secs(12), cancelled)?;
        if !status.success() {
            return Err(format!("provider capability readback unavailable: {status}").into());
        }
        if cancelled()
            || before.verify(source, cancelled).is_err()
            || decode::file_digest_controlled(&raw, cancelled)? != before.hash
        {
            return Err("capability source changed or superseded".into());
        }
        if self.guard.identity()? != runtime {
            return Err("registered runtime changed during capability probe".into());
        }
        if !fs::symlink_metadata(&output)?.is_file() {
            return Err("invalid capability output".into());
        }
        let mut text = String::new();
        File::open(&output)?.take(16385).read_to_string(&mut text)?;
        crate::native_capabilities::Capabilities::parse(&text)
    }
    fn prepare(&self, path: &Path, quality: Quality) -> Result<Box<dyn Prepared>> {
        Ok(Box::new(ExternalPrepared::new(
            self.executable.clone(),
            path,
            quality,
            false,
            self.guard.clone(),
            self.cache.clone(),
            self.source_hashes.clone(),
        )))
    }
    fn prepare_automatic(&self, path: &Path, quality: Quality) -> Result<Box<dyn Prepared>> {
        Ok(Box::new(ExternalPrepared::new(
            self.executable.clone(),
            path,
            quality,
            true,
            self.guard.clone(),
            self.cache.clone(),
            self.source_hashes.clone(),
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
    guard: Arc<Guard>,
    base_cache: Arc<Mutex<Cache>>,
    source_hashes: Arc<Hashes>,
    preview: Mutex<Option<preview_session::Session>>,
}
impl ExternalPrepared {
    fn new(
        executable: PathBuf,
        source: &Path,
        quality: Quality,
        automatic: bool,
        guard: Arc<Guard>,
        base_cache: Arc<Mutex<Cache>>,
        source_hashes: Arc<Hashes>,
    ) -> Self {
        Self {
            executable,
            source: source.to_owned(),
            quality,
            automatic,
            actual: Mutex::new(None),
            dimensions: Mutex::new(None),
            guard,
            base_cache,
            source_hashes,
            preview: Mutex::new(None),
        }
    }
    fn execute_preview(&self,e:&Edits,profile:&[u8],before:&Snapshot,
        fingerprint:&str,edge:u32,cancelled:&dyn Fn()->bool)->Result<Rgb16> {
        let opts=crate::native_raw::request(&e.effective())?;
        let simple=opts.lines().all(|line|line.split_once('=').is_some_and(|(k,_)|matches!(k,"wb"|"kelvin"|"tint")));
        if !self.guard.preview_v3() || !simple || edge>2048
            || std::env::var_os("NEFKON_DISABLE_SDK_PREVIEW_V3").is_some() {
            // Complex controls, unsupported model, or legacy adapter retain
            // the previously proven clean-session implementation.
            if let Ok(mut session)=self.preview.lock(){*session=None;}
            return self.execute(e,profile,before,cancelled);
        }
        let t=std::env::var_os("NEFKON_EXTERNAL_TIMING").is_some().then(std::time::Instant::now);
        let mut slot=self.preview.lock().map_err(|_|"native preview lock")?;
        let start=slot.as_mut().is_none_or(|s|!s.matches(before,fingerprint,profile,edge));
        if start {
            *slot=None;
            // Restrict the reuse path to the tested camera family. Recheck on
            // every new verified source identity; the existing session already
            // proved its copied RAW is from this family.
            if !crate::photo::read(&self.source).is_ok_and(|p|matches!(p.model.trim(),"NIKON Z 30"|"Z 30")) {
                return self.execute(e,profile,before,cancelled);
            }
            match preview_session::Session::new(&self.executable,&self.source,before,
                fingerprint.to_owned(),profile,edge,cancelled) {
                Ok(s)=>*slot=Some(s),
                Err(_) if !cancelled()=>return self.execute(e,profile,before,cancelled),
                Err(e)=>return Err(e),
            }
        }
        let result=slot.as_mut().unwrap().render(e,cancelled);
        match result {
            Ok(i)=>{
                if let Some(t)=t { eprintln!("external-preview-v3 edge={edge} cold={start} elapsed_ms={:.3}",t.elapsed().as_secs_f64()*1000.); }
                Ok(i)
            },
            Err(error) if cancelled()=>{
                // Keep only an in-flight request which the newest preview
                // can drain; never publish the superseded result.
                if error.to_string()!="render cancelled"
                    || slot.as_ref().is_some_and(|s|!s.cancelled_pending()) {*slot=None;}
                Err(error)
            },
            Err(_)=>{*slot=None;self.execute(e,profile,before,cancelled)}
        }
    }
    fn execute(
        &self,
        e: &Edits,
        profile: &[u8],
        before: &Snapshot,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Rgb16> {
        if !supports_edits(e) {
            return Err("worker does not support this effective edit".into());
        }
        let timing = std::env::var_os("NEFKON_EXTERNAL_TIMING").is_some().then(std::time::Instant::now);
        let scratch = tempfile::Builder::new()
            .prefix("nefkon-external-")
            .tempdir()?;
        let path = scratch
            .path()
            .join(self.source.file_name().ok_or("missing RAW name")?);
        if cancelled() {
            return Err("render cancelled".into());
        }
        fs::copy(&self.source, &path)?;
        if decode::file_digest_controlled(&path, cancelled)? != before.hash
            || before.verify(&self.source, cancelled).is_err()
        {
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
        let worker_start = timing.map(|t|t.elapsed());
        let status =
            crate::local_provider::run_worker(&mut cmd, Duration::from_secs(120), cancelled)?;
        let worker_end = timing.map(|t|t.elapsed());
        if !status.success() {
            return Err(format!("external worker process failed: {status}").into());
        }
        if cancelled() {
            return Err("render cancelled".into());
        }
        let result = read_frame(&output, profile, edge)?;
        if decode::file_digest_controlled(&path, cancelled)? != before.hash
            || before.verify(&self.source, cancelled).is_err()
        {
            return Err("RAW changed during external rendering".into());
        }
        if let (Some(timing),Some(worker_start),Some(worker_end))=(timing,worker_start,worker_end) {
            eprintln!("external-preview edge={edge} scratch_ms={:.3} worker_ms={:.3} output_verify_ms={:.3}",
                worker_start.as_secs_f64()*1000.,
                (worker_end-worker_start).as_secs_f64()*1000.,
                (timing.elapsed()-worker_end).as_secs_f64()*1000.);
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
        self.render_profile(
            e,
            None,
            &|| false,
            &crate::mask_assets::MaskAssets::default(),
        )
    }
    fn render_controlled(&self, e: &Edits, cancelled: &dyn Fn() -> bool) -> Result<Rgb16> {
        self.render_profile(
            e,
            None,
            cancelled,
            &crate::mask_assets::MaskAssets::default(),
        )
    }
    #[cfg(target_os = "macos")]
    fn render_with_mask_view(
        &self,
        e: &Edits,
        assets: &crate::mask_assets::MaskAssets,
        view: crate::render::MaskView<'_>,
    ) -> Option<Result<Rgb16>> {
        self.automatic
            .then(|| self.render_inner(e, None, view.cancelled, assets, Some(view)))
    }
    fn render_mask_preview(
        &self,
        e: &Edits,
        layer: Option<usize>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<Rgb16>> {
        if !self.automatic || cancelled() {
            return Ok(None);
        }
        let (base, mut post) = split_edits(e)?;
        // Effective output strips dormant, zero-adjustment layers; an editing
        // overlay must instead show their authored shape, without publishing
        // the mask into a strict or bypassed output.
        if !e.bypass && e.disabled_groups & 32 == 0 {
            post.masks = e.masks;
        }
        let rgb = self.render_profile(
            &base,
            None,
            cancelled,
            &crate::mask_assets::MaskAssets::default(),
        )?;
        if cancelled() || self.actual_source().is_some_and(|s| s.fallback.is_some()) {
            return Ok(None);
        }
        let img = image::DynamicImage::ImageRgb16(rgb);
        let result = match layer {
            Some(index) => crate::render::adjust_rgb_mask_preview(img, &post, index)?,
            None => crate::render::adjust_rgb_mask_base_preview(img, &post)?,
        };
        Ok(Some(result))
    }
    fn render_with_assets(
        &self,
        e: &Edits,
        assets: &crate::mask_assets::MaskAssets,
    ) -> Result<Rgb16> {
        self.render_profile(e, None, &|| false, assets)
    }
    fn render_controlled_with_assets(
        &self,
        e: &Edits,
        assets: &crate::mask_assets::MaskAssets,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Rgb16> {
        self.render_profile(e, None, cancelled, assets)
    }
    fn render_target_with_assets(
        &self,
        e: &Edits,
        target: &crate::color::Target,
        assets: &crate::mask_assets::MaskAssets,
    ) -> Result<Option<Rgb16>> {
        if self.quality != Quality::Full {
            return Ok(None);
        }
        self.render_profile(e, Some(target), &|| false, assets)
            .map(Some)
    }
    fn render_mask_preview_with_assets(
        &self,
        e: &Edits,
        layer: Option<usize>,
        assets: &crate::mask_assets::MaskAssets,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<Rgb16>> {
        if !self.automatic || cancelled() {
            return Ok(None);
        }
        let (base, mut post) = split_edits(e)?;
        if !e.bypass && e.disabled_groups & 32 == 0 {
            post.masks = e.masks;
        }
        let rgb = self.render_profile(
            &base,
            None,
            cancelled,
            &crate::mask_assets::MaskAssets::default(),
        )?;
        if cancelled() || self.actual_source().is_some_and(|s| s.fallback.is_some()) {
            return Ok(None);
        }
        let img = image::DynamicImage::ImageRgb16(rgb);
        let result = match layer {
            Some(index) => {
                crate::render::adjust_rgb_mask_preview_with_assets(img, &post, index, assets)?
            }
            None => crate::render::adjust_rgb_mask_base_preview_with_assets(img, &post, assets)?,
        };
        Ok(Some(result))
    }
    fn render_target(&self, e: &Edits, target: &crate::color::Target) -> Result<Option<Rgb16>> {
        if self.quality != Quality::Full {
            return Ok(None);
        }
        self.render_profile(
            e,
            Some(target),
            &|| false,
            &crate::mask_assets::MaskAssets::default(),
        )
        .map(Some)
    }
}

impl ExternalPrepared {
    fn render_profile(
        &self,
        e: &Edits,
        target: Option<&crate::color::Target>,
        cancelled: &dyn Fn() -> bool,
        assets: &crate::mask_assets::MaskAssets,
    ) -> Result<Rgb16> {
        self.render_inner(e, target, cancelled, assets, None)
    }
    fn render_inner(
        &self,
        e: &Edits,
        target: Option<&crate::color::Target>,
        cancelled: &dyn Fn() -> bool,
        assets: &crate::mask_assets::MaskAssets,
        view: Option<crate::render::MaskView<'_>>,
    ) -> Result<Rgb16> {
        let (base, post) = split_edits(e)?;
        let hybrid = post != Edits::default();
        if hybrid && !self.automatic {
            return Err("strict external mode does not permit independent post-processing".into());
        }
        let srgb=external_working_profile()?;
        let profile = if !hybrid {
            target.map_or(srgb, |t| t.icc())
        } else {
            srgb
        };
        *self.actual.lock().map_err(|_| "external result lock")? = None;
        *self.dimensions.lock().map_err(|_| "external result lock")? = None;
        let source_hash =
            self.source_hashes
                .snapshot(&self.source, self.quality != Quality::Full, cancelled)?;
        if cancelled() {
            return Err("render cancelled".into());
        }
        let result = (|| {
            let runtime = self.guard.identity()?;
            let mut pending = None;
            let mut image = if let Quality::Preview(edge) = self.quality {
                let key = Key {
                    source: self.source.clone(),
                    source_hash: source_hash.hash.clone(),
                    provider: runtime.fingerprint.clone(),
                    edge,
                    edits: base,
                };
                // Never hold the shared LRU lock while the SDK worker runs.
                let hit = self
                    .base_cache
                    .lock()
                    .map_err(|_| "external cache lock")?
                    .get(&key);
                if let Some(raster) = hit {
                    (*raster).clone()
                } else {
                    let image=self.execute_preview(&base,profile,&source_hash,&runtime.fingerprint,edge,cancelled)?;
                    if Cache::fits(&image) {
                        pending = Some((key, Arc::new(image.clone())));
                    }
                    image
                }
            } else {
                self.execute(&base, profile, &source_hash, cancelled)?
            };
            if cancelled() {
                return Err("render cancelled".into());
            }
            if let Some(view) = view {
                let mut authored = post;
                if !e.bypass && e.disabled_groups & 32 == 0 {
                    authored.masks = e.masks;
                }
                image = crate::render::adjust_rgb_mask_view(image, &authored, assets, view)?;
            } else if hybrid {
                image = crate::render::adjust_rgb_with_assets(
                    image::DynamicImage::ImageRgb16(image),
                    &post,
                    assets,
                )?
                .into_rgb16();
            }
            if hybrid {
                if let Some(target) = target {
                    target.convert(&mut image)?;
                }
                *self.actual.lock().map_err(|_| "external result lock")? = Some(Source {
                    provider: "local RGB16 + Rust raster",
                    fallback: None,
                });
            }
            if cancelled() {
                return Err("render cancelled".into());
            }
            source_hash.verify(&self.source, cancelled)?;
            if self.guard.identity()? != runtime {
                return Err("registered runtime changed during rendering".into());
            }
            if cancelled() {
                return Err("render cancelled".into());
            }
            if let Some((key, raster)) = pending {
                self.base_cache
                    .lock()
                    .map_err(|_| "external cache lock")?
                    .put(key, raster);
            }
            Ok(image)
        })();
        match result {
            Ok(image) => Ok(image),
            Err(error) if self.automatic && !cancelled() => {
                let data = Independent.prepare(&self.source, self.quality)?;
                let mut result = data
                    .render_controlled_with_assets(e, assets, cancelled)
                    .map_err(|fallback| {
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
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair)),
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
    fn automatic_split_preserves_native_stage_and_never_applies_it_twice() {
        let edit = Edits {
            ev: 0.75,
            native_picture: 3,
            native_pc_contrast: Some(-1.),
            contrast: 0.2,
            turns: 1,
            crop: [0.1, 0., 0., 0.],
            rating: 5,
            ..Default::default()
        };
        let (base, post) = split_edits(&edit).unwrap();
        assert_eq!(base.ev, 0.75);
        assert_eq!(base.native_pc_contrast, Some(-1.));
        assert_eq!(base.turns, 0);
        assert_eq!(post.ev, 0.);
        assert!(!crate::native_raw::active(&post));
        assert_eq!(post.contrast, 0.2);
        assert_eq!(post.turns, 1);
        assert_eq!(post.crop, edit.crop);
        assert_eq!(post.rating, 0);
        assert!(supports_edits(&base));
        assert!(!supports_edits(&edit));
        assert!(
            split_edits(&Edits {
                ai_denoise: 50,
                ..Default::default()
            })
            .is_err()
        );
        assert!(
            split_edits(&Edits {
                raw_denoise: 30,
                ..Default::default()
            })
            .is_err()
        );
        assert_eq!(
            split_edits(&Edits {
                bypass: true,
                ..edit
            })
            .unwrap(),
            (Edits::default(), Edits::default())
        );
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

#[test]
fn actual_independent_masks_require_post_processing_but_dormant_masks_do_not() {
    use crate::masks::{MaskOp, MaskShape};
    let mut e = Edits::default();
    let layer = e.masks.add_layer().unwrap();
    e.masks
        .push_component(
            layer,
            MaskOp::Add,
            MaskShape::Linear {
                start: [0.25, 0.5],
                end: [0.75, 0.5],
            },
        )
        .unwrap();
    assert!(
        supports_edits(&e),
        "zero-adjustment authored mask must not change strict output"
    );
    e.masks.layers[layer].adjustments.ev = 1.;
    assert!(
        !supports_edits(&e),
        "strict native cannot silently ignore an effective mask"
    );
    let (base, post) = split_edits(&e).unwrap();
    assert!(base.masks.is_empty());
    assert_eq!(post.masks, e.masks);
    e.masks.layers[layer].disabled = true;
    assert!(supports_edits(&e));
    e.masks.layers[layer].disabled = false;
    e.disabled_groups |= 32;
    assert!(supports_edits(&e));
}
