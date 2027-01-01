//! Render-engine boundary. All providers must return display-ready, encoded RGB16 sRGB.
//! An optional native adapter must be registered explicitly by its authorized host;
//! this crate has no discovery, SDK bindings, or Nikon code.
use crate::{Result, Rgb16, catalog::Edits, decode, render};
mod camera_match;
#[cfg(any(windows, target_os = "macos"))]
mod external;
use camera_match::{CameraMatchCache, MatchedPrepared};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Mode {
    #[default]
    Independent,
    /// Independent RAW rendering with an automatically measured as-shot color baseline.
    CameraMatched,
    /// Prefer a registered optional provider; fall back only if absent or unsupported.
    Auto,
    /// Never silently use the independent engine.
    AlternateRequired,
    /// Manual only. Remains available alongside an enrolled SDK.
    #[cfg(target_os = "macos")]
    CoreImage,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Preview(u32),
    Full,
}
/// Report only actual completed inference tiles; unknown work has no percentage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiProgress {
    Preparing,
    Inference { done: usize, total: Option<usize> },
    Finishing,
    Cached,
}
/// Optional cooperative cancellation and progress for interactive AI analysis.
/// Callbacks execute on the worker thread, never the UI thread.
pub struct AiControl<'a> {
    pub cancelled: &'a dyn Fn() -> bool,
    pub progress: &'a dyn Fn(AiProgress),
}
impl AiControl<'_> {
    pub(crate) fn check(&self) -> Result<()> {
        if (self.cancelled)() {
            Err("AI analysis cancelled".into())
        } else {
            Ok(())
        }
    }
}
pub trait Prepared: Send {
    /// Full effective RAW raster before orientation, user edits or preview resizing.
    fn source_dimensions(&self) -> Option<[u32; 2]> {
        None
    }
    fn estimate_awb(&self) -> Option<render::awb::AwbEstimate> {
        None
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn display_input(&self, _: &Edits) -> Option<render::DisplayInput<'_>> {
        None
    }
    /// Optional no-resampling display-only RGB8 path. Export and unsupported
    /// edits continue to use the normal 16-bit renderer.
    fn render_display_rgb8(&self, _: &Edits, _: u32) -> Option<render::DisplayPreview> {
        None
    }
    /// Actual render coordinates and baseline, kept separate from the user's edit record.
    fn resolved_edits(&self, edit: &Edits) -> Edits {
        edit.effective()
    }
    fn description(&self) -> &str;
    /// Actual source after an explicitly allowed automatic runtime fallback.
    fn actual_source(&self) -> Option<Source> {
        None
    }
    fn render(&self, edits: &Edits) -> Result<Rgb16>;
    // Interactive work may cancel a superseded process before its full render.
    fn render_controlled(&self, edits: &Edits, cancelled: &dyn Fn() -> bool) -> Result<Rgb16> {
        if cancelled() {
            return Err("render cancelled".into());
        }
        let result = self.render(edits)?;
        if cancelled() {
            return Err("render cancelled".into());
        }
        Ok(result)
    }
    /// Optional fused viewer path. Providers that return None keep using the
    /// separate image and overlay calls. Export never requests an overlay.
    fn render_with_mask_view(
        &self,
        _edits: &Edits,
        _assets: &crate::mask_assets::MaskAssets,
        _view: render::MaskView<'_>,
    ) -> Option<Result<Rgb16>> {
        None
    }
    /// Preview-only coverage (Some layer) or unmasked pre-local working colors
    /// (None for eyedropper). None means the provider cannot produce an honest
    /// preview; never substitute raw/embedded or altered output for the mask.
    fn render_mask_preview(
        &self,
        _edits: &Edits,
        _layer: Option<usize>,
        _cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<Rgb16>> {
        Ok(None)
    }
    /// Verified, per-photo raster mask assets are passed explicitly.
    /// Unknown providers must not silently omit a local AI selection.
    fn render_with_assets(
        &self,
        edits: &Edits,
        _assets: &crate::mask_assets::MaskAssets,
    ) -> Result<Rgb16> {
        if edits.masks.requires_assets() {
            return Err("renderer does not support raster masks".into());
        }
        self.render(edits)
    }
    fn render_controlled_with_assets(
        &self,
        edits: &Edits,
        assets: &crate::mask_assets::MaskAssets,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Rgb16> {
        if cancelled() {
            return Err("render cancelled".into());
        }
        let image = self.render_with_assets(edits, assets)?;
        if cancelled() {
            return Err("render cancelled".into());
        }
        Ok(image)
    }
    fn render_mask_preview_with_assets(
        &self,
        edits: &Edits,
        layer: Option<usize>,
        assets: &crate::mask_assets::MaskAssets,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<Rgb16>> {
        if edits.masks.contains_raster() {
            return Ok(None);
        }
        let _ = assets;
        self.render_mask_preview(edits, layer, cancelled)
    }
    fn render_target_with_assets(
        &self,
        edits: &Edits,
        target: &crate::color::Target,
        _assets: &crate::mask_assets::MaskAssets,
    ) -> Result<Option<Rgb16>> {
        if edits.masks.requires_assets() {
            return Ok(None);
        }
        self.render_target(edits, target)
    }
    fn render_with_progress_and_assets(
        &self,
        edits: &Edits,
        report: &render::Reporter<'_>,
        assets: &crate::mask_assets::MaskAssets,
    ) -> Result<Rgb16> {
        if edits.masks.requires_assets() {
            self.render_with_assets(edits, assets)
        } else {
            self.render_with_progress(edits, report)
        }
    }
    /// Optional direct, validated target-profile render for full-resolution
    /// output only. None preserves the normal sRGB working-space contract.
    /// The caller must not apply the target transform a second time.
    fn render_target(
        &self,
        _edits: &Edits,
        _target: &crate::color::Target,
    ) -> Result<Option<Rgb16>> {
        Ok(None)
    }
    fn render_with_progress(&self, edits: &Edits, _report: &render::Reporter<'_>) -> Result<Rgb16> {
        self.render(edits)
    }
}
pub trait Provider: Send + Sync + std::panic::RefUnwindSafe {
    fn id(&self) -> &'static str;
    /// A provider whose runtime can change must verify it for every rendered frame.
    fn requires_verified_render(&self) -> bool {
        false
    }
    /// Manual-only providers must not change existing automatic export queues.
    fn automatic(&self) -> bool {
        true
    }
    /// A provider must return false for an unsupported format or adjustment;
    /// a failure preparing/rendering supported data is an error, not a fallback.
    fn supports(&self, path: &Path, edits: &Edits) -> bool;
    fn supports_automatic(&self, path: &Path, edits: &Edits) -> bool {
        self.supports(path, edits)
    }
    fn capabilities(
        &self,
        _: &Path,
        _: crate::native_capabilities::Selection,
        _: &dyn Fn() -> bool,
    ) -> Result<crate::native_capabilities::Capabilities> {
        Err("provider does not implement the optional capability protocol".into())
    }
    fn prepare(&self, path: &Path, quality: Quality) -> Result<Box<dyn Prepared>>;
    fn prepare_automatic(&self, path: &Path, quality: Quality) -> Result<Box<dyn Prepared>> {
        self.prepare(path, quality)
    }
}
pub struct Independent;
struct RustPrepared {
    raw_denoise: u8,
    ai_denoise: u8,
    ai_model: u8,
    ai_detail: u8,
    rgb: Arc<render::LinearRgb>,
    info: String,
    dimensions: [u32; 2],
}
impl Prepared for RustPrepared {
    fn source_dimensions(&self) -> Option<[u32; 2]> {
        Some(self.dimensions)
    }
    fn estimate_awb(&self) -> Option<render::awb::AwbEstimate> {
        self.rgb.estimate_awb()
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn display_input(&self, e: &Edits) -> Option<render::DisplayInput<'_>> {
        self.rgb.display_input(e)
    }
    fn render_display_rgb8(&self, edits: &Edits, max_edge: u32) -> Option<render::DisplayPreview> {
        // Do not bypass prepared-input validation or silently render a stale
        // demosaiced/AI version. The normal renderer handles rejected cases.
        let e = edits.effective();
        if e.raw_denoise != self.raw_denoise
            || e.ai_denoise != self.ai_denoise
            || (self.ai_denoise > 0
                && (e.ai_model != self.ai_model || e.ai_detail != self.ai_detail))
        {
            return None;
        }
        self.rgb.display_rgb8(edits, max_edge)
    }
    fn description(&self) -> &str {
        &self.info
    }
    fn render(&self, edits: &Edits) -> Result<Rgb16> {
        if edits.effective().raw_denoise != self.raw_denoise
            || edits.effective().ai_denoise != self.ai_denoise
            || (self.ai_denoise > 0
                && (edits.effective().ai_model != self.ai_model
                    || edits.effective().ai_detail != self.ai_detail))
        {
            return Err("RAW denoise amount changed, prepare again".into());
        }
        self.rgb.render_edits(edits)
    }
    fn render_mask_preview(
        &self,
        edits: &Edits,
        layer: Option<usize>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<Rgb16>> {
        if cancelled() {
            return Err("render cancelled".into());
        }
        let e = edits.effective();
        if e.raw_denoise != self.raw_denoise
            || e.ai_denoise != self.ai_denoise
            || (self.ai_denoise > 0
                && (e.ai_model != self.ai_model || e.ai_detail != self.ai_detail))
        {
            return Err("RAW denoise amount changed, prepare again".into());
        }
        let image = match layer {
            Some(index) => self.rgb.render_mask_preview(edits, index)?,
            None => self.rgb.render_mask_base_preview(edits)?,
        };
        if cancelled() {
            return Err("render cancelled".into());
        }
        Ok(Some(image))
    }
    fn render_with_assets(
        &self,
        edits: &Edits,
        assets: &crate::mask_assets::MaskAssets,
    ) -> Result<Rgb16> {
        self.render_with_progress_and_assets(edits, &|_| {}, assets)
    }
    fn render_with_progress_and_assets(
        &self,
        edits: &Edits,
        report: &render::Reporter<'_>,
        assets: &crate::mask_assets::MaskAssets,
    ) -> Result<Rgb16> {
        let e = edits.effective();
        if e.raw_denoise != self.raw_denoise
            || e.ai_denoise != self.ai_denoise
            || (self.ai_denoise > 0
                && (e.ai_model != self.ai_model || e.ai_detail != self.ai_detail))
        {
            return Err("RAW denoise amount changed, prepare again".into());
        }
        self.rgb
            .render_with_progress_and_assets(edits, report, assets)
    }
    fn render_mask_preview_with_assets(
        &self,
        edits: &Edits,
        layer: Option<usize>,
        assets: &crate::mask_assets::MaskAssets,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<Rgb16>> {
        if cancelled() {
            return Err("render cancelled".into());
        }
        let e = edits.effective();
        if e.raw_denoise != self.raw_denoise
            || e.ai_denoise != self.ai_denoise
            || (self.ai_denoise > 0
                && (e.ai_model != self.ai_model || e.ai_detail != self.ai_detail))
        {
            return Err("RAW denoise amount changed, prepare again".into());
        }
        let image = match layer {
            Some(index) => self
                .rgb
                .render_mask_preview_with_assets(edits, index, assets)?,
            None => self
                .rgb
                .render_mask_base_preview_with_assets(edits, assets)?,
        };
        if cancelled() {
            return Err("render cancelled".into());
        }
        Ok(Some(image))
    }
    fn render_with_progress(&self, edits: &Edits, report: &render::Reporter<'_>) -> Result<Rgb16> {
        if edits.effective().raw_denoise != self.raw_denoise
            || edits.effective().ai_denoise != self.ai_denoise
            || (self.ai_denoise > 0
                && (edits.effective().ai_model != self.ai_model
                    || edits.effective().ai_detail != self.ai_detail))
        {
            return Err("RAW denoise amount changed, prepare again".into());
        }
        self.rgb.render_with_progress(edits, report)
    }
}
impl Provider for Independent {
    fn id(&self) -> &'static str {
        "rust"
    }
    fn supports(&self, p: &Path, e: &Edits) -> bool {
        decode::is_raw(p) && e.validate().is_ok()
    }
    fn prepare(&self, p: &Path, q: Quality) -> Result<Box<dyn Prepared>> {
        Ok(Box::new(RustPrepared::load(p, q, 0, 0, 0, 0)?))
    }
}
#[derive(Clone, Copy)]
struct DenoiseParameters {
    raw_denoise: u8,
    ai_denoise: u8,
    ai_model: u8,
    ai_detail: u8,
}
impl RustPrepared {
    fn load(
        p: &Path,
        q: Quality,
        raw_denoise: u8,
        ai_denoise: u8,
        ai_model: u8,
        ai_detail: u8,
    ) -> Result<Self> {
        Self::load_controlled(
            p,
            q,
            DenoiseParameters {
                raw_denoise,
                ai_denoise,
                ai_model,
                ai_detail,
            },
            None,
            None,
        )
    }

    fn load_controlled(
        p: &Path,
        q: Quality,
        params: DenoiseParameters,
        control: Option<&AiControl<'_>>,
        ai_slot: Option<&AiPreviewSlot>,
    ) -> Result<Self> {
        let DenoiseParameters {
            raw_denoise,
            ai_denoise,
            ai_model,
            ai_detail,
        } = params;
        if ai_denoise > 0
            && let Some(control) = control
        {
            control.check()?;
            (control.progress)(AiProgress::Preparing);
        }
        if raw_denoise == 0
            && ai_denoise == 0
            && let Quality::Preview(edge) = q
            && let Some((rgb, info, dimensions)) = decode::prepare_preview(p, edge)?
        {
            return Ok(Self {
                raw_denoise,
                ai_denoise,
                ai_model,
                ai_detail,
                rgb: Arc::new(rgb),
                info,
                dimensions,
            });
        }
        // The viewer owns a bounded immutable sampled pair from the cold run.
        // Every cold pair hashes the actual bytes before and after. Only an exact
        // verified local NTFS file identity can reuse that source hash; model and
        // helper code checksums are still read in full on every cache hit.
        let candidate = ai_slot.filter(|_| ai_denoise > 0 && matches!(q, Quality::Preview(_)));
        let source_hash = if let Some(slot) = candidate {
            if std::env::var_os("NEFKON_AI_CACHE").is_some_and(|v| v == "0") {
                *slot.lock().map_err(|_| "AI preview cache lock poisoned")? = None;
                None
            } else {
                let stamp = preview_source_stamp(p);
                let old = slot
                    .lock()
                    .map_err(|_| "AI preview cache lock poisoned")?
                    .clone();
                let hash = if let Some(entry) = old.as_ref()
                    && entry.path == p
                    && stamp.is_some()
                    && entry.stamp == stamp
                    && preview_source_stamp(p) == stamp
                {
                    entry.hash
                } else {
                    source_digest(p, control)?
                };
                if let Some(entry) = old {
                    if entry.matches(p, hash, q, raw_denoise, ai_model)
                        && entry.pair.runtime_key
                            == render::verified_runtime_identity(ai_model, control)?
                    {
                        if let Some(control) = control {
                            control.check()?;
                            (control.progress)(AiProgress::Cached);
                        }
                        let (rgb, dimensions) =
                            entry.pair.blended(ai_denoise, ai_detail, control)?;
                        if stamp.is_some()
                            && preview_source_stamp(p) != stamp
                            && source_digest(p, control)? != hash
                        {
                            return Err("RAW changed during cached AI processing".into());
                        }
                        return Ok(Self {
                            raw_denoise,
                            ai_denoise,
                            ai_model,
                            ai_detail,
                            rgb: Arc::new(rgb),
                            info: entry.info,
                            dimensions,
                        });
                    }
                    // Avoid retaining the previous 64 MiB preview throughout the
                    // next full-frame cold analysis.
                    *slot.lock().map_err(|_| "AI preview cache lock poisoned")? = None;
                }
                Some((hash, stamp))
            }
        } else {
            None
        };
        let (mut raw, raw_bits) = decode::sensor_with_bits(p)?;
        render::denoise_raw(&mut raw, raw_denoise)?;
        let bits = raw_bits.map(|v| format!("{v} bit")).unwrap_or_default();
        let info = format!(
            "{}   {} × {}   {bits}",
            raw.clean_model, raw.width, raw.height
        );
        let edge = match q {
            Quality::Preview(n) => Some(n),
            Quality::Full => None,
        };
        let (rgb, dimensions) = if ai_denoise > 0 {
            let (rgb, dimensions, pair) =
                render::develop_ai(raw, ai_denoise, ai_model, ai_detail, edge, control)?;
            if let (Some(slot), Some((hash, stamp)), Some(pair)) = (candidate, source_hash, pair) {
                // A file changed during the cold read is not a stable cache
                // identity. Fail rather than silently binding stale pixels.
                if source_digest(p, control)? != hash {
                    return Err("RAW changed during AI analysis".into());
                }
                if let Some(control) = control {
                    control.check()?;
                }
                *slot.lock().map_err(|_| "AI preview cache lock poisoned")? =
                    Some(AiPreviewSource {
                        path: p.to_owned(),
                        hash,
                        stamp: stamp.filter(|_| preview_source_stamp(p) == stamp),
                        quality: q,
                        raw_denoise,
                        ai_model,
                        pair,
                        info: info.clone(),
                    });
            }
            (rgb, dimensions)
        } else {
            render::develop_owned(raw, edge)?
        };
        Ok(Self {
            raw_denoise,
            ai_denoise,
            ai_model,
            ai_detail,
            rgb: Arc::new(rgb),
            info,
            dimensions,
        })
    }
}

// Viewer-specific AI preview: at most one sampled pair (64 MiB), shared by
// cloned registries. No full-resolution duplicate and no cache files on disk.
#[derive(Clone)]
struct AiPreviewSource {
    path: PathBuf,
    hash: [u8; 32],
    stamp: Option<PreviewSourceStamp>,
    quality: Quality,
    raw_denoise: u8,
    ai_model: u8,
    pair: Arc<render::PreviewPair>,
    info: String,
}
type AiPreviewSlot = Mutex<Option<AiPreviewSource>>;
impl AiPreviewSource {
    fn matches(
        &self,
        p: &Path,
        hash: [u8; 32],
        quality: Quality,
        raw_denoise: u8,
        ai_model: u8,
    ) -> bool {
        self.path == p
            && self.hash == hash
            && self.quality == quality
            && self.raw_denoise == raw_denoise
            && self.ai_model == ai_model
    }
}
#[cfg(windows)]
type PreviewSourceStamp = nefkon_windows_file_ops::FileStamp;
#[cfg(not(windows))]
#[derive(Clone, Copy, PartialEq, Eq)]
struct PreviewSourceStamp;
fn preview_source_stamp(path: &Path) -> Option<PreviewSourceStamp> {
    #[cfg(windows)]
    {
        nefkon_windows_file_ops::local_preview_stamp(path).ok()
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
}
fn source_digest(path: &Path, control: Option<&AiControl<'_>>) -> Result<[u8; 32]> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut sha = Sha256::new();
    let mut bytes = vec![0u8; 256 * 1024];
    loop {
        if let Some(control) = control {
            control.check()?;
        }
        let n = file.read(&mut bytes)?;
        if n == 0 {
            break;
        }
        sha.update(&bytes[..n]);
    }
    Ok(sha.finalize().into())
}

// Only the viewer can populate this slot. Batch/compare jobs can borrow the
// unedited full-resolution source, but never evict it or extend its idle lifetime.
#[derive(Clone)]
struct NativeSource {
    path: PathBuf,
    hash: String,
    rgb: Weak<render::LinearRgb>,
    info: String,
    dimensions: [u32; 2],
}
type NativeSlot = Mutex<Option<NativeSource>>;
impl NativeSource {
    fn reuse(slot: &NativeSlot, path: &Path) -> Option<RustPrepared> {
        let entry = slot.lock().ok()?.clone()?;
        if path != entry.path {
            return None;
        }
        let rgb = entry.rgb.upgrade()?;
        // Never rely on the viewer's timestamp-based preview key for export.
        if decode::file_digest(path).ok()? != entry.hash {
            return None;
        }
        Some(RustPrepared {
            raw_denoise: 0,
            ai_denoise: 0,
            ai_model: 0,
            ai_detail: 0,
            rgb,
            info: entry.info,
            dimensions: entry.dimensions,
        })
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub provider: &'static str,
    pub fallback: Option<&'static str>,
}
impl Source {
    pub fn label(&self) -> String {
        if let Some(reason) = self.fallback {
            format!("{} · 自动回退：{}", self.provider, reason)
        } else {
            self.provider.to_owned()
        }
    }
}
pub struct Selection<'a> {
    raw_denoise: u8,
    ai_denoise: u8,
    ai_model: u8,
    ai_detail: u8,
    pub source: Source,
    automatic: bool,
    provider: &'a dyn Provider,
    native: Option<&'a NativeSlot>,
    ai_preview: Option<&'a AiPreviewSlot>,
    camera_match: Option<&'a CameraMatchCache>,
}
impl Selection<'_> {
    pub fn requires_verified_render(&self) -> bool {
        self.provider.requires_verified_render()
    }

    fn camera_match_data(
        &self,
        path: &Path,
        q: Quality,
    ) -> (
        Option<Option<crate::calibration::CameraFit>>,
        Option<Box<dyn Prepared>>,
    ) {
        let Some(cache) = self.camera_match else {
            return (None, None);
        };
        if let Quality::Preview(edge) = q
            && self.raw_denoise == 0
            && self.ai_denoise == 0
            && self.source.provider == "rust"
        {
            let (fit, preview) = cache.resolve_preview(path, edge);
            let data = preview.map(|p| {
                Box::new(RustPrepared {
                    raw_denoise: 0,
                    ai_denoise: 0,
                    ai_model: 0,
                    ai_detail: 0,
                    rgb: Arc::new(p.rgb),
                    info: p.info,
                    dimensions: p.dimensions,
                }) as Box<dyn Prepared>
            });
            (Some(fit), data)
        } else {
            (Some(cache.resolve(path)), None)
        }
    }

    pub fn prepare(&self, p: &Path, q: Quality) -> Result<Box<dyn Prepared>> {
        let (fit, preview) = self.camera_match_data(p, q);
        let data = match preview {
            Some(value) => value,
            None => self.prepare_plain(p, q)?,
        };
        Ok(MatchedPrepared::wrap(data, fit))
    }

    fn prepare_plain(&self, p: &Path, q: Quality) -> Result<Box<dyn Prepared>> {
        if self.raw_denoise > 0 || self.ai_denoise > 0 {
            return Ok(Box::new(RustPrepared::load(
                p,
                q,
                self.raw_denoise,
                self.ai_denoise,
                self.ai_model,
                self.ai_detail,
            )?));
        }
        if q == Quality::Full
            && let Some(slot) = self.native
            && let Some(data) = NativeSource::reuse(slot, p)
        {
            return Ok(Box::new(data));
        }
        if self.automatic {
            self.provider.prepare_automatic(p, q)
        } else {
            self.provider.prepare(p, q)
        }
    }

    pub fn prepare_for_view_controlled(
        &self,
        p: &Path,
        q: Quality,
        control: &AiControl<'_>,
    ) -> Result<Box<dyn Prepared>> {
        if self.ai_denoise == 0 {
            return self.prepare_for_view(p, q);
        }
        control.check()?;
        let fit = self.camera_match.map(|cache| cache.resolve(p));
        control.check()?;
        let data = Box::new(RustPrepared::load_controlled(
            p,
            q,
            DenoiseParameters {
                raw_denoise: self.raw_denoise,
                ai_denoise: self.ai_denoise,
                ai_model: self.ai_model,
                ai_detail: self.ai_detail,
            },
            Some(control),
            self.ai_preview,
        )?);
        Ok(MatchedPrepared::wrap(data, fit))
    }

    pub fn prepare_for_view(&self, p: &Path, q: Quality) -> Result<Box<dyn Prepared>> {
        let (fit, preview) = self.camera_match_data(p, q);
        let data = match preview {
            Some(value) => value,
            None => self.prepare_for_view_plain(p, q)?,
        };
        Ok(MatchedPrepared::wrap(data, fit))
    }

    fn prepare_for_view_plain(&self, p: &Path, q: Quality) -> Result<Box<dyn Prepared>> {
        if self.ai_denoise > 0 {
            return Ok(Box::new(RustPrepared::load_controlled(
                p,
                q,
                DenoiseParameters {
                    raw_denoise: self.raw_denoise,
                    ai_denoise: self.ai_denoise,
                    ai_model: self.ai_model,
                    ai_detail: self.ai_detail,
                },
                None,
                self.ai_preview,
            )?));
        }
        if self.raw_denoise > 0 {
            return self.prepare_plain(p, q);
        }
        let Some(slot) = self.native.filter(|_| q == Quality::Full) else {
            return if self.automatic {
                self.provider.prepare_automatic(p, q)
            } else {
                self.provider.prepare(p, q)
            };
        };
        let stamp = || {
            let meta = std::fs::metadata(p).ok()?;
            Some((meta.modified().ok()?, meta.len()))
        };
        let before = stamp();
        let data = RustPrepared::load(p, q, 0, 0, 0, 0)?;
        if before.is_some()
            && let Ok(hash) = decode::file_digest(p)
            && before == stamp()
            && let Ok(mut guard) = slot.lock()
        {
            *guard = Some(NativeSource {
                path: p.to_owned(),
                hash,
                rgb: Arc::downgrade(&data.rgb),
                info: data.info.clone(),
                dimensions: data.dimensions,
            });
        }
        Ok(Box::new(data))
    }
}
#[derive(Clone)]
pub struct Registry {
    primary: Arc<dyn Provider>,
    alternate: Option<Arc<dyn Provider>>,
    #[cfg(target_os = "macos")]
    core_image: Option<Arc<dyn Provider>>,
    native: Arc<NativeSlot>,
    ai_preview: Arc<AiPreviewSlot>,
    camera_match: Arc<CameraMatchCache>,
}
impl Default for Registry {
    fn default() -> Self {
        Self {
            primary: Arc::new(Independent),
            alternate: None,
            #[cfg(target_os = "macos")]
            core_image: None,
            native: Arc::default(),
            ai_preview: Arc::default(),
            camera_match: Arc::default(),
        }
    }
}
impl Mode {
    pub fn requires_specific_engine(self) -> bool {
        !matches!(self, Self::Independent | Self::CameraMatched | Self::Auto)
    }
}
impl Registry {
    /// Independent analysis shares content-keyed camera calibration but never
    /// retains the native full-resolution or AI denoise preview cache.
    pub fn for_analysis(&self) -> Self {
        Self {
            primary: Arc::clone(&self.primary),
            alternate: None,
            #[cfg(target_os = "macos")]
            core_image: self.core_image.clone(),
            native: Arc::default(),
            ai_preview: Arc::default(),
            camera_match: Arc::clone(&self.camera_match),
        }
    }
    #[cfg(target_os = "macos")]
    pub fn with_core_image(mut self, provider: Arc<dyn Provider>) -> Self {
        self.core_image = Some(provider);
        self
    }
    #[cfg(target_os = "macos")]
    pub fn has_core_image(&self) -> bool {
        self.core_image.is_some()
    }

    /// Opt-in host configuration only. Normal builds, default registry and
    /// other platforms remain independent with no lookup of SDK files.
    pub fn configured() -> Self {
        #[cfg(windows)]
        if let Some(path) = std::env::var_os("NEFKON_EXTERNAL_RENDERER")
            && let Ok(worker) = external::ExternalWorker::explicit(PathBuf::from(path))
        {
            return Self::with_alternate(Arc::new(worker)).unwrap_or_default();
        }
        Self::default()
    }
    /// Register an explicitly selected local provider. Desktop enrollment
    /// validates the manifest/fingerprints before calling this method; CLI
    /// session overrides remain explicit.
    #[cfg(windows)]
    pub fn with_external_path(path: &Path) -> Result<Self> {
        Self::with_alternate(Arc::new(external::ExternalWorker::explicit(
            path.to_owned(),
        )?))
    }
    /// Enrolled provider retains its exact dependency information; subsequent
    /// cached or cold renders revalidate if any registered file changes.
    #[cfg(any(windows, target_os = "macos"))]
    pub fn with_local_provider(provider: crate::local_provider::LocalProvider) -> Result<Self> {
        Self::with_alternate(Arc::new(external::ExternalWorker::registered(provider)?))
    }
    /// Explicit construction only. Do not ship unapproved SDKs or scan for private libraries.
    pub fn with_alternate(alternate: Arc<dyn Provider>) -> Result<Self> {
        if alternate.id().is_empty() || alternate.id() == "rust" {
            return Err("invalid alternate provider ID".into());
        }
        Ok(Self {
            alternate: Some(alternate),
            ..Default::default()
        })
    }
    pub fn alternate_id(&self) -> Option<&'static str> {
        self.alternate.as_ref().map(|p| p.id())
    }
    pub fn native_capabilities(
        &self,
        path: &Path,
        selected: crate::native_capabilities::Selection,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<crate::native_capabilities::Capabilities> {
        self.alternate
            .as_ref()
            .ok_or("no alternate provider")?
            .capabilities(path, selected, cancelled)
    }
    pub fn select(&self, mode: Mode, p: &Path, e: &Edits) -> Result<Selection<'_>> {
        e.validate()?;
        let mut fallback = None;
        let effective = e.effective();
        let sensor_domain =
            effective.raw_denoise > 0 || effective.ai_denoise > 0 || effective.camera_fit.is_some();
        // This is an explicit independent operation, not an external worker
        // failure. Native recipe approximations still retain their own notice.
        if (mode == Mode::Auto || mode.requires_specific_engine())
            && !(mode == Mode::Auto && sensor_domain)
        {
            let provider = match mode {
                #[cfg(target_os = "macos")]
                Mode::CoreImage => &self.core_image,
                _ => &self.alternate,
            };
            match provider {
                Some(alt)
                    if (mode.requires_specific_engine() || alt.automatic())
                        && e.effective().raw_denoise == 0
                        && e.effective().ai_denoise == 0
                        && (if mode == Mode::Auto {
                            alt.supports_automatic(p, e)
                        } else {
                            alt.supports(p, e)
                        }) =>
                {
                    return Ok(Selection {
                        source: Source {
                            provider: alt.id(),
                            fallback: None,
                        },
                        provider: alt.as_ref(),
                        automatic: mode == Mode::Auto,
                        raw_denoise: 0,
                        ai_denoise: 0,
                        ai_model: 0,
                        ai_detail: 0,
                        native: None,
                        ai_preview: None,
                        camera_match: None,
                    });
                }
                Some(alt) if mode == Mode::Auto && !alt.automatic() => {
                    fallback = Some("manual provider only")
                }
                Some(_) => fallback = Some("alternate does not support this input or edit"),
                None => fallback = Some("no alternate provider registered"),
            }
            if mode.requires_specific_engine() {
                return Err(fallback.unwrap_or("alternate unavailable").into());
            }
        }
        if crate::native_raw::active(&e.effective()) {
            fallback = Some("native controls approximated in Rust");
        }
        if !self.primary.supports(p, e) {
            return Err("independent provider does not support this input or edit".into());
        }
        Ok(Selection {
            source: Source {
                provider: if e.effective().ai_denoise > 0 {
                    if e.effective().ai_model == 2 {
                        "Nonlocal AI"
                    } else if e.effective().ai_model == 1 {
                        "Greycard AI"
                    } else {
                        "RawNIND AI"
                    }
                } else {
                    self.primary.id()
                },
                fallback,
            },
            provider: self.primary.as_ref(),
            automatic: false,
            raw_denoise: e.effective().raw_denoise,
            ai_denoise: e.effective().ai_denoise,
            ai_model: e.effective().ai_model,
            ai_detail: e.effective().ai_detail,
            native: Some(&self.native),
            ai_preview: Some(&self.ai_preview),
            camera_match: (mode == Mode::CameraMatched).then_some(self.camera_match.as_ref()),
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn analysis_registry_shares_calibration_without_retaining_image_or_ai_caches() {
        let viewer = Registry::default();
        let analysis = viewer.for_analysis();
        assert!(Arc::ptr_eq(&viewer.camera_match, &analysis.camera_match));
        assert!(!Arc::ptr_eq(&viewer.native, &analysis.native));
        assert!(!Arc::ptr_eq(&viewer.ai_preview, &analysis.ai_preview));
        assert!(analysis.alternate.is_none());
    }
    #[test]
    fn ai_preview_source_digest_checks_actual_bytes() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"first").unwrap();
        let first = source_digest(file.path(), None).unwrap();
        std::fs::write(file.path(), b"other").unwrap();
        assert_ne!(source_digest(file.path(), None).unwrap(), first);
    }

    #[test]
    #[ignore = "requires public Z30 in NEFKON_BENCH_NEF and installed AI runtime"]
    fn ai_preview_cache_real_raw_matches_full_and_reuses() {
        use std::{cell::RefCell, time::Instant};
        let path = PathBuf::from(std::env::var_os("NEFKON_BENCH_NEF").expect("public sample path"));
        let source_hash = source_digest(&path, None).unwrap();
        let model = std::env::var("NEFKON_BENCH_AI_MODEL")
            .ok()
            .map(|s| s.parse::<u8>().unwrap())
            .unwrap_or(0);
        assert!(model <= 2);
        let slot = AiPreviewSlot::default();
        let events = RefCell::new(Vec::new());
        let control = AiControl {
            cancelled: &|| false,
            progress: &|event| events.borrow_mut().push(event),
        };
        let q = Quality::Preview(2048);
        let started = Instant::now();
        let cold = RustPrepared::load_controlled(
            &path,
            q,
            DenoiseParameters {
                raw_denoise: 0,
                ai_denoise: 50,
                ai_model: model,
                ai_detail: 15,
            },
            Some(&control),
            Some(&slot),
        )
        .unwrap();
        let cold_seconds = started.elapsed().as_secs_f64();
        assert!(slot.lock().unwrap().is_some());
        let old = cold.rgb.render_edits(&Edits::default()).unwrap();
        events.borrow_mut().clear();
        let started = Instant::now();
        let hot = RustPrepared::load_controlled(
            &path,
            q,
            DenoiseParameters {
                raw_denoise: 0,
                ai_denoise: 70,
                ai_model: model,
                ai_detail: 15,
            },
            Some(&control),
            Some(&slot),
        )
        .unwrap();
        let hot_seconds = started.elapsed().as_secs_f64();
        let hot_display = hot.rgb.render_edits(&Edits::default()).unwrap();
        assert_ne!(hot_display.as_raw(), old.as_raw());
        assert_eq!(
            &*events.borrow(),
            &[AiProgress::Preparing, AiProgress::Cached]
        );
        let reference = RustPrepared::load(&path, Quality::Full, 0, 70, model, 15).unwrap();
        let sampled = reference.rgb.preview(2048);
        assert_eq!(hot.dimensions, reference.dimensions);
        let reference_display = sampled.render_edits(&Edits::default()).unwrap();
        assert_eq!(hot_display.dimensions(), reference_display.dimensions());
        assert_eq!(hot_display.as_raw(), reference_display.as_raw());
        assert_eq!(source_digest(&path, None).unwrap(), source_hash);
        println!(
            "AI_PREVIEW_CACHE cold_prepare={cold_seconds:.3}s hot_prepare={hot_seconds:.3}s exact_full_sample=true"
        );
    }

    #[test]
    #[ignore = "requires local Nikon RAW sample"]
    fn native_reuse_requires_same_content_and_a_live_view() {
        let tmp = tempfile::tempdir().unwrap();
        let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/DSC_4301.NEF");
        let path = tmp.path().join("photo.NEF");
        std::fs::copy(input, &path).unwrap();
        let engines = Registry::default();
        let selected = engines
            .select(Mode::Independent, &path, &Edits::default())
            .unwrap();
        let preview = selected
            .prepare_for_view(&path, Quality::Preview(2048))
            .unwrap();
        assert_eq!(preview.source_dimensions(), Some([5568, 3712]));
        assert!(NativeSource::reuse(&engines.native, &path).is_none());
        drop(preview);
        let viewer = selected.prepare_for_view(&path, Quality::Full).unwrap();
        let export = selected.prepare(&path, Quality::Full).unwrap();
        assert_eq!(viewer.source_dimensions(), Some([5568, 3712]));
        assert_eq!(export.source_dimensions(), viewer.source_dimensions());
        let weak = engines.native.lock().unwrap().as_ref().unwrap().rgb.clone();
        assert_eq!(weak.strong_count(), 2);
        assert!(NativeSource::reuse(&engines.native, &tmp.path().join("other.NEF")).is_none());
        let bytes = std::fs::read(&path).unwrap();
        let mut changed = bytes.clone();
        changed[0] ^= 1;
        std::fs::write(&path, changed).unwrap();
        assert!(NativeSource::reuse(&engines.native, &path).is_none());
        std::fs::write(&path, bytes).unwrap();
        drop(export);
        drop(viewer);
        assert!(NativeSource::reuse(&engines.native, &path).is_none());
    }
    #[test]
    #[ignore = "requires Z30 and configured local RawNIND runtime"]
    fn ai_real_view_export() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/DSC_4356.NEF");
        let digest = decode::file_digest(&path).unwrap();
        let registry = Registry::default();
        let e = Edits {
            ai_denoise: 50,
            ..Default::default()
        };
        let selection = registry.select(Mode::Independent, &path, &e).unwrap();
        assert_eq!(selection.source.provider, "RawNIND AI");
        let first = selection
            .prepare_for_view(&path, Quality::Full)
            .unwrap()
            .render(&e)
            .unwrap();
        let second = selection
            .prepare(&path, Quality::Full)
            .unwrap()
            .render(&e)
            .unwrap();
        assert_eq!(first.as_raw(), second.as_raw());
        let plain = registry
            .select(Mode::Independent, &path, &Edits::default())
            .unwrap()
            .prepare(&path, Quality::Full)
            .unwrap()
            .render(&Edits::default())
            .unwrap();
        assert_ne!(first.as_raw(), plain.as_raw());
        assert_eq!(digest, decode::file_digest(&path).unwrap());
    }
    #[test]
    #[ignore = "requires Z30 and configured local Greycard runtime"]
    fn greycard_real_view_export() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/DSC_4356.NEF");
        let digest = decode::file_digest(&path).unwrap();
        let registry = Registry::default();
        let e = Edits {
            ai_denoise: 50,
            ai_model: 1,
            ..Default::default()
        };
        let selection = registry.select(Mode::Independent, &path, &e).unwrap();
        assert_eq!(selection.source.provider, "Greycard AI");
        let first = selection
            .prepare_for_view(&path, Quality::Full)
            .unwrap()
            .render(&e)
            .unwrap();
        let second = selection
            .prepare(&path, Quality::Full)
            .unwrap()
            .render(&e)
            .unwrap();
        assert_eq!(first.as_raw(), second.as_raw());
        let plain = registry
            .select(Mode::Independent, &path, &Edits::default())
            .unwrap()
            .prepare(&path, Quality::Full)
            .unwrap()
            .render(&Edits::default())
            .unwrap();
        assert_ne!(first.as_raw(), plain.as_raw());
        assert_eq!(digest, decode::file_digest(&path).unwrap());
    }
    #[test]
    #[ignore = "requires local Nikon RAW sample"]
    fn raw_noise_view_export() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/DSC_4301.NEF");
        let e = Edits {
            raw_denoise: 60,
            ..Default::default()
        };
        let engine = Registry::default();
        let load = |edit: &Edits, quality| {
            engine
                .select(Mode::Independent, &path, edit)
                .unwrap()
                .prepare_for_view(&path, quality)
                .unwrap()
        };
        let plain = load(&Edits::default(), Quality::Full);
        let filtered = engine
            .select(Mode::Independent, &path, &e)
            .unwrap()
            .prepare(&path, Quality::Full)
            .unwrap();
        assert!(filtered.render(&Edits::default()).is_err());
        let a = plain.render(&Edits::default()).unwrap();
        let b = filtered.render(&e).unwrap();
        assert_eq!(a.dimensions(), b.dimensions());
        assert_ne!(a.as_raw(), b.as_raw());
        drop((a, b, plain, filtered));
        let view = load(&e, Quality::Preview(1024));
        let export = engine
            .select(Mode::Auto, &path, &e)
            .unwrap()
            .prepare(&path, Quality::Preview(1024))
            .unwrap();
        assert_eq!(
            view.render(&e).unwrap().as_raw(),
            export.render(&e).unwrap().as_raw()
        );
    }
    struct TestAlternate {
        supported: bool,
        broken: bool,
    }
    struct Dummy;
    impl Prepared for Dummy {
        fn description(&self) -> &str {
            "test-only"
        }
        fn render(&self, _: &Edits) -> Result<Rgb16> {
            Ok(Rgb16::from_pixel(1, 1, image::Rgb([2, 3, 4])))
        }
    }
    impl Provider for TestAlternate {
        fn id(&self) -> &'static str {
            "test-only"
        }
        fn supports(&self, _: &Path, _: &Edits) -> bool {
            self.supported
        }
        fn prepare(&self, _: &Path, _: Quality) -> Result<Box<dyn Prepared>> {
            if self.broken {
                Err("deliberate error".into())
            } else {
                Ok(Box::new(Dummy))
            }
        }
    }
    #[test]
    fn no_alternate_and_strict() {
        let r = Registry::default();
        let p = Path::new("test.NEF");
        let e = Edits::default();
        assert_eq!(r.alternate_id(), None);
        assert!(
            r.select(Mode::Independent, p, &e)
                .unwrap()
                .source
                .fallback
                .is_none()
        );
        let a = r.select(Mode::Auto, p, &e).unwrap();
        assert_eq!(a.source.provider, "rust");
        assert!(a.source.fallback.is_some());
        assert!(r.select(Mode::AlternateRequired, p, &e).is_err());
        assert!(
            r.select(Mode::Independent, Path::new("test.jpg"), &e)
                .is_err()
        );
    }
    #[test]
    fn explicit_sensor_operation_in_auto_is_not_an_engine_failure() {
        let registry = Registry::with_alternate(Arc::new(TestAlternate {
            supported: true,
            broken: false,
        }))
        .unwrap();
        let path = Path::new("test.NEF");
        let ai = Edits {
            ai_denoise: 50,
            ai_model: 1,
            ..Default::default()
        };
        let source = registry.select(Mode::Auto, path, &ai).unwrap().source;
        assert_eq!(source.provider, "Greycard AI");
        assert!(source.fallback.is_none());
        assert!(registry.select(Mode::AlternateRequired, path, &ai).is_err());
        let native = Edits {
            native_picture: 3,
            ..ai
        };
        assert!(
            registry
                .select(Mode::Auto, path, &native)
                .unwrap()
                .source
                .fallback
                .unwrap()
                .contains("approximated")
        );
    }
    #[test]
    fn alternate_is_selected_but_failure_is_not_hidden() {
        let p = Path::new("test.NEF");
        let e = Edits::default();
        let r = Registry::with_alternate(Arc::new(TestAlternate {
            supported: true,
            broken: false,
        }))
        .unwrap();
        let a = r.select(Mode::Auto, p, &e).unwrap();
        assert_eq!(a.source.provider, "test-only");
        assert_eq!(
            a.prepare(p, Quality::Full).unwrap().render(&e).unwrap()[(0, 0)].0,
            [2, 3, 4]
        );
        let r = Registry::with_alternate(Arc::new(TestAlternate {
            supported: false,
            broken: false,
        }))
        .unwrap();
        assert_eq!(r.select(Mode::Auto, p, &e).unwrap().source.provider, "rust");
        assert!(r.select(Mode::AlternateRequired, p, &e).is_err());
        let r = Registry::with_alternate(Arc::new(TestAlternate {
            supported: true,
            broken: true,
        }))
        .unwrap();
        assert!(
            r.select(Mode::Auto, p, &e)
                .unwrap()
                .prepare(p, Quality::Full)
                .is_err()
        );
    }
}
