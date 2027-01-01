//! Raster inputs and optional export destinations share an sRGB working space.
//! The output transform and the bytes to embed always come from the same read.
use crate::{Result, Rgb16};
use image::DynamicImage;
use moxcms::{
    ColorProfile, DataColorSpace, InPlaceTransformExecutor, Layout, ParsingOptions, ProfileClass,
    RenderingIntent, ToneReprCurve, TransformOptions,
};
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::Path, sync::Arc};

pub(crate) const LIMIT: usize = 4 * 1024 * 1024;

fn options() -> TransformOptions {
    TransformOptions {
        rendering_intent: RenderingIntent::RelativeColorimetric,
        allow_use_cicp_transfer: false,
        prefer_fixed_point: false,
        ..Default::default()
    }
}

fn matrix_profile(bytes: &[u8]) -> Result<ColorProfile> {
    if !(132..=LIMIT).contains(&bytes.len())
        || bytes[..4] != (bytes.len() as u32).to_be_bytes()
        || &bytes[36..40] != b"acsp"
        || !matches!(bytes[8], 2 | 4)
    {
        return Err("ICC 文件不完整或版本不支持".into());
    }
    // Bound the tag table independently of the payload. Proprietary tables
    // and alternate LUT paths must not override a matrix transform.
    let count = u32::from_be_bytes(bytes[128..132].try_into()?) as usize;
    if count > 256 || bytes.len() < 132 + count * 12 {
        return Err("ICC 标签表无效".into());
    }
    let mut tags = std::collections::HashSet::new();
    for tag in bytes[132..132 + count * 12].as_chunks::<12>().0 {
        let offset = u32::from_be_bytes(tag[4..8].try_into()?) as usize;
        let length = u32::from_be_bytes(tag[8..12].try_into()?) as usize;
        if !tags.insert(&tag[..4])
            || matches!(&tag[..3], b"A2B" | b"B2A" | b"D2B" | b"B2D")
            || offset < 132 + count * 12
            || length < 8
            || offset.saturating_add(length) > bytes.len()
        {
            return Err("ICC 标签无效或包含不支持的多维查找表".into());
        }
    }
    let profile = ColorProfile::new_from_slice_with_options(
        bytes,
        ParsingOptions {
            max_profile_size: LIMIT + 1,
            max_allowed_clut_size: 0,
            ..Default::default()
        },
    )?;
    if !matches!(
        profile.profile_class,
        ProfileClass::DisplayDevice | ProfileClass::ColorSpace
    ) || profile.pcs != DataColorSpace::Xyz
        || !profile.is_matrix_shaper()
        || profile
            .colorant_matrix()
            .determinant()
            .is_none_or(|v| v.abs() < 1e-8)
    {
        return Err("请选择矩阵与色调曲线型 RGB 配置文件".into());
    }
    for curve in [&profile.red_trc, &profile.green_trc, &profile.blue_trc] {
        let curve = curve.as_ref().ok_or("ICC 缺少色调曲线")?;
        if let ToneReprCurve::Lut(values) = curve
            && (!values.is_sorted() || (values.len() == 1 && values[0] == 0))
        {
            return Err("ICC 色调曲线不可逆".into());
        }
        let trc = curve.make_linear_evaluator()?;
        let mut last = trc.evaluate_value(0.);
        let first = last;
        for index in 1..=256 {
            let value = trc.evaluate_value(index as f32 / 256.);
            if !value.is_finite() || value < last {
                return Err("ICC 色调曲线无效".into());
            }
            last = value;
        }
        if !first.is_finite() || last <= first {
            return Err("ICC 色调曲线无效".into());
        }
    }
    Ok(profile)
}

/// Keep legacy interpretation for absent or unsupported embedded profiles.
/// Once a conversion starts, any failure must be reported, never silently
/// return a partially transformed image.
pub(crate) fn working_image(pixels: DynamicImage, icc: &[u8]) -> Result<(DynamicImage, bool)> {
    let Ok(source) = matrix_profile(icc) else {
        return Ok((pixels, false));
    };
    let alpha = pixels.color().has_alpha();
    let layout = if alpha { Layout::Rgba } else { Layout::Rgb };
    let transform =
        source.create_in_place_transform_16bit(layout, &ColorProfile::new_srgb(), options())?;
    let converted = if alpha {
        let mut rgba = pixels.into_rgba16();
        rgba.as_mut()
            .par_chunks_mut(4 * 16_384)
            .try_for_each(|v| transform.transform(v))?;
        DynamicImage::ImageRgba16(rgba)
    } else {
        let mut rgb = pixels.into_rgb16();
        rgb.as_mut()
            .par_chunks_mut(3 * 16_384)
            .try_for_each(|v| transform.transform(v))?;
        DynamicImage::ImageRgb16(rgb)
    };
    Ok((converted, true))
}

/// Built-in SDR output profiles, generated from moxcms standard RGB
/// matrices and transfer curves. They are not monitor calibration profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltinRgb {
    DisplayP3,
    AdobeRgb,
}

impl BuiltinRgb {
    pub fn target(self) -> Result<Target> {
        let mut profile = match self {
            Self::DisplayP3 => ColorProfile::new_display_p3(),
            Self::AdobeRgb => ColorProfile::new_adobe_rgb(),
        };
        // The ICC matrix/TRC is authoritative. Do not attach conflicting
        // video-range CICP metadata (moxcms 0.8.2 P3 defaults to SMPTE 431).
        profile.cicp = None;
        let mut bytes = profile.encode()?;
        // moxcms 0.8.2's writer inserts the current date independently of
        // the profile field. Freeze this synthetic profile creation date so
        // a saved queue can authenticate the same bytes in a new process.
        // The writer leaves the profile ID all-zero (ICC v4 unspecified ID).
        bytes[24..36].copy_from_slice(&[0x07, 0xeb, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0]);
        Target::parse(bytes)
    }
}

/// Built-in standard sRGB ICC profile bytes with a frozen creation timestamp so
/// cross-platform exports (including Android) embed deterministic sRGB ICC data.
pub fn srgb_icc() -> Result<Vec<u8>> {
    let mut profile = ColorProfile::new_srgb();
    profile.cicp = None;
    let mut bytes = profile.encode()?;
    bytes[24..36].copy_from_slice(&[0x07, 0xeb, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0]);
    let _ = matrix_profile(&bytes)?;
    Ok(bytes)
}

pub struct Target {
    bytes: Vec<u8>,
    transform: Arc<dyn InPlaceTransformExecutor<u16> + Send + Sync>,
}

impl Target {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.len() > LIMIT as u64 {
            return Err("请使用不超过 4 MiB 的 ICC 或 ICM 文件".into());
        }
        let mut data = Vec::new();
        file.take(LIMIT as u64 + 1).read_to_end(&mut data)?;
        Self::parse(data)
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
        Self::parse(bytes)
    }

    fn parse(bytes: Vec<u8>) -> Result<Self> {
        let dest = matrix_profile(&bytes)?;
        let transform = ColorProfile::new_srgb().create_in_place_transform_16bit(
            Layout::Rgb,
            &dest,
            options(),
        )?;
        Ok(Self { bytes, transform })
    }

    pub fn fingerprint(&self) -> String {
        format!("{:x}", Sha256::digest(&self.bytes))
    }

    pub fn icc(&self) -> &[u8] {
        &self.bytes
    }

    pub fn convert(&self, image: &mut Rgb16) -> Result<()> {
        image
            .as_mut()
            .par_chunks_mut(3 * 16_384)
            .try_for_each(|pixels| self.transform.transform(pixels))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    fn linear_rgb() -> Vec<u8> {
        let mut linear = ColorProfile::new_srgb();
        linear.red_trc = Some(ToneReprCurve::Lut(vec![256]));
        linear.green_trc = linear.red_trc.clone();
        linear.blue_trc = linear.red_trc.clone();
        linear.encode().unwrap()
    }

    #[test]
    fn converts_srgb_before_quantization_including_the_final_partial_chunk() {
        let bytes = linear_rgb();
        let target = Target::parse(bytes.clone()).unwrap();
        assert_eq!(target.icc(), bytes);
        let mut pixels = Rgb16::from_pixel(16_385, 1, Rgb([0, 32768, 65535]));
        target.convert(&mut pixels).unwrap();
        for pixel in pixels.pixels() {
            assert!(pixel[0] < 8 && pixel[2] > 65527, "{pixel:?}");
            // IEC sRGB inverse transfer function at 32768/65535.
            assert!(pixel[1].abs_diff(14028) < 8, "{pixel:?}");
        }
    }

    #[test]
    fn tagged_rasters_enter_srgb_once_and_same_profile_can_preserve_the_samples() {
        use crate::{
            decode::{RasterColor, raster},
            output,
        };
        let dir = tempfile::tempdir().unwrap();
        let icc = linear_rgb();
        for (name, tiff8) in [
            ("tiny.tif", false),
            ("tiny8.tif", true),
            ("tiny.jpg", false),
        ] {
            let path = dir.path().join(name);
            let source = Rgb16::from_pixel(4, 3, Rgb([32768; 3]));
            output::export_with(
                &path,
                source,
                Some(icc.clone()),
                output::Options {
                    tiff8,
                    ..Default::default()
                },
            )
            .unwrap();
            let (view, status) = raster(&path, None).unwrap();
            assert_eq!(status, RasterColor::Converted, "{name}");
            let gray = view.into_rgb16().get_pixel(0, 0)[0];
            // Linear 0.5 encoded in sRGB is approximately 0.73536.
            assert!(
                gray.abs_diff(48192) < if name == "tiny.tif" { 12 } else { 450 },
                "{name} = {gray}"
            );
            let (same, status) = raster(&path, Some(&icc)).unwrap();
            assert_eq!(status, RasterColor::Original);
            if name == "tiny.tif" {
                assert_eq!(same.into_rgb16().get_pixel(0, 0)[0], 32768);
            }
            assert_eq!(
                raster(&path, Some(b"different")).unwrap().1,
                RasterColor::Converted
            );
        }
    }

    #[test]
    fn conversion_preserves_alpha_and_unsupported_input_remains_viewable() {
        let pixels = image::ImageBuffer::from_pixel(3, 1, image::Rgba([32768, 16384, 0, 27123]));
        let image = DynamicImage::ImageRgba16(pixels);
        let (original, managed) = working_image(image.clone(), b"unknown").unwrap();
        assert!(!managed);
        assert_eq!(original, image);
        let (result, managed) = working_image(image, &linear_rgb()).unwrap();
        assert!(managed);
        let px = result.into_rgba16();
        for p in px.pixels() {
            assert_eq!(p[3], 27123);
            assert!(
                p[0].abs_diff(48192) < 12 && p[1].abs_diff(35199) < 12,
                "{p:?}"
            );
        }
    }

    #[test]
    fn display_p3_changes_primaries_and_round_trips_in_gamut_colors() {
        let icc = ColorProfile::new_display_p3().encode().unwrap();
        let target = Target::parse(icc.clone()).unwrap();
        let original = Rgb([60000, 12000, 16000]);
        let mut pixels = Rgb16::from_pixel(1, 1, original);
        target.convert(&mut pixels).unwrap();
        let p = pixels.get_pixel(0, 0);
        assert!(p[0] < 57000 && p[1] > 15000 && p[2] > 16500, "{p:?}");
        let (back, converted) = working_image(DynamicImage::ImageRgb16(pixels), &icc).unwrap();
        assert!(converted);
        let rgb = back.into_rgb16();
        let sample = rgb.get_pixel(0, 0);
        for i in 0..3 {
            assert!(sample[i].abs_diff(original[i]) < 12, "{sample:?}");
        }
    }

    #[test]
    fn builtin_multicolor_card_has_stable_identity_and_export_roundtrip() {
        use crate::{
            decode::{RasterColor, raster},
            output,
        };
        let root = tempfile::tempdir().unwrap();
        let colors = [
            Rgb([0, 0, 0]),
            Rgb([65535, 65535, 65535]),
            Rgb([12000, 12000, 12000]),
            Rgb([45000, 45000, 45000]),
            Rgb([60000, 12000, 16000]),
            Rgb([10000, 58000, 19000]),
            Rgb([13000, 22000, 60000]),
            Rgb([48000, 38000, 9000]),
        ];
        // Solid swatches ensure JPEG's block/subsampling edges do not dominate.
        let card = Rgb16::from_fn(128, 128, |x, y| colors[((y / 64) * 4 + x / 32) as usize]);
        let mut fingerprints = Vec::new();
        for space in [BuiltinRgb::DisplayP3, BuiltinRgb::AdobeRgb] {
            let target = space.target().unwrap();
            let again = space.target().unwrap();
            assert_eq!(target.icc(), again.icc());
            assert_eq!(target.fingerprint(), again.fingerprint());
            fingerprints.push(target.fingerprint());
            assert!(matrix_profile(target.icc()).is_ok());
            let mut converted = card.clone();
            target.convert(&mut converted).unwrap();
            assert_ne!(converted, card);
            for (ext, tiff8) in [("tif", false), ("jpg", false)] {
                let path = root.path().join(format!("{space:?}.{ext}"));
                output::export_with(
                    &path,
                    converted.clone(),
                    Some(target.icc().to_vec()),
                    output::Options {
                        tiff8,
                        ..Default::default()
                    },
                )
                .unwrap();
                let (same, status) = raster(&path, Some(target.icc())).unwrap();
                assert_eq!(status, RasterColor::Original, "embedded profile identity");
                if ext == "tif" {
                    assert_eq!(same.into_rgb16(), converted);
                }
                let (preview, status) = raster(&path, None).unwrap();
                assert_eq!(status, RasterColor::Converted);
                let preview = preview.into_rgb16();
                for (i, expected) in colors.iter().enumerate() {
                    let actual =
                        preview.get_pixel((i % 4) as u32 * 32 + 16, (i / 4) as u32 * 64 + 32);
                    let budget = if ext == "tif" { 24 } else { 2000 };
                    for c in 0..3 {
                        assert!(
                            actual[c].abs_diff(expected[c]) <= budget,
                            "{space:?} {ext} swatch {i}: {actual:?} vs {expected:?}"
                        );
                    }
                }
            }
        }
        assert_ne!(fingerprints[0], fingerprints[1]);
    }

    #[test]
    fn builtin_profile_tag_table_rejects_lut_override() {
        let mut bytes = BuiltinRgb::DisplayP3.target().unwrap().icc().to_vec();
        // Replace the first tag signature with a forbidden transform table.
        bytes[132..136].copy_from_slice(b"A2B0");
        assert!(Target::parse(bytes).is_err());
    }

    #[test]
    fn invalid_size_bad_primaries_non_rgb_and_reversed_curve_are_rejected() {
        let mut bad = ColorProfile::new_srgb().encode().unwrap();
        bad.pop();
        assert!(Target::parse(bad).is_err());
        let mut bad = ColorProfile::new_srgb();
        bad.green_colorant = bad.red_colorant;
        assert!(Target::parse(bad.encode().unwrap()).is_err());
        let mut bad = ColorProfile::new_srgb().encode().unwrap();
        bad[16..20].copy_from_slice(b"CMYK");
        assert!(Target::parse(bad).is_err());
        let mut bad = ColorProfile::new_srgb();
        bad.blue_trc = Some(ToneReprCurve::Lut(vec![65535, 30000, 0]));
        assert!(Target::parse(bad.encode().unwrap()).is_err());
    }
}
