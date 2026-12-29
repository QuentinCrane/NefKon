//! Range-weighted chroma filtering for per-shot camera estimates.
use crate::{Rgb16, calibration::ChromaNoise};
use rayon::prelude::*;

const NEIGHBOURS: [(isize, isize, f32); 12] = [
    (-1, 0, 1.),
    (1, 0, 1.),
    (0, -1, 1.),
    (0, 1, 1.),
    (-1, -1, 0.8),
    (1, -1, 0.8),
    (-1, 1, 0.8),
    (1, 1, 0.8),
    (-2, 0, 0.5),
    (2, 0, 0.5),
    (0, -2, 0.5),
    (0, 2, 0.5),
];
const ROWS: usize = 128;
const BLOCK: usize = 128;
type Pixel = [u16; 3];

/// Keep two unmodified rows on each side of a band. The input to the next
/// band must never include pixels that have already been denoised.
pub(super) fn reduce(img: &mut Rgb16, noise: ChromaNoise) {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return;
    }
    let scale = (w.max(h) as f32 / noise.edge as f32).min(1.);
    let variance = f32::from(noise.sigma).powi(2);
    let filter = Filter {
        scale,
        limit: 1. / (25. * variance),
        green: 1. / (36. * variance + 1024f32.powi(2)),
    };
    let (w, h) = (w as usize, h as usize);
    let pixels = img.as_mut().as_chunks_mut::<3>().0;
    let mut buf = vec![[0; 3]; (ROWS.min(h) + 4) * w];
    for base in (0..h).step_by(ROWS) {
        let end = (base + ROWS).min(h);
        let count = ((end + 2).min(h) - base) * w;
        if base != 0 {
            buf.copy_within(ROWS * w..(ROWS + 2) * w, 0);
        }
        buf[2 * w..2 * w + count].copy_from_slice(&pixels[base * w..base * w + count]);
        let top = base.min(2);
        let source = &buf[(2 - top) * w..2 * w + count];
        pixels[base * w..end * w]
            .par_chunks_mut(w)
            .enumerate()
            .for_each(|(y, row)| {
                filter.row(source, y + top, row);
            });
    }
}

struct Filter {
    scale: f32,
    limit: f32,
    green: f32,
}

impl Filter {
    fn row(&self, src: &[Pixel], y: usize, row: &mut [Pixel]) {
        let w = row.len();
        let centre = &src[y * w..(y + 1) * w];
        // Accumulate one offset at a time across contiguous spans. This
        // keeps the boundary checks out of the inner loop and preserves
        // the same summation order for every pixel, including the borders.
        for (block, dst) in row.chunks_mut(BLOCK).enumerate() {
            let x = block * BLOCK;
            let mut dr = [0.; BLOCK];
            let mut db = [0.; BLOCK];
            let mut norm = [1.; BLOCK];
            for (dx, dy, spatial) in NEIGHBOURS {
                let v = y.wrapping_add_signed(dy);
                if v >= src.len() / w {
                    continue;
                }
                let left = x.max((-dx).max(0) as usize);
                let right = (x + dst.len()).min(w.saturating_sub(dx.max(0) as usize));
                if left >= right {
                    continue;
                }
                let n = right - left;
                let j = v * w + left.wrapping_add_signed(dx);
                let neighbours = &src[j..j + n];
                let original = &centre[left..right];
                let span = left - x..right - x;
                let reds = &mut dr[span.clone()];
                let blues = &mut db[span.clone()];
                let weights = &mut norm[span];
                let distance = spatial * self.scale;
                for i in 0..n {
                    let [r, g, b] = original[i].map(f32::from);
                    let [r1, g1, b1] = neighbours[i].map(f32::from);
                    let dg = g1 - g;
                    let a = r1 - r - dg;
                    let c = b1 - b - dg;
                    let range = (a * a + c * c) * self.limit + dg * dg * self.green;
                    let weight = distance / (1. + range * range);
                    reds[i] += a * weight;
                    blues[i] += c * weight;
                    weights[i] += weight;
                }
            }
            for (i, pixel) in dst.iter_mut().enumerate() {
                let [r, g, b] = centre[x + i].map(f32::from);
                let dr = dr[i] / norm[i];
                let db = db[i] / norm[i];
                let dg = -0.2126 * dr - 0.0722 * db;
                *pixel = [r + dr + dg, g + dg, b + db + dg].map(|v| v.round() as u16);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reduce_chroma(img: &Rgb16, noise: ChromaNoise) -> Rgb16 {
        let mut out = img.clone();
        reduce(&mut out, noise);
        out
    }

    #[test]
    fn chroma_filter_preserves_luma_and_colour_boundaries() {
        let noise = crate::calibration::ChromaNoise {
            enabled: true,
            sigma: 900,
            edge: 256,
        };
        let flat = Rgb16::from_fn(256, 16, |x, y| {
            let jitter = if (x + y) % 2 == 0 { 700 } else { -700 };
            image::Rgb([
                (30000i32 + jitter) as u16,
                30000,
                (30000i32 - jitter) as u16,
            ])
        });
        let reduced = reduce_chroma(&flat, noise);
        let luma = |rgb: [u16; 3]| {
            let [r, g, b] = rgb.map(f32::from);
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        for (a, b) in flat.pixels().zip(reduced.pixels()) {
            assert!((luma(a.0) - luma(b.0)).abs() < 0.51);
            assert!(b[0].abs_diff(b[2]) < a[0].abs_diff(a[2]));
        }
        let edge = Rgb16::from_fn(256, 12, |x, _| {
            image::Rgb(if x < 128 {
                [60000, 20000, 10000]
            } else {
                [10000, 20000, 60000]
            })
        });
        assert_eq!(reduce_chroma(&edge, noise), edge);
        let gray = Rgb16::from_fn(256, 7, |x, y| image::Rgb([(x * 250 + y * 80) as u16; 3]));
        assert_eq!(reduce_chroma(&gray, noise), gray);
        assert_eq!(reduce_chroma(&flat, noise), reduced);
    }

    // Original full-frame implementation, independent of band or span boundaries.
    fn reference(img: &Rgb16, noise: crate::calibration::ChromaNoise) -> Rgb16 {
        use rayon::prelude::*;
        let (w, h) = img.dimensions();
        if w == 0 || h == 0 {
            return img.clone();
        }
        let mut out = Rgb16::new(w, h);
        let scale = (w.max(h) as f32 / noise.edge as f32).min(1.);
        let variance = f32::from(noise.sigma).powi(2);
        let limit = 1. / (25. * variance);
        let green = 1. / (36. * variance + 1024f32.powi(2));
        let stride = w as usize;
        let source = img.as_raw().as_chunks::<3>().0;
        out.as_mut()
            .par_chunks_mut(stride * 3)
            .enumerate()
            .for_each(|(y, row)| {
                for (x, pixel) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                    let [r, g, b] = source[y * stride + x].map(f32::from);
                    let (mut dr, mut db, mut norm) = (0., 0., 1.);
                    for (dx, dy, distance) in NEIGHBOURS {
                        let u = x.wrapping_add_signed(dx);
                        let v = y.wrapping_add_signed(dy);
                        if u >= stride || v >= h as usize {
                            continue;
                        }
                        let [r1, g1, b1] = source[v * stride + u].map(f32::from);
                        let dg = g1 - g;
                        let a = r1 - r - dg;
                        let c = b1 - b - dg;
                        let range = (a * a + c * c) * limit + dg * dg * green;
                        let weight = distance * scale / (1. + range * range);
                        dr += a * weight;
                        db += c * weight;
                        norm += weight;
                    }
                    dr /= norm;
                    db /= norm;
                    let dg = -0.2126 * dr - 0.0722 * db;
                    *pixel = [r + dr + dg, g + dg, b + db + dg].map(|v| v.round() as u16);
                }
            });
        out
    }

    #[test]
    fn bands_are_pixel_exact_for_borders_partial_rows_and_previews() {
        for (w, h) in [
            (0, 0),
            (1, 1),
            (1, 130),
            (2, 129),
            (129, 1),
            (127, 128),
            (128, 127),
            (129, 129),
            (257, 259),
            (519, 262),
        ] {
            let src = image::ImageBuffer::from_fn(w, h, |x: u32, y: u32| {
                let v = x.wrapping_mul(1597).wrapping_add(y * 3271);
                image::Rgb([v as u16, (v * 2 + 3 * x) as u16, (v * 3 + 7 * y) as u16])
            });
            for sigma in [256, 1722, 8192] {
                let noise = ChromaNoise {
                    enabled: true,
                    sigma,
                    edge: 384,
                };
                let want = reference(&src, noise);
                let got = reduce_chroma(&src, noise);
                assert_eq!(got.dimensions(), want.dimensions());
                let diff = got.pixels().zip(want.pixels()).position(|(a, b)| a != b);
                assert!(
                    diff.is_none(),
                    "{w}x{h}, sigma {sigma}, mismatch at {diff:?}"
                );
            }
        }
    }

    #[test]
    #[ignore = "requires the Z30 NEF and release-mode timing"]
    fn compare_full_frame_and_band_cost() -> crate::Result<()> {
        use crate::{
            calibration,
            catalog::Edits,
            engine::{Mode, Quality, Registry},
        };
        use std::{path::Path, time::Instant};

        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/DSC_4301.NEF");
        let mut fit = calibration::estimate(&path)?.fit;
        let noise = fit.chroma.take().ok_or("no colour noise estimate")?;
        fit.geometry = false;
        let edits = Edits {
            camera_fit: Some(fit),
            ..Edits::default()
        };
        let pixels = Registry::default()
            .select(Mode::Independent, &path, &edits)?
            .prepare(&path, Quality::Full)?
            .render(&edits)?;
        let mut bands = pixels.clone();
        let mut old = Vec::new();
        let mut new = Vec::new();
        for round in 0..32 {
            bands.as_mut().copy_from_slice(pixels.as_raw());
            let mut original = None;
            for pass in 0..2 {
                let t = Instant::now();
                if (pass + round) % 2 == 0 {
                    original = Some(reference(&pixels, noise));
                    if round > 1 {
                        old.push(t.elapsed().as_micros());
                    }
                } else {
                    reduce(&mut bands, noise);
                    if round > 1 {
                        new.push(t.elapsed().as_micros());
                    }
                }
            }
            assert!(original.as_ref() == Some(&bands));
        }
        for (name, mut times) in [("full-frame", old), ("bands", new)] {
            times.sort_unstable();
            eprintln!(
                "{name}: n={} median={}us p95={}us",
                times.len(),
                (times[14] + times[15]) / 2,
                times[28]
            );
        }
        Ok(())
    }
}
