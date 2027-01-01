//! Independent achromatic treatment in the final working RGB16 stage.
//! Deliberately separate from persisted historical Picture Control looks.
use super::{linear_table, srgb, transfer};
use crate::Rgb16;

/// Hue interpolation follows the named mixer channels rather than equidistant
/// bins: red/orange/yellow/green/aqua/blue/purple/magenta.
const CENTERS: [f32; 9] = [0., 30., 60., 120., 180., 240., 270., 300., 360.];
fn hue_adjust(pixel: [u16; 3], mix: [f32; 8]) -> f32 {
    let [r, g, b] = pixel.map(|v| f32::from(v) / 65535.);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let chroma = max - min;
    if chroma <= 1e-5 {
        return 0.;
    }
    let sector = if max == r {
        (g - b) / chroma
    } else if max == g {
        2. + (b - r) / chroma
    } else {
        4. + (r - g) / chroma
    };
    let hue = (sector * 60.).rem_euclid(360.);
    let interval = CENTERS
        .partition_point(|v| *v <= hue)
        .saturating_sub(1)
        .min(7);
    let t = (hue - CENTERS[interval]) / (CENTERS[interval + 1] - CENTERS[interval]);
    // A soft hue transition and chroma gate avoid noisy color-bin boundaries
    // in near-neutral gray, highlights and shadow detail.
    let t = t * t * (3. - 2. * t);
    let weight = (chroma / 0.20).clamp(0., 1.);
    let weight = weight * weight * (3. - 2. * weight);
    (mix[interval] * (1. - t) + mix[(interval + 1) % 8] * t) * weight
}

fn gray(
    pixel: [u16; 3],
    mix: [f32; 8],
    mixed: bool,
    linear: &[f32],
    encode: impl Fn(f32) -> u16,
) -> u16 {
    if pixel[0] == pixel[1] && pixel[1] == pixel[2] {
        return pixel[0];
    }
    let [r, g, b] = pixel.map(|v| linear[usize::from(v)]);
    // Rec.709 linear-light luminance; simply setting encoded saturation to
    // -100 is not the same operation, especially for saturated primaries.
    let y = (0.2126 * r + 0.7152 * g + 0.0722 * b).clamp(0., 1.);
    let adjusted = if mixed {
        y + hue_adjust(pixel, mix) * y * (1. - y)
    } else {
        y
    };
    encode(adjusted.clamp(0., 1.))
}

pub(super) fn apply(rgb: &mut Rgb16, mix: [f32; 8]) {
    use rayon::prelude::*;
    let linear = linear_table();
    let mixed = mix != [0.; 8];
    let len = rgb.as_raw().len() / 3;
    let transfer = (len >= 1024 * 1024).then(transfer::table);
    let encode = |v| transfer.map_or_else(|| srgb(v), |t| transfer::encode(t, v));
    let convert = |samples: &mut [u16]| {
        for pixel in samples.as_chunks_mut::<3>().0 {
            let value = gray(*pixel, mix, mixed, linear, encode);
            *pixel = [value; 3];
        }
    };
    let samples = rgb.as_mut();
    if len < 65536 {
        convert(samples);
    } else {
        samples.par_chunks_mut(16384 * 3).for_each(convert);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn primary_luminance_and_named_mixer_are_distinct_and_neutral() {
        let pixels = vec![65535, 0, 0, 0, 65535, 0, 0, 0, 65535, 20000, 20000, 20000];
        let mut neutral = Rgb16::from_raw(4, 1, pixels.clone()).unwrap();
        apply(&mut neutral, [0.; 8]);
        for (i, expect) in [srgb(0.2126), srgb(0.7152), srgb(0.0722), 20000]
            .into_iter()
            .enumerate()
        {
            assert_eq!(neutral.get_pixel(i as u32, 0).0, [expect; 3]);
        }
        let mut mixed = Rgb16::from_raw(4, 1, pixels).unwrap();
        let mut mix = [0.; 8];
        mix[0] = 1.;
        apply(&mut mixed, mix);
        assert!(mixed.get_pixel(0, 0).0[0] > neutral.get_pixel(0, 0).0[0]);
        for i in 1..4 {
            assert_eq!(mixed.get_pixel(i, 0), neutral.get_pixel(i, 0));
        }
        assert!(
            mixed
                .as_raw()
                .as_chunks::<3>()
                .0
                .iter()
                .all(|p| p[0] == p[1] && p[1] == p[2])
        );
        let left = hue_adjust([65535, 0, 100], mix);
        let right = hue_adjust([65535, 100, 0], mix);
        assert!((left - right).abs() < 0.001);
    }
    #[test]
    fn reversible_treatment_preserves_color_recipe_and_mask_sampling() {
        use crate::{catalog::Edits, render};
        let source = Rgb16::from_fn(23, 17, |x, y| {
            image::Rgb([(x * 2600) as u16, (y * 3600) as u16, 22000])
        });
        let image = image::DynamicImage::ImageRgb16(source.clone());
        let color = Edits {
            style: 2,
            saturation: 0.25,
            warmth: 0.1,
            ev: 0.15,
            ..Default::default()
        };
        let mut treated = Edits {
            monochrome: true,
            ..color
        };
        treated.bw_mix[0] = 0.6;
        let original = render::adjust_rgb(image.clone(), &color)
            .unwrap()
            .into_rgb16();
        let bw = render::adjust_rgb(image.clone(), &treated)
            .unwrap()
            .into_rgb16();
        assert!(
            bw.as_raw()
                .as_chunks::<3>()
                .0
                .iter()
                .all(|p| p[0] == p[1] && p[1] == p[2])
        );
        let desat = render::adjust_rgb(
            image.clone(),
            &Edits {
                style: 0,
                saturation: -1.,
                ..Default::default()
            },
        )
        .unwrap()
        .into_rgb16();
        assert_ne!(bw, desat);
        assert_eq!(
            render::adjust_rgb_mask_base_preview(image.clone(), &treated).unwrap(),
            render::adjust_rgb_mask_base_preview(image.clone(), &color).unwrap()
        );
        treated.monochrome = false;
        assert_eq!(
            render::adjust_rgb(image.clone(), &treated)
                .unwrap()
                .into_rgb16(),
            original
        );
        assert_eq!(treated.style, color.style);
        assert_eq!(treated.saturation, color.saturation);
        assert_eq!(treated.bw_mix[0], 0.6);
        assert_eq!(image.into_rgb16(), source);
    }

    #[test]
    fn large_linear_source_does_not_bypass_monochrome_fast_path() {
        use crate::{
            catalog::Edits,
            render::{LinearPixels, LinearRgb},
        };
        let input = LinearRgb {
            orientation: image::metadata::Orientation::NoTransforms,
            width: 512,
            height: 512,
            pixels: LinearPixels::Vec(vec![[0.4, 0.1, 0.03]; 512 * 512]),
        };
        let color = input.render_edits(&Edits::default()).unwrap();
        let mono = input
            .render_edits(&Edits {
                monochrome: true,
                ..Default::default()
            })
            .unwrap();
        assert_ne!(color, mono);
        assert!(
            mono.as_raw()
                .as_chunks::<3>()
                .0
                .iter()
                .all(|p| p[0] == p[1] && p[1] == p[2])
        );
    }
}
