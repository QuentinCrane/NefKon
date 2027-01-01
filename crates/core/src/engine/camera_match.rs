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
        self.resolve_inner(path, None).0
    }
    pub(super) fn resolve_preview(
        &self,
        path: &Path,
        edge: u32,
    ) -> (
        Option<CameraFit>,
        Option<crate::calibration::CalibrationPreview>,
    ) {
        self.resolve_inner(path, Some(edge))
    }
    fn resolve_inner(
        &self,
        path: &Path,
        edge: Option<u32>,
    ) -> (
        Option<CameraFit>,
        Option<crate::calibration::CalibrationPreview>,
    ) {
        let Ok(hash) = decode::file_digest(path) else {
            return (None, None);
        };
        if let Ok(mut cache) = self.0.lock()
            && let Some(i) = cache.iter().position(|(key, _)| *key == hash)
            && let Some(entry) = cache.remove(i)
        {
            let fit = entry.1;
            cache.push_front(entry);
            return (fit, None);
        }
        // Do not hold a shared cache lock during RAW decode. Both the
        // measurement and its optional sampled frame share the same exact
        // pre/post file digest verification.
        let result =
            std::panic::catch_unwind(|| crate::calibration::estimate_with_preview(path, edge))
                .ok()
                .and_then(Result::ok);
        let (fit, preview) = match result {
            Some((m, preview)) => {
                let f = m.fit;
                ((f.tone && f.valid()).then_some(f), preview)
            }
            None => (None, None),
        };
        if decode::file_digest(path).ok().as_ref() != Some(&hash) {
            return (None, None);
        }
        if let Ok(mut cache) = self.0.lock() {
            cache.retain(|(key, _)| key != &hash);
            cache.push_front((hash, fit));
            cache.truncate(32);
        }
        (fit, preview)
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
    fn render_mask_preview(
        &self,
        edit: &Edits,
        layer: Option<usize>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<Rgb16>> {
        self.data
            .render_mask_preview(&with_baseline(edit, self.fit), layer, cancelled)
    }
    fn render_with_assets(
        &self,
        edit: &Edits,
        assets: &crate::mask_assets::MaskAssets,
    ) -> Result<Rgb16> {
        self.data
            .render_with_assets(&with_baseline(edit, self.fit), assets)
    }
    fn render_with_progress_and_assets(
        &self,
        edit: &Edits,
        report: &render::Reporter<'_>,
        assets: &crate::mask_assets::MaskAssets,
    ) -> Result<Rgb16> {
        self.data
            .render_with_progress_and_assets(&with_baseline(edit, self.fit), report, assets)
    }
    fn render_mask_preview_with_assets(
        &self,
        edit: &Edits,
        layer: Option<usize>,
        assets: &crate::mask_assets::MaskAssets,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<Rgb16>> {
        self.data.render_mask_preview_with_assets(
            &with_baseline(edit, self.fit),
            layer,
            assets,
            cancelled,
        )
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
    #[ignore = "one pre/post cold RAW process; host sampler measures peak working set"]
    fn camera_match_single_process_profile() {
        use sha2::{Digest, Sha256};
        let path = std::path::PathBuf::from(std::env::var_os("NEFKON_BENCH_NEF").unwrap());
        let kind = std::env::var("NEFKON_CAMERA_MATCH_PROFILE").unwrap();
        let edge = std::env::var("NEFKON_CAMERA_MATCH_EDGE")
            .unwrap_or("2048".into())
            .parse()
            .unwrap();
        let q = Quality::Preview(edge);
        let registry = Registry::default();
        let edit = Edits::default();
        let chosen = registry.select(Mode::CameraMatched, &path, &edit).unwrap();
        let now = std::time::Instant::now();
        let p = if kind == "old" {
            let fit = registry.camera_match.resolve(&path);
            MatchedPrepared::wrap(chosen.prepare_for_view_plain(&path, q).unwrap(), Some(fit))
        } else {
            chosen.prepare_for_view(&path, q).unwrap()
        };
        let preparation = now.elapsed().as_micros();
        let rgb = p.render(&edit).unwrap();
        let mut sha = Sha256::new();
        for v in rgb.as_raw() {
            sha.update(v.to_le_bytes());
        }
        eprintln!(
            "camera_profile {kind} edge={edge} prepare_us={preparation} pixels_sha={:x}",
            sha.finalize()
        );
    }

    #[test]
    #[ignore = "local Z30 RAW samples and cold camera match benchmark"]
    fn cold_camera_match_reuses_exact_preview_and_fits() {
        use std::time::Instant;
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
        let mut files = std::fs::read_dir(root)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("nef") || e.eq_ignore_ascii_case("nrw"))
            })
            .collect::<Vec<_>>();
        files.sort();
        assert!(!files.is_empty());
        let edit = Edits::default();
        let mut old_ms = Vec::new();
        let mut new_ms = Vec::new();
        for (i, path) in files.iter().enumerate() {
            for edge in [1280, 2048] {
                let q = Quality::Preview(edge);
                let mut values = [None, None];
                let mut micros = [0, 0];
                for j in 0..2 {
                    let pass = (i + j) % 2;
                    let registry = Registry::default();
                    let chosen = registry.select(Mode::CameraMatched, path, &edit).unwrap();
                    let start = Instant::now();
                    let ready = if pass == 0 {
                        let fit = registry.camera_match.resolve(path);
                        MatchedPrepared::wrap(
                            chosen.prepare_for_view_plain(path, q).unwrap(),
                            Some(fit),
                        )
                    } else {
                        chosen.prepare_for_view(path, q).unwrap()
                    };
                    micros[pass] = start.elapsed().as_micros();
                    values[pass] = Some(ready);
                }
                let [Some(old), Some(new)] = values else {
                    unreachable!()
                };
                assert_eq!(old.description(), new.description(), "{path:?}");
                assert_eq!(old.source_dimensions(), new.source_dimensions(), "{path:?}");
                for e in [
                    edit,
                    Edits {
                        ev: 0.7,
                        warmth: 0.15,
                        shadows: 0.2,
                        ..edit
                    },
                ] {
                    assert_eq!(old.resolved_edits(&e), new.resolved_edits(&e), "{path:?}");
                    assert_eq!(
                        old.render(&e).unwrap(),
                        new.render(&e).unwrap(),
                        "{path:?} edge={edge}"
                    );
                }
                eprintln!(
                    "sample={} edge={edge} old={}us new={}us exact",
                    path.file_name().unwrap().to_string_lossy(),
                    micros[0],
                    micros[1]
                );
                old_ms.push(micros[0]);
                new_ms.push(micros[1]);
            }
        }
        old_ms.sort_unstable();
        new_ms.sort_unstable();
        let median = |v: &[u128]| (v[(v.len() - 1) / 2] + v[v.len() / 2]) / 2;
        eprintln!(
            "cold camera match count={} old_median={}us new_median={}us exact",
            old_ms.len(),
            median(&old_ms),
            median(&new_ms)
        );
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
