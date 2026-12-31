//! Range-weighted chroma filtering for per-shot camera estimates.
//! Adapts chroma range tolerance in encoded dark shadows and suppresses
//! false-color edge zipper while preserving luminance and colour boundaries.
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
// 48 rows of four f32 features match the old 128 RGB16 rows within ~5%.
const ROWS: usize = 48;
const BLOCK: usize = 128;
type Pixel = [u16; 3];
// Encoded luma, R-G, B-G, G. Integer channel differences are exact in f32.
type Feature = [f32; 4];

#[inline(always)]
fn sort2(a: &mut f32, b: &mut f32) {
    let lo = a.min(*b);
    let hi = a.max(*b);
    *a = lo;
    *b = hi;
}

#[inline(always)]
fn median9(v: [f32; 9]) -> f32 {
    let [
        mut v0,
        mut v1,
        mut v2,
        mut v3,
        mut v4,
        mut v5,
        mut v6,
        mut v7,
        mut v8,
    ] = v;
    sort2(&mut v1, &mut v2);
    sort2(&mut v4, &mut v5);
    sort2(&mut v7, &mut v8);
    sort2(&mut v0, &mut v1);
    sort2(&mut v3, &mut v4);
    sort2(&mut v6, &mut v7);
    sort2(&mut v1, &mut v2);
    sort2(&mut v4, &mut v5);
    sort2(&mut v7, &mut v8);
    sort2(&mut v0, &mut v3);
    sort2(&mut v5, &mut v8);
    sort2(&mut v4, &mut v7);
    sort2(&mut v3, &mut v6);
    sort2(&mut v1, &mut v4);
    sort2(&mut v2, &mut v5);
    sort2(&mut v4, &mut v7);
    sort2(&mut v4, &mut v2);
    sort2(&mut v6, &mut v4);
    sort2(&mut v4, &mut v2);
    v4
}

/// Shadow-adaptive chroma range limit. Encoded sRGB amplifies shadow read/shot
/// chroma noise below ~28% luma; midtones and highlights stay at `base_limit`.
#[inline(always)]
#[cfg(test)]
fn shadow_limit(r: f32, g: f32, b: f32, base_limit: f32) -> f32 {
    shadow_limit_luma(0.2126 * r + 0.7152 * g + 0.0722 * b, base_limit)
}

#[inline(always)]
fn shadow_limit_luma(l0: f32, base_limit: f32) -> f32 {
    let shadow = (1.0 - l0 * (3.5 / 65535.0)).clamp(0.0, 1.0);
    let scale = 1.0 + 0.85 * shadow * shadow;
    base_limit / (scale * scale)
}

#[inline(always)]
#[cfg(test)]
fn local_chroma_median_and_contrast(
    src: &[Pixel],
    w: usize,
    src_rows: usize,
    px: usize,
    sy: usize,
) -> (f32, f32, f32) {
    let ym = sy.saturating_sub(1);
    let yp = (sy + 1).min(src_rows - 1);
    let xm = px.saturating_sub(1);
    let xp = (px + 1).min(w - 1);
    let ys = [ym, sy, yp];
    let xs = [xm, px, xp];
    let mut rgs = [0.0f32; 9];
    let mut bgs = [0.0f32; 9];
    let mut l_min = f32::MAX;
    let mut l_max = 0.0f32;
    let mut idx = 0;
    for &ry in &ys {
        let row = &src[ry * w..(ry + 1) * w];
        for &rx in &xs {
            let [r, g, b] = row[rx].map(f32::from);
            let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            l_min = l_min.min(l);
            l_max = l_max.max(l);
            rgs[idx] = r - g;
            bgs[idx] = b - g;
            idx += 1;
        }
    }
    (median9(rgs), median9(bgs), l_max - l_min)
}

#[inline(always)]
fn local_features_median_and_contrast(
    src: &[Feature],
    w: usize,
    src_rows: usize,
    px: usize,
    sy: usize,
) -> (f32, f32, f32) {
    let ym = sy.saturating_sub(1);
    let yp = (sy + 1).min(src_rows - 1);
    let xm = px.saturating_sub(1);
    let xp = (px + 1).min(w - 1);
    let ys = [ym, sy, yp];
    let xs = [xm, px, xp];
    let mut rgs = [0.0f32; 9];
    let mut bgs = [0.0f32; 9];
    let mut l_min = f32::MAX;
    let mut l_max = 0.0f32;
    let mut idx = 0;
    for &ry in &ys {
        let row = &src[ry * w..(ry + 1) * w];
        for &rx in &xs {
            let [l, rg, bg, _] = row[rx];
            l_min = l_min.min(l);
            l_max = l_max.max(l);
            rgs[idx] = rg;
            bgs[idx] = bg;
            idx += 1;
        }
    }
    (median9(rgs), median9(bgs), l_max - l_min)
}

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
        variance,
        limit: 1. / (25. * variance),
        green: 1. / (36. * variance + 1024f32.powi(2)),
    };
    let (w, h) = (w as usize, h as usize);
    let pixels = img.as_mut().as_chunks_mut::<3>().0;
    let mut buf = vec![[0.; 4]; (ROWS.min(h) + 4) * w];
    for base in (0..h).step_by(ROWS) {
        let end = (base + ROWS).min(h);
        let count = ((end + 2).min(h) - base) * w;
        if base != 0 {
            buf.copy_within(ROWS * w..(ROWS + 2) * w, 0);
        }
        buf[2 * w..2 * w + count]
            .par_iter_mut()
            .zip(pixels[base * w..base * w + count].par_iter())
            .for_each(|(dst, src)| {
                let [r, g, b] = src.map(f32::from);
                *dst = [0.2126 * r + 0.7152 * g + 0.0722 * b, r - g, b - g, g];
            });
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
    variance: f32,
    limit: f32,
    green: f32,
}

impl Filter {
    #[inline(always)]
    fn blend_edge_zipper(
        &self,
        chroma: [f32; 2],
        bilat: [f32; 2],
        median: [f32; 2],
        luma_contrast: f32,
    ) -> [f32; 2] {
        let [rg0, bg0] = chroma;
        let [bilat_dr, bilat_db] = bilat;
        let [med_rg, med_bg] = median;
        let edge_w = (luma_contrast * (1.0 / 65535.0) - 0.08).clamp(0.0, 0.18) * (1.0 / 0.18);
        let c0_sq = rg0 * rg0 + bg0 * bg0;
        let cm_sq = med_rg * med_rg + med_bg * med_bg;
        let excess_sq = (c0_sq - cm_sq).max(0.0);
        let excess_w = excess_sq / (excess_sq + 4.0 * self.variance + 600.0 * 600.0);
        let zipper_w = (edge_w * excess_w * self.scale).min(0.85);
        [
            bilat_dr * (1.0 - zipper_w) + (med_rg - rg0) * zipper_w,
            bilat_db * (1.0 - zipper_w) + (med_bg - bg0) * zipper_w,
        ]
    }

    fn row(&self, src: &[Feature], y: usize, row: &mut [Pixel]) {
        let w = row.len();
        let src_rows = src.len() / w;
        let centre = &src[y * w..(y + 1) * w];
        // Accumulate one offset at a time across contiguous spans. This
        // keeps the boundary checks out of the inner loop and preserves
        // the same summation order for every pixel, including the borders.
        for (block, dst) in row.chunks_mut(BLOCK).enumerate() {
            let x = block * BLOCK;
            let len = dst.len();
            let mut dr = [0.; BLOCK];
            let mut db = [0.; BLOCK];
            let mut norm = [1.; BLOCK];
            let mut limit_blk = [0.; BLOCK];
            for i in 0..len {
                limit_blk[i] = shadow_limit_luma(centre[x + i][0], self.limit);
            }
            for (dx, dy, spatial) in NEIGHBOURS {
                let v = y.wrapping_add_signed(dy);
                if v >= src_rows {
                    continue;
                }
                let left = x.max((-dx).max(0) as usize);
                let right = (x + len).min(w.saturating_sub(dx.max(0) as usize));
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
                let weights = &mut norm[span.clone()];
                let limits = &limit_blk[span];
                let distance = spatial * self.scale;
                for i in 0..n {
                    let [_, rg, bg, g] = original[i];
                    let [_, rg1, bg1, g1] = neighbours[i];
                    let dg = g1 - g;
                    let a = rg1 - rg;
                    let c = bg1 - bg;
                    let range = (a * a + c * c) * limits[i] + dg * dg * self.green;
                    let weight = distance / (1. + range * range);
                    reds[i] += a * weight;
                    blues[i] += c * weight;
                    weights[i] += weight;
                }
            }
            for (i, pixel) in dst.iter_mut().enumerate() {
                let [_, rg, bg, g] = centre[x + i];
                let (r, b) = (rg + g, bg + g);
                let bilat_dr = dr[i] / norm[i];
                let bilat_db = db[i] / norm[i];
                let (med_rg, med_bg, contrast) =
                    local_features_median_and_contrast(src, w, src_rows, x + i, y);
                let [dr, db] = self.blend_edge_zipper(
                    [rg, bg],
                    [bilat_dr, bilat_db],
                    [med_rg, med_bg],
                    contrast,
                );
                let dg = -0.2126 * dr - 0.0722 * db;
                *pixel = [r + dr + dg, g + dg, b + db + dg]
                    .map(|v| v.clamp(0.0, 65535.0).round() as u16);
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

    #[test]
    fn suppresses_dark_shadow_chroma_and_edge_zipper_without_luma_drift() {
        let noise = ChromaNoise {
            enabled: true,
            sigma: 900,
            edge: 64,
        };
        let luma = |rgb: [u16; 3]| {
            let [r, g, b] = rgb.map(f32::from);
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };

        // Dark shadow with strong pseudo-random high-ISO chroma noise vs identical midtone noise.
        let noise_j = |x: u32, y: u32| -> i32 {
            let mut h = x.wrapping_mul(0x9e3779b9) ^ y.wrapping_mul(0x85ebca6b);
            h ^= h >> 16;
            h = h.wrapping_mul(0x7feb352d);
            h ^= h >> 15;
            if (h & 1) == 0 { 2200 } else { -2200 }
        };
        let shadow = Rgb16::from_fn(64, 32, |x, y| {
            let j = noise_j(x, y);
            image::Rgb([(4200 + j) as u16, 4200, (4200 - j) as u16])
        });
        let mid = Rgb16::from_fn(64, 32, |x, y| {
            let j = noise_j(x, y);
            image::Rgb([(36000 + j) as u16, 36000, (36000 - j) as u16])
        });
        let shadow_out = reduce_chroma(&shadow, noise);
        let mid_out = reduce_chroma(&mid, noise);
        let mean_diff = |im: &Rgb16| -> f32 {
            let mut sum = 0.0f32;
            let mut n = 0;
            for y in 4..28 {
                for x in 4..60 {
                    sum += f32::from(im[(x, y)][0].abs_diff(im[(x, y)][2]));
                    n += 1;
                }
            }
            sum / n as f32
        };
        let before_s = mean_diff(&shadow);
        let after_s = mean_diff(&shadow_out);
        let after_m = mean_diff(&mid_out);
        assert!(
            after_s * 2.5 < before_s && after_s < after_m * 0.65,
            "dark shadow chroma noise not preferentially suppressed: before={before_s:.1} shadow={after_s:.1} mid={after_m:.1}"
        );
        assert!((luma(shadow[(32, 16)].0) - luma(shadow_out[(32, 16)].0)).abs() < 0.6);

        // High-contrast vertical edge with alternating chroma zipper on x == 32.
        let zipper = Rgb16::from_fn(64, 32, |x, y| {
            if x < 32 {
                image::Rgb([4000, 4000, 4000])
            } else if x == 32 {
                if y % 2 == 0 {
                    image::Rgb([42000, 35000, 26000])
                } else {
                    image::Rgb([28000, 35000, 44000])
                }
            } else {
                image::Rgb([60000, 60000, 60000])
            }
        });
        let zipper_out = reduce_chroma(&zipper, noise);
        let before_z = zipper[(32, 16)][0].abs_diff(zipper[(32, 16)][2]);
        let after_z = zipper_out[(32, 16)][0].abs_diff(zipper_out[(32, 16)][2]);
        assert!(
            after_z * 4 < before_z,
            "edge chroma zipper not suppressed: {before_z} -> {after_z}"
        );
        assert!((luma(zipper[(32, 16)].0) - luma(zipper_out[(32, 16)].0)).abs() < 0.6);
    }

    // Full-frame reference implementation, independent of band or span boundaries.
    fn reference(img: &Rgb16, noise: crate::calibration::ChromaNoise) -> Rgb16 {
        use rayon::prelude::*;
        let (w, h) = img.dimensions();
        if w == 0 || h == 0 {
            return img.clone();
        }
        let mut out = Rgb16::new(w, h);
        let scale = (w.max(h) as f32 / noise.edge as f32).min(1.);
        let variance = f32::from(noise.sigma).powi(2);
        let filter = Filter {
            scale,
            variance,
            limit: 1. / (25. * variance),
            green: 1. / (36. * variance + 1024f32.powi(2)),
        };
        let stride = w as usize;
        let hu = h as usize;
        let source = img.as_raw().as_chunks::<3>().0;
        out.as_mut()
            .par_chunks_mut(stride * 3)
            .enumerate()
            .for_each(|(y, row)| {
                for (x, pixel) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                    let [r, g, b] = source[y * stride + x].map(f32::from);
                    let px_limit = shadow_limit(r, g, b, filter.limit);
                    let (mut dr, mut db, mut norm) = (0., 0., 1.);
                    for (dx, dy, distance) in NEIGHBOURS {
                        let u = x.wrapping_add_signed(dx);
                        let v = y.wrapping_add_signed(dy);
                        if u >= stride || v >= hu {
                            continue;
                        }
                        let [r1, g1, b1] = source[v * stride + u].map(f32::from);
                        let dg = g1 - g;
                        let a = r1 - r - dg;
                        let c = b1 - b - dg;
                        let range = (a * a + c * c) * px_limit + dg * dg * filter.green;
                        let weight = distance * scale / (1. + range * range);
                        dr += a * weight;
                        db += c * weight;
                        norm += weight;
                    }
                    let bilat_dr = dr / norm;
                    let bilat_db = db / norm;
                    let (med_rg, med_bg, contrast) =
                        local_chroma_median_and_contrast(source, stride, hu, x, y);
                    let [dr, db] = filter.blend_edge_zipper(
                        [r - g, b - g],
                        [bilat_dr, bilat_db],
                        [med_rg, med_bg],
                        contrast,
                    );
                    let dg = -0.2126 * dr - 0.0722 * db;
                    *pixel = [r + dr + dg, g + dg, b + db + dg]
                        .map(|v| v.clamp(0.0, 65535.0).round() as u16);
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
            (127, 47),
            (127, 48),
            (127, 49),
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
