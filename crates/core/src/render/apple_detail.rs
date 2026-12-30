//! RGB16 Gaussian passes. Each worker owns an output
//! stripe and a small float tile instead of two full-frame float images.
//! Use the same symmetric kernel, clamped edges, FMA order and intermediate
//! rounding as image 0.25.10 on each build target.
use super::Rgb16;
use rayon::prelude::*;

fn kernel(sigma: f32) -> Vec<f32> {
    let radius = ((((sigma - 0.8) / 0.3 + 1.) * 2. + 1.).max(3.) as usize) / 2;
    let scale = 1. / ((2. * std::f32::consts::PI).sqrt() * sigma);
    let mut taps: Vec<f32> = (0..=2 * radius)
        .map(|i| {
            let t = (i as f32 - radius as f32) / sigma;
            (-0.5 * t.powf(2.)).exp() * scale
        })
        .collect();
    let norm = 1. / taps.iter().sum::<f32>();
    taps.truncate(radius + 1);
    taps.iter_mut().for_each(|v| *v *= norm);
    taps
}

// Contiguous loops provide vectors of independent samples for ARM NEON.
// Accumulate outside-in to preserve rounding at every tap.
#[inline]
fn convolve(input: &[f32], step: usize, weights: &[f32], out: &mut [f32]) {
    let r = weights.len() - 1;
    let n = out.len();
    let center = &input[r * step..][..n];
    for (y, &x) in out.iter_mut().zip(center) {
        *y = x * weights[r];
    }
    for (i, &k) in weights[..r].iter().enumerate() {
        let left = &input[i * step..][..n];
        let right = &input[(2 * r - i) * step..][..n];
        for ((y, &a), &b) in out.iter_mut().zip(left).zip(right) {
            // Match image's compile-time multiply_accumulate choice. Fusing
            // on generic x86 changes samples near half-integer boundaries.
            if cfg!(any(
                all(
                    any(target_arch = "x86", target_arch = "x86_64"),
                    target_feature = "fma"
                ),
                all(target_arch = "aarch64", target_feature = "neon")
            )) {
                *y = (a + b).mul_add(k, *y);
            } else {
                *y += (a + b) * k;
            }
        }
    }
}

// None returns only the blur for the skin mask. Otherwise combine the
// vertical pass with the signed sharpening or denoising adjustment.
// Bit-exact against `image::imageops::blur` on arm64.
pub(super) fn filter(img: &Rgb16, sigma: f32, mix: Option<f32>) -> Rgb16 {
    const ROWS: usize = 96;
    const COLS: usize = 512;
    let (w, h) = img.dimensions();
    let mut dst = Rgb16::new(w, h);
    let (w, h) = (w as usize, h as usize);
    let weights = kernel(sigma);
    let r = weights.len() - 1;
    let stride = w * 3;
    dst.as_mut()
        .par_chunks_mut(ROWS * stride)
        .enumerate()
        .for_each_init(
            || {
                (
                    vec![0.; (COLS + 2 * r) * 3],
                    vec![0.; (ROWS + 2 * r) * COLS * 3],
                    vec![0.; COLS * 3],
                )
            },
            |(line, tile, blur), (band, rows)| {
                let top = band * ROWS;
                let height = rows.len() / stride;
                for x in (0..w).step_by(COLS) {
                    let n = 3 * COLS.min(w - x);
                    let left = (r.saturating_sub(x)) * 3;
                    let begin = x.saturating_sub(r) * 3;
                    let end = (x * 3 + n + 3 * r).min(stride);
                    let right = left + end - begin;
                    for i in 0..height + 2 * r {
                        let y = (top + i).saturating_sub(r).min(h - 1);
                        let src = &img.as_raw()[y * stride..][..stride];
                        for (v, &s) in line[left..right].iter_mut().zip(&src[begin..end]) {
                            *v = s as f32;
                        }
                        for p in line[..left].as_chunks_mut::<3>().0 {
                            p.copy_from_slice(&[src[0] as f32, src[1] as f32, src[2] as f32]);
                        }
                        for p in line[right..n + 6 * r].as_chunks_mut::<3>().0 {
                            p.copy_from_slice(&[
                                src[stride - 3] as f32,
                                src[stride - 2] as f32,
                                src[stride - 1] as f32,
                            ]);
                        }
                        convolve(line, 3, &weights, &mut tile[i * n..][..n]);
                    }
                    for i in 0..height {
                        let out = &mut rows[i * stride + 3 * x..][..n];
                        let orig = &img.as_raw()[(top + i) * stride + 3 * x..][..n];
                        convolve(&tile[i * n..], n, &weights, &mut blur[..n]);
                        if let Some(k) = mix {
                            for ((d, &s), &b) in out.iter_mut().zip(orig).zip(&blur[..n]) {
                                let v = s as f32;
                                *d = (v + k * (v - b.round())).clamp(0., 65535.).round() as u16;
                            }
                        } else {
                            for (d, &b) in out.iter_mut().zip(&blur[..n]) {
                                *d = b.round() as u16;
                            }
                        }
                    }
                }
            },
        );
    dst
}

/// Edge-protected, halo-suppressing unsharp mask using the same band-tiled
/// Gaussian pass as `filter`.
///
/// Key properties compared to raw per-channel USM (`filter`):
/// - Extracts detail in Rec.709 luminance to prevent chromatic edge fringing.
/// - Applies smooth shadow-adaptive noise coring so flat shadow noise is not
///   amplified while real midtone texture stays crisp.
/// - Uses a strictly monotonic rational overshoot limiter plus endpoint
///   headroom tapering to cut bright/dark halos along high-contrast edges
///   without introducing secondary double-edge ripples.
pub(crate) fn filter_edge_protected(img: &Rgb16, sigma: f32, amount: f32) -> Rgb16 {
    const ROWS: usize = 96;
    const COLS: usize = 512;
    const HALO_CEILING: f32 = 5000.0;

    let (w, h) = img.dimensions();
    if w == 0
        || h == 0
        || !sigma.is_finite()
        || sigma <= 0.0
        || !amount.is_finite()
        || amount == 0.0
    {
        return img.clone();
    }
    let mut dst = Rgb16::new(w, h);
    let (w, h) = (w as usize, h as usize);
    let weights = kernel(sigma);
    let r = weights.len() - 1;
    let stride = w * 3;
    dst.as_mut()
        .par_chunks_mut(ROWS * stride)
        .enumerate()
        .for_each_init(
            || {
                (
                    vec![0.; (COLS + 2 * r) * 3],
                    vec![0.; (ROWS + 2 * r) * COLS * 3],
                    vec![0.; COLS * 3],
                )
            },
            |(line, tile, blur), (band, rows)| {
                let top = band * ROWS;
                let height = rows.len() / stride;
                for x in (0..w).step_by(COLS) {
                    let n = 3 * COLS.min(w - x);
                    let left = (r.saturating_sub(x)) * 3;
                    let begin = x.saturating_sub(r) * 3;
                    let end = (x * 3 + n + 3 * r).min(stride);
                    let right = left + end - begin;
                    for i in 0..height + 2 * r {
                        let y = (top + i).saturating_sub(r).min(h - 1);
                        let src = &img.as_raw()[y * stride..][..stride];
                        for (v, &s) in line[left..right].iter_mut().zip(&src[begin..end]) {
                            *v = s as f32;
                        }
                        for p in line[..left].as_chunks_mut::<3>().0 {
                            p.copy_from_slice(&[src[0] as f32, src[1] as f32, src[2] as f32]);
                        }
                        for p in line[right..n + 6 * r].as_chunks_mut::<3>().0 {
                            p.copy_from_slice(&[
                                src[stride - 3] as f32,
                                src[stride - 2] as f32,
                                src[stride - 1] as f32,
                            ]);
                        }
                        convolve(line, 3, &weights, &mut tile[i * n..][..n]);
                    }
                    for i in 0..height {
                        let out = &mut rows[i * stride + 3 * x..][..n];
                        let orig = &img.as_raw()[(top + i) * stride + 3 * x..][..n];
                        convolve(&tile[i * n..], n, &weights, &mut blur[..n]);
                        for ((d, s), b) in out
                            .as_chunks_mut::<3>()
                            .0
                            .iter_mut()
                            .zip(orig.as_chunks::<3>().0)
                            .zip(blur[..n].as_chunks::<3>().0)
                        {
                            let [sr, sg, sb] = s.map(f32::from);
                            let [br, bg, bb] = *b;
                            let l_orig = 0.2126 * sr + 0.7152 * sg + 0.0722 * sb;
                            let l_blur = 0.2126 * br + 0.7152 * bg + 0.0722 * bb;
                            let dl = l_orig - l_blur;

                            let raw_delta = if amount > 0.0 {
                                // Smooth shadow-adaptive noise coring (higher threshold in
                                // dark encoded shadows where read/shot noise is amplified).
                                let l_norm = (l_blur * (1.0 / 65535.0)).clamp(0.0, 1.0);
                                let shadow = (1.0 - l_norm * 2.5).clamp(0.0, 1.0);
                                let thresh = 320.0 + 780.0 * shadow * shadow;
                                let adl = dl.abs();
                                let adl2 = adl * adl;
                                let coring = adl2 / (adl2 + thresh * thresh);
                                // Strictly monotonic rational halo compression (no double-edge ripples).
                                let boost = amount * dl * coring;
                                boost / (1.0 + (amount * adl) / HALO_CEILING)
                            } else {
                                // Negative amount softens smoothly toward blur without clipping.
                                (amount * dl).clamp(-l_orig, 65535.0 - l_orig)
                            };

                            // Preserve opponent chroma by tapering smoothly before any channel clips.
                            let delta = if raw_delta > 0.0 {
                                let room = (65535.0 - sr.max(sg).max(sb)).max(0.0);
                                raw_delta * room / (room + raw_delta + 1e-6)
                            } else if raw_delta < 0.0 {
                                let room = sr.min(sg).min(sb).max(0.0);
                                let mag = -raw_delta;
                                -(mag * room / (room + mag + 1e-6))
                            } else {
                                0.0
                            };

                            *d = [sr + delta, sg + delta, sb + delta]
                                .map(|v| v.clamp(0.0, 65535.0).round() as u16);
                        }
                    }
                }
            },
        );
    dst
}

#[cfg(test)]
mod tests {
    use super::*;
    fn check(w: u32, h: u32, sigma: f32, k: Option<f32>) {
        let img = Rgb16::from_fn(w, h, |x, y| {
            let i = (y * w + x).wrapping_mul(2654435761);
            image::Rgb([i as u16, (i >> 16) as u16, if x < 10 { 65535 } else { 0 }])
        });
        let now = std::time::Instant::now();
        let mut expected = image::imageops::blur(&img, sigma);
        if let Some(amount) = k {
            for (d, &p) in expected.as_mut().iter_mut().zip(img.as_raw()) {
                let old = p as f32;
                *d = (old + amount * (old - *d as f32)).clamp(0., 65535.).round() as u16;
            }
        }
        let elapsed = now.elapsed();
        let now = std::time::Instant::now();
        let got = filter(&img, sigma, k);
        println!(
            "detail {w}x{h} sigma {sigma} original={elapsed:?} tiled={:?}",
            now.elapsed()
        );
        let diff = got
            .as_raw()
            .iter()
            .zip(expected.as_raw())
            .position(|(a, b)| a != b);
        assert_eq!(diff, None, "{w}x{h} sigma {sigma} mix {k:?}");
    }
    // Experimental comparison only: changing the order of single-precision
    // Rec.709 weighting and FIR accumulation can change 16-bit output codes.
    // Keep the exact RGB path unless this equivalence is proven for all pixels.
    #[test]
    #[ignore = "floating point order audit; no production algorithm change"]
    fn audit_luminance_first_blur_changes_rounding() {
        let (w, h) = (193usize, 157usize);
        let img = Rgb16::from_fn(w as u32, h as u32, |x, y| {
            let i = (x + y * w as u32).wrapping_mul(2654435761);
            image::Rgb([i as u16, (i >> 16) as u16, (i >> 8) as u16])
        });
        let sigma = 1.25;
        let amount = 1.5;
        let actual = filter_edge_protected(&img, sigma, amount);
        let weights = kernel(sigma);
        let r = weights.len() - 1;
        let lum = |p: [u16; 3]| {
            let [sr, sg, sb] = p.map(f32::from);
            0.2126 * sr + 0.7152 * sg + 0.0722 * sb
        };
        let mut horiz = vec![0f32; w * h];
        let mut row = vec![0f32; w + 2 * r];
        for y in 0..h {
            for (x, value) in row.iter_mut().enumerate() {
                *value = lum(img[((x.saturating_sub(r)).min(w - 1) as u32, y as u32)].0);
            }
            convolve(&row, 1, &weights, &mut horiz[y * w..(y + 1) * w]);
        }
        let mut line = vec![0f32; w * (2 * r + 1)];
        let mut blur = vec![0f32; w];
        let mut count = 0usize;
        let mut max = 0u16;
        for y in 0..h {
            for k in 0..2 * r + 1 {
                let sy = (y + k).saturating_sub(r).min(h - 1);
                line[k * w..(k + 1) * w].copy_from_slice(&horiz[sy * w..(sy + 1) * w]);
            }
            convolve(&line, w, &weights, &mut blur);
            for x in 0..w {
                let source = img[(x as u32, y as u32)].0;
                let [sr, sg, sb] = source.map(f32::from);
                let l_orig = lum(source);
                let l_blur = blur[x];
                let dl = l_orig - l_blur;
                let l_norm = (l_blur * (1.0 / 65535.0)).clamp(0.0, 1.0);
                let shadow = (1.0 - l_norm * 2.5).clamp(0.0, 1.0);
                let thresh = 320.0 + 780.0 * shadow * shadow;
                let adl = dl.abs();
                let adl2 = adl * adl;
                let coring = adl2 / (adl2 + thresh * thresh);
                let boost = amount * dl * coring;
                let raw = boost / (1.0 + (amount * adl) / 5000.0);
                let delta = if raw > 0.0 {
                    let room = (65535.0 - sr.max(sg).max(sb)).max(0.0);
                    raw * room / (room + raw + 1e-6)
                } else if raw < 0.0 {
                    let room = sr.min(sg).min(sb).max(0.0);
                    let mag = -raw;
                    -(mag * room / (room + mag + 1e-6))
                } else {
                    0.0
                };
                let candidate = [sr + delta, sg + delta, sb + delta]
                    .map(|v| v.clamp(0., 65535.).round() as u16);
                for (a, b) in actual[(x as u32, y as u32)].0.into_iter().zip(candidate) {
                    count += usize::from(a != b);
                    max = max.max(a.abs_diff(b));
                }
            }
        }
        println!(
            "luma-first vs existing RGB-first: {count}/{} samples differ, max code difference {max}",
            w * h * 3
        );
    }
    #[test]
    fn matches_blur_at_edges_and_tile_boundaries() {
        for sigma in [0.8, 1.25, 2.4, 2.5, 4.] {
            for mix in [None, Some(-0.41), Some(1.27)] {
                check(519, 201, sigma, mix);
            }
        }
    }

    #[test]
    fn edge_protected_sharpening_reduces_halos_and_avoids_amplifying_shadow_noise() {
        // High-contrast step edge (10000 -> 55000) to measure halo overshoot.
        let step = Rgb16::from_fn(96, 32, |x, _| {
            let v = if x < 48 { 10000 } else { 55000 };
            image::Rgb([v, v, v])
        });
        let naive = filter(&step, 1.25, Some(1.5));
        let protected = filter_edge_protected(&step, 1.25, 1.5);

        let naive_bright_halo = naive[(48, 16)][1].saturating_sub(55000);
        let prot_bright_halo = protected[(48, 16)][1].saturating_sub(55000);
        let naive_dark_halo = 10000u16.saturating_sub(naive[(47, 16)][1]);
        let prot_dark_halo = 10000u16.saturating_sub(protected[(47, 16)][1]);
        assert!(
            prot_bright_halo * 3 < naive_bright_halo,
            "bright halo not reduced: naive={naive_bright_halo} protected={prot_bright_halo}"
        );
        assert!(
            prot_dark_halo * 3 < naive_dark_halo,
            "dark halo not reduced: naive={naive_dark_halo} protected={prot_dark_halo}"
        );
        // Step must remain sharp and monotonic across the bright side (no secondary ripple).
        assert!(
            protected[(48, 16)][1] >= 55000 && protected[(47, 16)][1] <= 10000,
            "edge direction inverted"
        );
        assert!(
            protected[(48, 16)][1] >= protected[(49, 16)][1]
                && protected[(49, 16)][1] >= protected[(50, 16)][1],
            "non-monotonic ripple on bright side: {:?}",
            [
                protected[(48, 16)][1],
                protected[(49, 16)][1],
                protected[(50, 16)][1]
            ]
        );

        // Medium-contrast midtone texture (30000 <-> 34000) should still sharpen crisply.
        let texture = Rgb16::from_fn(96, 32, |x, _| {
            let v = if (x / 2) % 2 == 0 { 30000 } else { 34000 };
            image::Rgb([v, v, v])
        });
        let tex_sharp = filter_edge_protected(&texture, 1.25, 1.2);
        let before_amp = texture[(42, 16)][1].abs_diff(texture[(40, 16)][1]);
        let after_amp = tex_sharp[(42, 16)][1].abs_diff(tex_sharp[(40, 16)][1]);
        assert!(
            after_amp > before_amp + 1000,
            "medium texture lost crisp sharpening: {before_amp} -> {after_amp}"
        );

        // Flat dark shadow noise (5000 ± 200) should NOT be amplified like naive USM.
        let shadow_noise = Rgb16::from_fn(96, 32, |x, y| {
            let v = if (x + y) % 2 == 0 { 5200 } else { 4800 };
            image::Rgb([v, v, v])
        });
        let naive_shadow = filter(&shadow_noise, 1.25, Some(1.5));
        let prot_shadow = filter_edge_protected(&shadow_noise, 1.25, 1.5);
        let naive_amp = naive_shadow[(48, 16)][1].abs_diff(naive_shadow[(49, 16)][1]);
        let prot_amp = prot_shadow[(48, 16)][1].abs_diff(prot_shadow[(49, 16)][1]);
        assert!(
            prot_amp < 450 && prot_amp * 2 < naive_amp,
            "shadow noise amplified: naive={naive_amp} protected={prot_amp}"
        );

        // Neutral / degenerate parameters return identical image cleanly.
        assert_eq!(filter_edge_protected(&step, 1.25, 0.0), step);
        assert_eq!(filter_edge_protected(&step, 1.25, f32::NAN), step);
        assert_eq!(
            filter_edge_protected(&Rgb16::new(0, 0), 1.25, 1.0),
            Rgb16::new(0, 0)
        );
    }

    #[test]
    #[ignore = "release detail performance"]
    fn detail_latency() {
        for (w, h) in [(1856, 1238), (5568, 3712)] {
            for sigma in [1.25, 4.] {
                check(w, h, sigma, Some(0.7));
            }
        }
    }
}
