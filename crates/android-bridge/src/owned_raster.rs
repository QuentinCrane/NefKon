//! Full raster consumers own the decoded frame. Keep cached-preview ownership
//! separate; avoid cloning full JPEG/TIFF frames that will never be reused.
use image::DynamicImage;
use nefkon_core::{Result, Rgb16, catalog::Edits, mask_assets::MaskAssets, render};

pub(super) fn full(img: DynamicImage, edit: &Edits, assets: &MaskAssets) -> Result<Rgb16> {
    Ok(render::adjust_rgb_with_assets(img, edit, assets)?.into_rgb16())
}

fn rect(w: u32, h: u32, arg: i32) -> (u32, u32, u32, u32) {
    let x = ((arg as u32 >> 16) as f32 / 10000.0 * w as f32) as u32;
    let y = ((arg as u32 & 65535) as f32 / 10000.0 * h as f32) as u32;
    (
        x.saturating_sub(640).min(w.saturating_sub(1280)),
        y.saturating_sub(640).min(h.saturating_sub(1280)),
        w.min(1280),
        h.min(1280),
    )
}
pub(super) fn crop_detail(img: Rgb16, arg: i32) -> Rgb16 {
    let (x, y, w, h) = rect(img.width(), img.height(), arg);
    image::imageops::crop_imm(&img, x, y, w, h).to_image()
}

/// A neutral sRGB 8/16-bit frame can crop first: conversion of each pixel is
/// independent of neighbors and the old core returns the unmodified raster.
/// Other color formats or actual edits use the existing full owned renderer.
pub(super) fn detail(
    img: DynamicImage,
    edit: &Edits,
    assets: &MaskAssets,
    arg: i32,
    cancelled: &dyn Fn() -> bool,
) -> Result<Rgb16> {
    if cancelled() {
        return Err("render cancelled".into());
    }
    edit.validate()?;
    let neutral = edit.independent_effective().appearance() == Edits::default();
    let (x, y, w, h) = rect(img.width(), img.height(), arg);
    let result = if neutral && img.color_space() == image::metadata::Cicp::SRGB {
        match img {
            DynamicImage::ImageRgb8(source) => {
                let r = image::imageops::crop_imm(&source, x, y, w, h).to_image();
                DynamicImage::ImageRgb8(r).into_rgb16()
            }
            DynamicImage::ImageRgb16(source) => {
                image::imageops::crop_imm(&source, x, y, w, h).to_image()
            }
            other => crop_detail(full(other, edit, assets)?, arg),
        }
    } else {
        crop_detail(full(img, edit, assets)?, arg)
    };
    if cancelled() {
        return Err("render cancelled".into());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{
        ImageBuffer, Luma, Rgb, Rgba,
        metadata::{Cicp, CicpColorPrimaries},
    };
    use std::cell::Cell;
    fn source8(w: u32, h: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(ImageBuffer::from_fn(w, h, |x, y| {
            Rgb([(x * 17 + y * 3) as u8, (y * 9 + x * 2) as u8, (x ^ y) as u8])
        }))
    }
    fn baseline(img: &DynamicImage, e: &Edits, arg: i32) -> Rgb16 {
        let full = render::adjust_rgb_with_assets(img.clone(), e, &MaskAssets::default())
            .unwrap()
            .into_rgb16();
        crop_detail(full, arg)
    }
    fn exact(a: &Rgb16, b: &Rgb16) {
        assert_eq!(a.dimensions(), b.dimensions());
        assert_eq!(a.color_space(), b.color_space());
        assert_eq!(a.as_raw(), b.as_raw());
    }
    #[test]
    fn neutral_crop_is_exact_on_centers_edges_and_small_images() {
        for dims in [(1301, 731), (535, 1323), (1, 1), (33, 21)] {
            let rgb8 = source8(dims.0, dims.1);
            let rgb16 = DynamicImage::ImageRgb16(rgb8.to_rgb16());
            for img in [rgb8, rgb16] {
                for arg in [0, (5000 << 16) | 5000, (10000 << 16) | 10000, -1] {
                    let e = Edits::default();
                    let expected = baseline(&img, &e, arg);
                    exact(
                        &detail(img.clone(), &e, &MaskAssets::default(), arg, &|| false).unwrap(),
                        &expected,
                    );
                }
            }
        }
    }
    #[test]
    fn actual_edits_and_nonsrgb_fall_back_without_changing_pixels() {
        let mut non_srgb = source8(183, 261);
        let mut profile = Cicp::SRGB;
        profile.primaries = CicpColorPrimaries::Rgb2020;
        non_srgb.set_color_space(profile).unwrap();
        assert_ne!(non_srgb.color_space(), Cicp::SRGB);
        let rgba = DynamicImage::ImageRgba8(ImageBuffer::from_fn(189, 293, |x, y| {
            Rgba([(x * 17) as u8, (y * 13) as u8, 17, (x + y) as u8])
        }));
        let luma = DynamicImage::ImageLuma8(ImageBuffer::from_fn(271, 194, |x, y| {
            Luma([(x * 5 + y * 3) as u8])
        }));
        let mut local = Edits {
            ev: 0.24,
            contrast: 0.17,
            warmth: -0.12,
            turns: 1,
            ..Default::default()
        };
        let layer = local.masks.add_layer().unwrap();
        local.masks.layers[layer].adjustments.ev = 0.5;
        local
            .masks
            .push_stroke(
                layer,
                nefkon_core::masks::MaskOp::Add,
                &[[3000, 10000], [30000, 33000], [61000, 55000]],
                0.11,
                0.4,
                0.8,
            )
            .unwrap();
        let edits = [
            Edits::default(),
            local,
            Edits {
                monochrome: true,
                ev: 0.1,
                ..Default::default()
            },
            Edits {
                bypass: true,
                ev: 0.8,
                ..Default::default()
            },
        ];
        for img in [source8(299, 163), non_srgb, rgba, luma] {
            for e in &edits {
                let assets = MaskAssets::default();
                let expected = render::adjust_rgb_with_assets(img.clone(), e, &assets)
                    .unwrap()
                    .into_rgb16();
                exact(&full(img.clone(), e, &assets).unwrap(), &expected);
                let arg = (8300 << 16) | 1200;
                exact(
                    &detail(img.clone(), e, &assets, arg, &|| false).unwrap(),
                    &crop_detail(expected, arg),
                );
            }
        }
    }
    #[test]
    fn pre_post_cancellation_and_invalid_record_fail_closed() {
        let img = source8(102, 99);
        let e = Edits::default();
        let assets = MaskAssets::default();
        assert!(detail(img.clone(), &e, &assets, 0, &|| true).is_err());
        let checks = Cell::new(0);
        assert!(
            detail(img.clone(), &e, &assets, 0, &|| {
                checks.set(checks.get() + 1);
                checks.get() > 1
            })
            .is_err()
        );
        let invalid = Edits {
            ev: f32::NAN,
            bypass: true,
            ..Default::default()
        };
        assert!(detail(img.clone(), &invalid, &assets, 0, &|| false).is_err());
        assert!(full(img, &invalid, &assets).is_err());
    }
}
