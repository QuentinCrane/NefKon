//! Render-engine boundary. All providers must return display-ready, encoded RGB16 sRGB.
//! An optional native adapter must be registered explicitly by its authorized host;
//! this crate has no discovery, SDK bindings, or Nikon code.
use crate::{Result, Rgb16, catalog::Edits, decode, render};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Mode {
    #[default]
    Independent,
    /// Prefer a registered optional provider; fall back only if absent or unsupported.
    Auto,
    /// Never silently use the independent engine.
    AlternateRequired,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Preview(u32),
    Full,
}
pub trait Prepared: Send {
    /// Full effective RAW raster before orientation, user edits or preview resizing.
    fn source_dimensions(&self) -> Option<[u32; 2]> {
        None
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn display_input(&self, _: &Edits) -> Option<render::DisplayInput<'_>> {
        None
    }
    fn description(&self) -> &str;
    fn render(&self, edits: &Edits) -> Result<Rgb16>;
    fn render_with_progress(&self, edits: &Edits, _report: &render::Reporter<'_>) -> Result<Rgb16> {
        self.render(edits)
    }
}
pub trait Provider: Send + Sync + std::panic::RefUnwindSafe {
    fn id(&self) -> &'static str;
    /// Manual-only providers must not change existing automatic export queues.
    fn automatic(&self) -> bool {
        true
    }
    /// A provider must return false for an unsupported format or adjustment;
    /// a failure preparing/rendering supported data is an error, not a fallback.
    fn supports(&self, path: &Path, edits: &Edits) -> bool;
    fn prepare(&self, path: &Path, quality: Quality) -> Result<Box<dyn Prepared>>;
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
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn display_input(&self, e: &Edits) -> Option<render::DisplayInput<'_>> {
        self.rgb.display_input(e)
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
impl RustPrepared {
    fn load(
        p: &Path,
        q: Quality,
        raw_denoise: u8,
        ai_denoise: u8,
        ai_model: u8,
        ai_detail: u8,
    ) -> Result<Self> {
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
            render::develop_ai(raw, ai_denoise, ai_model, ai_detail, edge)?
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
    provider: &'a dyn Provider,
    native: Option<&'a NativeSlot>,
}
impl Selection<'_> {
    pub fn prepare(&self, p: &Path, q: Quality) -> Result<Box<dyn Prepared>> {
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
        self.provider.prepare(p, q)
    }

    pub fn prepare_for_view(&self, p: &Path, q: Quality) -> Result<Box<dyn Prepared>> {
        if self.raw_denoise > 0 || self.ai_denoise > 0 {
            return self.prepare(p, q);
        }
        let Some(slot) = self.native.filter(|_| q == Quality::Full) else {
            return self.provider.prepare(p, q);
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
    native: Arc<NativeSlot>,
}
impl Default for Registry {
    fn default() -> Self {
        Self {
            primary: Arc::new(Independent),
            alternate: None,
            native: Arc::default(),
        }
    }
}
impl Registry {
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
    pub fn select(&self, mode: Mode, p: &Path, e: &Edits) -> Result<Selection<'_>> {
        e.validate()?;
        let mut fallback = None;
        if mode != Mode::Independent {
            match &self.alternate {
                Some(alt)
                    if (mode == Mode::AlternateRequired || alt.automatic())
                        && e.effective().raw_denoise == 0
                        && e.effective().ai_denoise == 0
                        && alt.supports(p, e) =>
                {
                    return Ok(Selection {
                        source: Source {
                            provider: alt.id(),
                            fallback: None,
                        },
                        provider: alt.as_ref(),
                        raw_denoise: 0,
                        ai_denoise: 0,
                        ai_model: 0,
                        ai_detail: 0,
                        native: None,
                    });
                }
                Some(alt) if mode == Mode::Auto && !alt.automatic() => {
                    fallback = Some("manual provider only")
                }
                Some(_) => fallback = Some("alternate does not support this input or edit"),
                None => fallback = Some("no alternate provider registered"),
            }
            if mode == Mode::AlternateRequired {
                return Err(fallback.unwrap_or("alternate unavailable").into());
            }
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
            raw_denoise: e.effective().raw_denoise,
            ai_denoise: e.effective().ai_denoise,
            ai_model: e.effective().ai_model,
            ai_detail: e.effective().ai_detail,
            native: Some(&self.native),
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
