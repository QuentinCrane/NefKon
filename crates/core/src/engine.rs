//! Render-engine boundary. All providers must return display-ready, encoded RGB16 sRGB.
//! An optional native adapter must be registered explicitly by its authorized host;
//! this crate has no discovery, SDK bindings, or Nikon code.
use crate::{Result, Rgb16, catalog::Edits, decode, render};
use std::{path::Path, sync::Arc};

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
    fn description(&self) -> &str;
    fn render(&self, edits: &Edits) -> Result<Rgb16>;
}
pub trait Provider: Send + Sync + std::panic::RefUnwindSafe {
    fn id(&self) -> &'static str;
    /// A provider must return false for an unsupported format or adjustment;
    /// a failure preparing/rendering supported data is an error, not a fallback.
    fn supports(&self, path: &Path, edits: &Edits) -> bool;
    fn prepare(&self, path: &Path, quality: Quality) -> Result<Box<dyn Prepared>>;
}
pub struct Independent;
struct RustPrepared {
    rgb: render::LinearRgb,
    info: String,
}
impl Prepared for RustPrepared {
    fn description(&self) -> &str {
        &self.info
    }
    fn render(&self, edits: &Edits) -> Result<Rgb16> {
        self.rgb.render_edits(edits)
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
        let raw = decode::sensor(p)?;
        let bits = decode::sensor_tags(p)
            .map(|(v, _)| format!("{v} bit"))
            .unwrap_or_default();
        let info = format!(
            "{}   {} × {}   {bits}",
            raw.clean_model, raw.width, raw.height
        );
        let mut rgb = render::develop(&raw)?;
        if let Quality::Preview(n) = q {
            rgb = rgb.preview(n);
        }
        Ok(Box::new(RustPrepared { rgb, info }))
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
    pub source: Source,
    provider: &'a dyn Provider,
}
impl Selection<'_> {
    pub fn prepare(&self, p: &Path, q: Quality) -> Result<Box<dyn Prepared>> {
        self.provider.prepare(p, q)
    }
}
#[derive(Clone)]
pub struct Registry {
    primary: Arc<dyn Provider>,
    alternate: Option<Arc<dyn Provider>>,
}
impl Default for Registry {
    fn default() -> Self {
        Self {
            primary: Arc::new(Independent),
            alternate: None,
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
                Some(alt) if alt.supports(p, e) => {
                    return Ok(Selection {
                        source: Source {
                            provider: alt.id(),
                            fallback: None,
                        },
                        provider: alt.as_ref(),
                    });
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
                provider: self.primary.id(),
                fallback,
            },
            provider: self.primary.as_ref(),
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
