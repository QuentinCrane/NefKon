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

fn limit(img: Rgb16, edge: u32) -> Rgb16 {
    if img.width().max(img.height()) <= edge {
        return img;
    }
    image::DynamicImage::ImageRgb16(img)
        .thumbnail(edge, edge)
        .into_rgb16()
}
fn overlay(img: Rgb16) -> ColorImage {
    let img = limit(img, MAX_OVERLAY_EDGE);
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
pub(super) fn build(
    request: MaskOverlayRequest,
    mut render: impl FnMut(Option<usize>) -> Result<Option<Rgb16>>,
) -> Result<Option<MaskPreview>> {
    let Some(alpha) = render(Some(request.layer))? else {
        return Ok(None);
    };
    let overlay = Arc::new(overlay(alpha));
    let sample_base = if request.sample_base {
        render(None)?.map(|base| {
            let base = limit(base, MAX_SAMPLE_EDGE);
            let size = [base.width() as usize, base.height() as usize];
            Arc::new(ColorImage::from_rgb(
                size,
                image::DynamicImage::ImageRgb16(base).into_rgb8().as_raw(),
            ))
        })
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
