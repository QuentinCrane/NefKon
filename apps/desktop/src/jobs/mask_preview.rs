//! Preview-only mask coverage produced by the actual pre-mask renderer.
//! Never modify Frame.image, its histogram, saved recipe, or export.
use eframe::egui::{Color32, ColorImage};
use nefkon_core::{Result, Rgb16};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaskOverlayRequest {
    pub layer: usize,
    pub sample_base: bool,
}
#[derive(Clone, Debug)]
pub struct MaskPreview {
    pub layer: usize,
    pub overlay: Arc<ColorImage>,
    pub sample_base: Option<Arc<ColorImage>>,
}
const MAX_OVERLAY_EDGE: u32 = 768;
const MAX_SAMPLE_EDGE: u32 = 1024;

fn fit(img: &Rgb16, edge: u32) -> Option<[usize; 2]> {
    let side = img.width().max(img.height());
    if side <= edge {
        return None;
    }
    let ratio = f64::from(edge) / f64::from(side);
    Some([img.width(), img.height()].map(|d| ((f64::from(d) * ratio).round() as usize).max(1)))
}
fn overlay(img: &Rgb16) -> ColorImage {
    let thumbnail = fit(img, MAX_OVERLAY_EDGE)
        .map(|[w, h]| image::imageops::thumbnail(img, w as u32, h as u32));
    let img = thumbnail.as_ref().unwrap_or(img);
    let size = [img.width() as usize, img.height() as usize];
    let pixels = img
        .pixels()
        .map(|p| {
            let a = ((u32::from(p.0[0]) * 128 + 32767) / 65535) as u8;
            Color32::from_rgba_unmultiplied(255, 50, 75, a)
        })
        .collect();
    ColorImage::new(size, pixels)
}
fn sample(base: &Rgb16) -> Arc<ColorImage> {
    let size = [base.width() as usize, base.height() as usize];
    let small = if let Some([w, h]) = fit(base, MAX_SAMPLE_EDGE) {
        if let Some(image) =
            super::mac_raster::box_sample(base.as_raw(), size, [w, h], |value, _| value)
        {
            return Arc::new(image);
        }
        image::imageops::thumbnail(base, w as u32, h as u32)
    } else {
        base.clone()
    };
    Arc::new(super::to_color(&image::DynamicImage::ImageRgb16(small)))
}
fn capture(
    request: MaskOverlayRequest,
    cancelled: &dyn Fn() -> bool,
    render: impl FnOnce(nefkon_core::render::MaskView<'_>) -> Option<Result<Rgb16>>,
) -> Option<Result<(Rgb16, Option<MaskPreview>)>> {
    let mut preview = None;
    let mut emit = |layer: Option<usize>, img: &Rgb16| {
        if cancelled() {
            return;
        }
        if let Some(layer) = layer {
            preview = Some(MaskPreview {
                layer,
                overlay: Arc::new(overlay(img)),
                sample_base: None,
            });
        } else if let Some(mask) = &mut preview {
            mask.sample_base = Some(sample(img));
        }
    };
    let view = nefkon_core::render::MaskView {
        layer: request.layer,
        sample_base: request.sample_base,
        overlay_edge: MAX_OVERLAY_EDGE,
        emit: &mut emit,
        cancelled,
    };
    Some(render(view)?.map(|img| (img, preview)))
}

pub(super) fn combined(
    request: MaskOverlayRequest,
    data: &dyn nefkon_core::engine::Prepared,
    edit: &nefkon_core::catalog::Edits,
    assets: &nefkon_core::mask_assets::MaskAssets,
    cancelled: &dyn Fn() -> bool,
) -> Option<Result<(Rgb16, Option<MaskPreview>)>> {
    let result = capture(request, cancelled, |view| {
        data.render_with_mask_view(edit, assets, view)
    })?;
    // A failed verification may have selected Rust after the SDK emitted a plane.
    Some(result.map(|(img, preview)| {
        let preview = if data.actual_source().is_some_and(|s| s.fallback.is_some()) {
            None
        } else {
            preview
        };
        (img, preview)
    }))
}

/// Owned raster analog of the RAW combined view. The caller retains the
/// neutral and LUT-only fast paths, so display precision and geometry agree
/// with the ordinary adjusted frame.
pub(super) fn combined_raster(
    request: MaskOverlayRequest,
    rgb: image::DynamicImage,
    edit: &nefkon_core::catalog::Edits,
    assets: &nefkon_core::mask_assets::MaskAssets,
    cancelled: &dyn Fn() -> bool,
) -> Result<(Rgb16, Option<MaskPreview>)> {
    capture(request, cancelled, |view| {
        Some(nefkon_core::render::adjust_rgb_mask_view(
            rgb.into_rgb16(),
            edit,
            assets,
            view,
        ))
    })
    .ok_or("combined raster view unavailable")?
}

pub(super) fn build(
    request: MaskOverlayRequest,
    mut render: impl FnMut(Option<usize>) -> Result<Option<Rgb16>>,
) -> Result<Option<MaskPreview>> {
    let Some(alpha) = render(Some(request.layer))? else {
        return Ok(None);
    };
    let overlay = Arc::new(overlay(&alpha));
    drop(alpha);
    let sample_base = if request.sample_base {
        render(None)?.as_ref().map(sample)
    } else {
        None
    };
    Ok(Some(MaskPreview {
        layer: request.layer,
        overlay,
        sample_base,
    }))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_grayscale_coverage_is_preview_only() {
        let base = Rgb16::from_pixel(3, 1, image::Rgb([32000, 28000, 10000]));
        let alpha = Rgb16::from_fn(3, 1, |x, _| {
            image::Rgb([[0u16, 32768, 65535][x as usize]; 3])
        });
        let mut calls = Vec::new();
        let result = build(
            MaskOverlayRequest {
                layer: 2,
                sample_base: true,
            },
            |layer| {
                calls.push(layer);
                Ok(Some(if layer.is_some() {
                    alpha.clone()
                } else {
                    base.clone()
                }))
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(result.layer, 2);
        assert_eq!(calls, [Some(2), None]);
        assert_eq!(
            result
                .overlay
                .pixels
                .iter()
                .map(|p| p.a())
                .collect::<Vec<_>>(),
            [0, 64, 128]
        );
        let original = image::DynamicImage::ImageRgb16(base).into_rgb8();
        assert_eq!(
            result.sample_base.unwrap().as_ref(),
            &ColorImage::from_rgb([3, 1], original.as_raw())
        );
    }
    #[test]
    fn fused_sample_matches_original_thumbnail() {
        for (w, h) in [(1831, 1207), (114, 1333), (147, 93)] {
            let base = Rgb16::from_fn(w, h, |x, y| {
                image::Rgb([
                    (x * 311 + y * 91) as u16,
                    (x * y * 13) as u16,
                    (x + y * 155) as u16,
                ])
            });
            let result = sample(&base);
            let mut reference = image::DynamicImage::ImageRgb16(base);
            if w.max(h) > MAX_SAMPLE_EDGE {
                reference = reference.thumbnail(MAX_SAMPLE_EDGE, MAX_SAMPLE_EDGE);
            }
            assert!(
                result.as_ref()
                    == &ColorImage::from_rgb(
                        [reference.width() as usize, reference.height() as usize],
                        reference.into_rgb8().as_raw()
                    )
            );
        }
    }

    #[test]
    fn combined_raster_matches_independent_planes_for_both_precisions() {
        use nefkon_core::{
            catalog::Edits,
            mask_assets::MaskAssets,
            masks::{MaskOp, MaskShape},
            render,
        };
        let assets = MaskAssets::default();
        let mut edit = Edits {
            ev: 0.35,
            warmth: -0.2,
            ..Default::default()
        };
        let layer = edit.masks.add_layer().unwrap();
        edit.masks
            .push_component(
                layer,
                MaskOp::Add,
                MaskShape::Linear {
                    start: [0.12, 0.24],
                    end: [0.7, 0.8],
                },
            )
            .unwrap();
        edit.masks
            .push_component(
                layer,
                MaskOp::Subtract,
                MaskShape::Color {
                    target: [0.6, 0.25, 0.3],
                    tolerance: 0.21,
                    feather: 0.35,
                },
            )
            .unwrap();
        edit.masks.layers[layer].adjustments.ev = 0.85;
        let rotated = Edits {
            turns: 1,
            crop: [0.13, 0.1, 0., 0.2],
            ..edit
        };
        let rgb = Rgb16::from_fn(1103, 821, |x, y| {
            image::Rgb([
                (x * 911 + y * 397) as u16,
                (x * y * 83) as u16,
                ((x + y) * 251) as u16,
            ])
        });
        let rgb8 = image::DynamicImage::ImageRgb16(rgb.clone()).into_rgb8();
        for input in [
            image::DynamicImage::ImageRgb16(rgb),
            image::DynamicImage::ImageRgb8(rgb8),
        ] {
            for (edit, sample_base) in [(edit, true), (rotated, true), (edit, false)] {
                let request = MaskOverlayRequest { layer, sample_base };
                let expected = render::adjust_rgb_with_assets(input.clone(), &edit, &assets)
                    .unwrap()
                    .into_rgb16();
                let old = build(request, |which| {
                    match which {
                        Some(index) => render::adjust_rgb_mask_preview_with_assets(
                            input.clone(),
                            &edit,
                            index,
                            &assets,
                        ),
                        None => render::adjust_rgb_mask_base_preview_with_assets(
                            input.clone(),
                            &edit,
                            &assets,
                        ),
                    }
                    .map(Some)
                })
                .unwrap()
                .unwrap();
                let (image, planes) =
                    combined_raster(request, input.clone(), &edit, &assets, &|| false).unwrap();
                let Some(planes) = planes else {
                    panic!("missing mask planes")
                };
                assert!(image == expected);
                assert_eq!(planes.layer, old.layer);
                assert_eq!(planes.overlay, old.overlay);
                assert_eq!(planes.sample_base, old.sample_base);
            }
            assert!(
                combined_raster(
                    MaskOverlayRequest {
                        layer,
                        sample_base: true
                    },
                    input,
                    &edit,
                    &assets,
                    &|| true
                )
                .is_err()
            );
        }
    }

    #[test]
    fn missing_provider_alpha_does_not_invent_overlay() {
        assert!(
            build(
                MaskOverlayRequest {
                    layer: 0,
                    sample_base: true
                },
                |_| Ok(None)
            )
            .unwrap()
            .is_none()
        );
    }
}
