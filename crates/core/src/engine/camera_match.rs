//! Independent as-shot appearance, inferred exclusively from the same user-owned RAW.
//! No Nikon libraries, executable code, reference TIFFs, or vendor LUTs are loaded.
use super::Prepared;
use crate::{Result, Rgb16, calibration::CameraFit, catalog::Edits, decode, render};
use std::{collections::VecDeque, path::Path, sync::Mutex};

type Entry = (String, Option<CameraFit>);
#[derive(Default)]
pub(super) struct CameraMatchCache(Mutex<VecDeque<Entry>>);

impl CameraMatchCache {
    pub(super) fn resolve(&self, path: &Path) -> Option<CameraFit> {
        let hash = decode::file_digest(path).ok()?;
        if let Ok(mut cache) = self.0.lock() {
            if let Some(i) = cache.iter().position(|(key, _)| *key == hash) {
                let entry = cache.remove(i)?;
                let fit = entry.1;
                cache.push_front(entry);
                return fit;
            }
        }
        // Do not hold a shared cache lock during RAW decode. An obsolete view may
        // finish measurement, but cannot publish a result from changing file bytes.
        let fit = std::panic::catch_unwind(|| crate::calibration::estimate(path))
            .ok()
            .and_then(Result::ok)
            .and_then(|m| {
                let f = m.fit;
                // A validated per-shot radial estimate matches the camera's image
                // composition. The view receives the exact effective geometry;
                // inferred transforms never enter the user's stored edit record.
                (f.tone && f.valid()).then_some(f)
            });
        if decode::file_digest(path).ok().as_ref() != Some(&hash) {
            return None;
        }
        if let Ok(mut cache) = self.0.lock() {
            cache.retain(|(key, _)| key != &hash);
            cache.push_front((hash, fit));
            cache.truncate(32);
        }
        fit
    }
}

pub(super) struct MatchedPrepared {
    data: Box<dyn Prepared>,
    fit: Option<CameraFit>,
    description: String,
}

fn with_baseline(edit: &Edits, fit: Option<CameraFit>) -> Edits {
    // The inferred camera baseline is not a user's adjustment. Global bypass
    // means show the factory-like starting point with all user edits removed.
    // Independent mode remains available to view the uncalibrated RAW.
    let mut resolved = if edit.bypass { edit.effective() } else { *edit };
    if resolved.camera_fit.is_none() {
        resolved.camera_fit = fit.map(|mut f| {
            // Do not compound estimated camera chroma smoothing with explicit AI.
            if edit.effective().ai_denoise > 0 {
                f.chroma = None;
            }
            f
        });
    }
    resolved
}

impl MatchedPrepared {
    pub(super) fn wrap(
        data: Box<dyn Prepared>,
        fit: Option<Option<CameraFit>>,
    ) -> Box<dyn Prepared> {
        let Some(fit) = fit else { return data };
        let description = format!(
            "{} · {}",
            data.description(),
            if fit.is_some() {
                "机内色调基准"
            } else {
                "机内基准不可用 · 独立色调"
            },
        );
        Box::new(Self {
            data,
            fit,
            description,
        })
    }
}

impl Prepared for MatchedPrepared {
    fn resolved_edits(&self, edit: &Edits) -> Edits {
        self.data.resolved_edits(&with_baseline(edit, self.fit))
    }
    fn description(&self) -> &str {
        &self.description
    }
    fn source_dimensions(&self) -> Option<[u32; 2]> {
        self.data.source_dimensions()
    }
    fn estimate_awb(&self) -> Option<render::awb::AwbEstimate> {
        self.data.estimate_awb()
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn display_input(&self, edit: &Edits) -> Option<render::DisplayInput<'_>> {
        self.data.display_input(&with_baseline(edit, self.fit))
    }
    fn render_display_rgb8(
        &self,
        edit: &Edits,
        edge: u32,
    ) -> Option<(u32, u32, Vec<[u8; 3]>, [[u32; 256]; 3])> {
        self.data
            .render_display_rgb8(&with_baseline(edit, self.fit), edge)
    }
    fn render(&self, edit: &Edits) -> Result<Rgb16> {
        self.data.render(&with_baseline(edit, self.fit))
    }
    fn render_with_progress(&self, edit: &Edits, report: &render::Reporter<'_>) -> Result<Rgb16> {
        self.data
            .render_with_progress(&with_baseline(edit, self.fit), report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Mode, Quality, Registry};
    #[test]
    fn invalid_source_falls_back_without_caching_path_identity() {
        let f = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(f.path(), b"not a RAW").unwrap();
        let cache = CameraMatchCache::default();
        assert!(cache.resolve(f.path()).is_none());
        std::fs::write(f.path(), b"different bytes").unwrap();
        assert!(cache.resolve(f.path()).is_none());
        assert_eq!(cache.0.lock().unwrap().len(), 2);
    }
    #[test]
    #[ignore = "requires local untracked Z30 DSC_4405.NEF"]
    fn matched_default_matches_explicit_independent_color_baseline() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/DSC_4405.NEF");
        let registry = Registry::default();
        let edit = Edits::default();
        let fit = registry.camera_match.resolve(&path).expect("reliable fit");
        assert!(fit.tone && fit.valid());
        assert_eq!(
            with_baseline(
                &Edits {
                    ai_denoise: 50,
                    ..Default::default()
                },
                Some(fit)
            )
            .camera_fit
            .unwrap()
            .chroma,
            None
        );
        let matched = registry
            .select(Mode::CameraMatched, &path, &edit)
            .unwrap()
            .prepare(&path, Quality::Preview(512))
            .unwrap();
        let plain = registry
            .select(Mode::Independent, &path, &edit)
            .unwrap()
            .prepare(&path, Quality::Preview(512))
            .unwrap();
        for ev in [-1., 0., 1., 2.] {
            let e = Edits { ev, ..edit };
            let explicit = Edits {
                camera_fit: Some(fit),
                ..e
            };
            assert_eq!(
                matched.render(&e).unwrap(),
                plain.render(&explicit).unwrap()
            );
        }
        let bypass = Edits {
            bypass: true,
            ..edit
        };
        assert_eq!(
            matched.render(&bypass).unwrap(),
            matched.render(&edit).unwrap()
        );
        let mut disabled = fit;
        disabled.tone = false;
        let explicit = Edits {
            camera_fit: Some(disabled),
            ..edit
        };
        assert_eq!(
            matched.render(&explicit).unwrap(),
            plain.render(&explicit).unwrap()
        );
        assert_eq!(matched.resolved_edits(&edit).camera_fit, Some(fit));
        assert_eq!(matched.resolved_edits(&bypass).camera_fit, Some(fit));
        assert_eq!(matched.resolved_edits(&explicit).camera_fit, Some(disabled));
        let rgb = matched.render(&edit).unwrap();
        assert_ne!(rgb, plain.render(&edit).unwrap());
        assert!(crate::recipe::load(&path).is_ok());
    }
}
