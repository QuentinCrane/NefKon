//! Offline comparison only. The Python worker exchanges little-endian floats.
use super::*;
use crate::{catalog::Edits, decode, output};
use std::{fs::File, io::Write, path::Path};

fn save(dir: &Path, name: &str, image: LinearRgb) -> Result<()> {
    let rgb = image.render_edits(&Edits::default())?;
    let png = dir.join(name).with_extension("png");
    let mut writer = std::io::BufWriter::new(File::create_new(png)?);
    let display = image::DynamicImage::ImageRgb16(rgb.clone()).to_rgb8();
    display.write_to(&mut writer, image::ImageFormat::Png)?;
    writer.flush()?;
    output::export_with(
        &dir.join(name),
        rgb,
        None,
        output::Options {
            lzw: false,
            ..Default::default()
        },
    )
}

pub fn run(mode: &str, path: &Path, dir: &Path) -> Result<()> {
    let mut raw = decode::sensor(path)?;
    let matrix = camera_matrix(&raw).ok_or("unsupported matrix")?;
    let sensor = Rect::new(Point::new(0, 0), raw.dim());
    let active = raw.active_area.unwrap_or(sensor);
    let crop = raw.crop_area.unwrap_or(active);
    if !contains(sensor, active)
        || !contains(active, crop)
        || crop.d.w % 2 != 0
        || crop.d.h % 2 != 0
    {
        return Err("expected a Bayer RAW with a valid even crop".into());
    }
    let (w, h) = (crop.d.w, crop.d.h);
    eprintln!(
        "camera={} dimensions={w}x{h} wb={:?}",
        raw.model, raw.wb_coeffs
    );
    let (mode, seed) = match mode.split_once("-noisy-") {
        Some((
            op @ ("prepare" | "finish" | "finish-mosaic" | "prepare-linear" | "finish-linear"),
            value,
        )) => (op, Some(value.parse::<u64>()?)),
        _ => (mode, None),
    };
    if let Some(seed) = seed {
        if mode == "prepare" {
            save(
                dir,
                "R-reference.tif",
                develop_mapped(raw.clone(), None, linear_highlights)?.0,
            )?;
        }
        inject_noise(&mut raw, active, seed)?;
    }
    if mode == "prepare-linear" {
        let frame = develop_mapped(raw, None, linear_highlights)?.0;
        let mut f = std::io::BufWriter::new(File::create_new(dir.join("linear.bin"))?);
        f.write_all(&frame.width.to_le_bytes())?;
        f.write_all(&frame.height.to_le_bytes())?;
        for p in frame.pixels.iter() {
            for v in p {
                f.write_all(&v.to_le_bytes())?;
            }
        }
        f.flush()?;
        Ok(())
    } else if mode == "finish-linear" {
        let bytes = std::fs::read(dir.join("linear-out.bin"))?;
        if bytes.len() != w * h * 12 {
            return Err("wrong linear RGB frame size".into());
        }
        let pixels: Vec<[f32; 3]> = bytes
            .par_chunks_exact(12)
            .map(|p| {
                std::array::from_fn(|i| f32::from_le_bytes(p[i * 4..i * 4 + 4].try_into().unwrap()))
            })
            .collect();
        if pixels.iter().flatten().any(|x| !x.is_finite()) {
            return Err("nonfinite linear result".into());
        }
        let plain = develop_mapped(raw, None, linear_highlights)?.0;
        let mixed: Vec<_> = pixels
            .par_iter()
            .zip(plain.pixels.par_iter())
            .map(|(&a, &b)| blend_50(a, b))
            .collect();
        let frame = |v| LinearRgb {
            orientation: plain.orientation,
            width: plain.width,
            height: plain.height,
            pixels: super::super::LinearPixels::Vec(v),
        };
        save(dir, "C-rawNIND100.tif", frame(pixels))?;
        save(dir, "D-rawNIND50.tif", frame(mixed))
    } else if mode == "prepare" {
        let RawPhotometricInterpretation::Cfa(c) = &raw.photometric else {
            return Err("not CFA".into());
        };
        let RawImageData::Integer(src) = &raw.data else {
            return Err("not integer".into());
        };
        let pattern = c.cfa.shift(crop.p.x, crop.p.y);
        let colors = [
            pattern.color_at(0, 0),
            pattern.color_at(0, 1),
            pattern.color_at(1, 0),
            pattern.color_at(1, 1),
        ];
        if colors != [CFA_R, CFA_G, CFA_G, CFA_B] {
            return Err(format!("unexpected CFA {colors:?}").into());
        }
        let black = raw.blacklevel.as_bayer_array();
        let white = raw.whitelevel.as_bayer_array();
        if src.len() != raw.width * raw.height
            || (0..4).any(|i| !(white[i] - black[i]).is_normal() || white[i] < black[i])
        {
            return Err("invalid sensor data".into());
        }
        let mut f = File::create_new(dir.join("sensor.bin"))?;
        f.write_all(&(w as u32).to_le_bytes())?;
        f.write_all(&(h as u32).to_le_bytes())?;
        let mut row = Vec::with_capacity(w * 4);
        for y in crop.p.y..crop.p.y + h {
            row.clear();
            for x in crop.p.x..crop.p.x + w {
                let k = (y % 2) * 2 + x % 2;
                let sample =
                    scale_scalar(src[y * raw.width + x] as f32, black[k], white[k] - black[k]);
                row.extend_from_slice(&sample.min(1.).to_le_bytes());
            }
            f.write_all(&row)?;
        }
        drop(f);
        let develop_control = |input| {
            if seed.is_some() {
                develop_mapped(input, None, linear_highlights)
            } else {
                develop_owned(input, None)
            }
        };
        save(dir, "A-plain.tif", develop_control(raw.clone())?.0)?;
        denoise_raw(&mut raw, 50)?;
        save(dir, "B-adaptive50.tif", develop_control(raw)?.0)
    } else if mode == "finish-mosaic" {
        let bytes = std::fs::read(dir.join("mosaic.bin"))?;
        if bytes.len() != w * h * 4 {
            return Err("wrong mosaic frame size".into());
        }
        let plain = develop_mapped(raw.clone(), None, linear_highlights)?.0;
        let black = raw.blacklevel.as_bayer_array();
        let white = raw.whitelevel.as_bayer_array();
        let width = raw.width;
        let RawImageData::Integer(src) = &mut raw.data else {
            return Err("not integer".into());
        };
        for (i, chunk) in bytes.chunks_exact(4).enumerate() {
            let y = crop.p.y + i / w;
            let x = crop.p.x + i % w;
            let k = (y % 2) * 2 + x % 2;
            let v = f32::from_le_bytes(chunk.try_into().unwrap());
            if !v.is_finite() {
                return Err("non-finite mosaic".into());
            }
            src[y * width + x] =
                (v.clamp(0., 1.) * (white[k] - black[k]) + black[k]).round() as u16;
        }
        let ai = develop_mapped(raw, None, linear_highlights)?.0;
        let mixed: Vec<_> = ai
            .pixels
            .par_iter()
            .zip(plain.pixels.par_iter())
            .map(|(&a, &b)| blend_50(a, b))
            .collect();
        save(
            dir,
            "D-rawNIND50.tif",
            LinearRgb {
                orientation: ai.orientation,
                width: ai.width,
                height: ai.height,
                pixels: super::super::LinearPixels::Vec(mixed),
            },
        )?;
        save(dir, "C-rawNIND100.tif", ai)
    } else if mode == "finish" {
        let bytes = std::fs::read(dir.join("camera.bin"))?;
        if bytes.len() != w * h * 12 {
            return Err("wrong AI frame size".into());
        }
        let wb = raw.wb_coeffs;
        let pixels: Vec<_> = bytes
            .par_chunks_exact(12)
            .map(|p| {
                let balanced = std::array::from_fn(|i| {
                    f32::from_le_bytes(p[i * 4..i * 4 + 4].try_into().unwrap()) * wb[i]
                });
                linear_highlights(&multiply_row1(&matrix, &balanced))
            })
            .collect();
        if pixels.iter().flatten().any(|v| !v.is_finite()) {
            return Err("non-finite AI frame".into());
        }
        drop(bytes);
        let plain = develop_mapped(raw, None, linear_highlights)?.0;
        if plain.dimensions() != (w as u32, h as u32) {
            return Err("mismatched ROI".into());
        }
        let mixed: Vec<_> = pixels
            .par_iter()
            .zip(plain.pixels.par_iter())
            .map(|(&ai, &original)| blend_50(ai, original))
            .collect();
        let frame = |values| LinearRgb {
            orientation: plain.orientation,
            width: plain.width,
            height: plain.height,
            pixels: super::super::LinearPixels::Vec(values),
        };
        save(dir, "C-rawNIND100.tif", frame(pixels))?;
        save(dir, "D-rawNIND50.tif", frame(mixed))
    } else {
        Err("unknown command".into())
    }
}

// The legacy mapper changes chromaticity abruptly at peak = 1. Small
// tile-dependent variations can cross that threshold. Retain headroom for
// exposure edits and ease chroma toward neutral only as overexposure grows.
#[inline]
fn linear_highlights(input: &[f32; 3]) -> [f32; 3] {
    let rgb = input.map(|v| if v < 0. { 0. } else { v });
    let peak = rgb[0].max(rgb[1]).max(rgb[2]);
    if peak <= 1. {
        return rgb;
    }
    let excess = peak - 1.;
    let mix = excess * excess / (1. + excess * excess);
    rgb.map(|v| v + (peak - v) * mix)
}

#[test]
fn highlight_transition_is_continuous() {
    let mut p = [1., 0.25, 0.1];
    assert_eq!(linear_highlights(&p), p);
    p[0] += 1e-5;
    let next = linear_highlights(&p);
    assert!(next[0] > 1.);
    for k in 1..3 {
        assert!((next[k] - p[k]).abs() < 1e-6);
    }
    assert_eq!(linear_highlights(&[1.4; 3]), [1.4; 3]);
    assert_eq!(linear_highlights(&[-0.02, 0.25, 0.04]), [0., 0.25, 0.04]);
}

// Experimental amount 50: keep the model's chromaticity, restore 30% of
// the luminance residual in calibrated linear RGB. Avoid dividing by black.
fn blend_50(ai: [f32; 3], plain: [f32; 3]) -> [f32; 3] {
    let y = |v: [f32; 3]| 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
    let base = y(ai);
    let delta = 0.30 * (y(plain) - base);
    let scale = base.max(0.0001);
    ai.map(|c| (c + delta * (1. + (c - base) / scale)).max(0.))
}
#[test]
fn preserves_gray_and_chroma() {
    assert_eq!(blend_50([0.; 3], [0.; 3]), [0.; 3]);
    assert_eq!(blend_50([0.; 3], [1.; 3]), [0.3; 3]);
    let c = blend_50([0.4, 0.2, 0.1], [0.2, 0.1, 0.05]);
    for (value, expected) in c.into_iter().zip([0.34, 0.17, 0.085]) {
        assert!((value - expected).abs() < 1e-6);
    }
}

// Deterministic signal-dependent stress test, not an ISO calibration.
// Recreate the same perturbation in both processes. No NEF is written.
fn inject_noise(raw: &mut RawImage, area: Rect, seed: u64) -> Result<()> {
    let black = raw.blacklevel.as_bayer_array();
    let white = raw.whitelevel.as_bayer_array();
    let RawImageData::Integer(src) = &mut raw.data else {
        return Err("not integer".into());
    };
    let width = raw.width;
    if width.checked_mul(raw.height) != Some(src.len())
        || (0..4).any(|i| !white[i].is_finite() || !black[i].is_finite() || white[i] <= black[i])
    {
        return Err("invalid sensor data".into());
    }
    src.par_chunks_exact_mut(width)
        .enumerate()
        .skip(area.p.y)
        .take(area.d.h)
        .for_each(|(y, row)| {
            for (x, sample) in row.iter_mut().enumerate().skip(area.p.x).take(area.d.w) {
                let k = (y % 2) * 2 + x % 2;
                let range = white[k] - black[k];
                let signal = scale_scalar(*sample as f32, black[k], range).min(1.);
                let sigma = (signal / 1024. + 0.002f32.powi(2)).sqrt();
                let noise = normal_approx(seed, (y * width + x) as u64);
                *sample = (*sample as f32 + range * sigma * noise)
                    .round()
                    .clamp(0., white[k]) as u16;
            }
        });
    Ok(())
}

// Twelve independent-ish uniform bytes give unit variance after centering.
// Use a counter per photosite so the result is independent of Rayon scheduling.
fn normal_approx(seed: u64, index: u64) -> f32 {
    let mut state = seed.wrapping_add(index.wrapping_mul(2).wrapping_mul(0x9e3779b97f4a7c15));
    let mut sum = 0u32;
    for _ in 0..2 {
        state = state.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^= z >> 31;
        for byte in &z.to_le_bytes()[..6] {
            sum += u32::from(*byte);
        }
    }
    (sum as f32 - 1530.) / 256.
}

#[test]
fn noise_is_reproducible_centered_and_unit_variance() {
    let v: Vec<_> = (0..100_000).map(|i| normal_approx(730, i)).collect();
    assert_eq!(v[8], normal_approx(730, 8));
    assert_ne!(v[8], normal_approx(731, 8));
    let avg = v.iter().sum::<f32>() / v.len() as f32;
    let power = v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32;
    assert!(avg.abs() < 0.015 && (power - 1.).abs() < 0.02);
}
