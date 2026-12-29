//! Band-parallel edge-preserving bilateral luminance and chroma noise reduction.
//! Works in 128-row bands with two-row overlap so memory overhead stays ~4 MiB
//! even on 45 MP sensors, while preserving crisp high-contrast edges.
use crate::Rgb16;
use rayon::prelude::*;

// Isotropic circular radius <= sqrt(5) Gaussian kernel (sigma_s ~= 1.35)
// balanced across even and odd pixel parities to prevent Nyquist maze aliasing.
const NEIGHBOURS: [(isize, isize, f32); 20] = [
    (-1, 0, 0.76),
    (1, 0, 0.76),
    (0, -1, 0.76),
    (0, 1, 0.76),
    (-1, -1, 0.58),
    (1, -1, 0.58),
    (-1, 1, 0.58),
    (1, 1, 0.58),
    (-2, 0, 0.33),
    (2, 0, 0.33),
    (0, -2, 0.33),
    (0, 2, 0.33),
    (-2, -1, 0.25),
    (-2, 1, 0.25),
    (2, -1, 0.25),
    (2, 1, 0.25),
    (-1, -2, 0.25),
    (1, -2, 0.25),
    (-1, 2, 0.25),
    (1, 2, 0.25),
];
const ROWS: usize = 128;
const BLOCK: usize = 128;

/// Edge-preserving bilateral filter with separate luminance and chroma range
/// thresholds (stronger chroma smoothing, gentler edge-locked luma smoothing).
pub(super) fn reduce(img: &mut Rgb16, amount: f32) {
    if !amount.is_finite() || amount <= 0.0 {
        return;
    }
    let strength = amount.clamp(0.0, 1.0);
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return;
    }
    // Scale range sigmas with strength in 16-bit encoded sRGB space.
    let sigma_l = 900.0 + 3600.0 * strength;
    let sigma_c = 1600.0 + 5200.0 * strength;
    let inv_l2 = 1.0 / (2.0 * sigma_l * sigma_l);
    let inv_c2 = 1.0 / (2.0 * sigma_c * sigma_c);
    let luma_mix = 0.85 * strength;
    let chroma_mix = (0.95 * strength).min(1.0);

    let (w, h) = (w as usize, h as usize);
    let pixels = img.as_mut().as_chunks_mut::<3>().0;
    let mut buf = vec![[0u16; 3]; (ROWS.min(h) + 4) * w];

    for base in (0..h).step_by(ROWS) {
        let end = (base + ROWS).min(h);
        let count = ((end + 2).min(h) - base) * w;
        if base != 0 {
            buf.copy_within(ROWS * w..(ROWS + 2) * w, 0);
        }
        buf[2 * w..2 * w + count].copy_from_slice(&pixels[base * w..base * w + count]);
        let top = base.min(2);
        let source = &buf[(2 - top) * w..2 * w + count];
        let src_rows = source.len() / w;

        pixels[base * w..end * w]
            .par_chunks_mut(w)
            .enumerate()
            .for_each(|(y, row)| {
                let sy = y + top;
                let centre = &source[sy * w..(sy + 1) * w];
                for (block, dst) in row.chunks_mut(BLOCK).enumerate() {
                    let x = block * BLOCK;
                    let mut sum_l = [0.0f32; BLOCK];
                    let mut w_l = [1.0f32; BLOCK];
                    let mut sum_dr = [0.0f32; BLOCK];
                    let mut sum_db = [0.0f32; BLOCK];
                    let mut w_c = [1.0f32; BLOCK];

                    for (dx, dy, spatial) in NEIGHBOURS {
                        let v = sy.wrapping_add_signed(dy);
                        if v >= src_rows {
                            continue;
                        }
                        let left = x.max((-dx).max(0) as usize);
                        let right = (x + dst.len()).min(w.saturating_sub(dx.max(0) as usize));
                        if left >= right {
                            continue;
                        }
                        let n = right - left;
                        let j = v * w + left.wrapping_add_signed(dx);
                        let neighbours = &source[j..j + n];
                        let original = &centre[left..right];
                        let span = left - x..right - x;
                        let sl = &mut sum_l[span.clone()];
                        let wl = &mut w_l[span.clone()];
                        let sdr = &mut sum_dr[span.clone()];
                        let sdb = &mut sum_db[span.clone()];
                        let wc = &mut w_c[span];

                        for i in 0..n {
                            let [r, g, b] = original[i].map(f32::from);
                            let [r1, g1, b1] = neighbours[i].map(f32::from);
                            let l0 = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                            let l1 = 0.2126 * r1 + 0.7152 * g1 + 0.0722 * b1;
                            let dl = l1 - l0;
                            let dr = (r1 - g1) - (r - g);
                            let db = (b1 - g1) - (b - g);
                            let l_term = dl * dl * inv_l2;
                            let c_term = (dr * dr + db * db) * inv_c2;
                            // Fast rational bilateral kernel (1 / (1 + d^2)^2), avoids exp().
                            let kl = spatial / ((1.0 + l_term + 0.25 * c_term).powi(2));
                            let kc = spatial / ((1.0 + 0.35 * l_term + c_term).powi(2));
                            sl[i] += dl * kl;
                            wl[i] += kl;
                            sdr[i] += dr * kc;
                            sdb[i] += db * kc;
                            wc[i] += kc;
                        }
                    }

                    for (i, pixel) in dst.iter_mut().enumerate() {
                        let [r, g, b] = centre[x + i].map(f32::from);
                        let dl = (sum_l[i] / w_l[i]) * luma_mix;
                        let dr = (sum_dr[i] / w_c[i]) * chroma_mix;
                        let db = (sum_db[i] / w_c[i]) * chroma_mix;
                        // Keep luminance change strictly driven by `dl`.
                        let dg = dl - 0.2126 * dr - 0.0722 * db;
                        *pixel = [r + dr + dg, g + dg, b + db + dg]
                            .map(|v| v.clamp(0.0, 65535.0).round() as u16);
                    }
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bilateral_denoise_smooths_flat_noise_while_preserving_sharp_edges() {
        let mut noisy = Rgb16::from_fn(64, 32, |x, y| {
            let jitter = if (x + y) % 2 == 0 { 900i32 } else { -900 };
            let base = if x < 32 { 14000i32 } else { 52000i32 };
            image::Rgb([
                (base + jitter) as u16,
                (base + jitter / 2) as u16,
                (base - jitter) as u16,
            ])
        });
        let before_step = noisy[(32, 16)][1].abs_diff(noisy[(31, 16)][1]);
        let before_flat = noisy[(10, 16)][0].abs_diff(noisy[(11, 16)][0]);
        reduce(&mut noisy, 0.8);
        let after_step = noisy[(32, 16)][1].abs_diff(noisy[(31, 16)][1]);
        let after_flat = noisy[(10, 16)][0].abs_diff(noisy[(11, 16)][0]);
        // Flat-area jitter drops sharply while the high-contrast edge stays crisp.
        assert!(
            after_flat * 3 < before_flat,
            "flat noise not reduced: {before_flat} -> {after_flat}"
        );
        assert!(
            after_step > before_step * 9 / 10,
            "edge blurred excessively: {before_step} -> {after_step}"
        );
    }

    fn reference_full(img: &Rgb16, amount: f32) -> Rgb16 {
        if !amount.is_finite() || amount <= 0.0 {
            return img.clone();
        }
        let strength = amount.clamp(0.0, 1.0);
        let (w, h) = img.dimensions();
        if w == 0 || h == 0 {
            return img.clone();
        }
        let sigma_l = 900.0 + 3600.0 * strength;
        let sigma_c = 1600.0 + 5200.0 * strength;
        let inv_l2 = 1.0 / (2.0 * sigma_l * sigma_l);
        let inv_c2 = 1.0 / (2.0 * sigma_c * sigma_c);
        let luma_mix = 0.85 * strength;
        let chroma_mix = (0.95 * strength).min(1.0);
        let (wu, hu) = (w as usize, h as usize);
        let src = img.as_raw().as_chunks::<3>().0;
        let mut out = Rgb16::new(w, h);
        for (y, row) in out
            .as_mut()
            .as_chunks_mut::<3>()
            .0
            .chunks_mut(wu)
            .enumerate()
        {
            for (x, pixel) in row.iter_mut().enumerate() {
                let [r, g, b] = src[y * wu + x].map(f32::from);
                let l0 = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                let (mut sl, mut wl, mut sdr, mut sdb, mut wc) =
                    (0.0f32, 1.0f32, 0.0f32, 0.0f32, 1.0f32);
                for (dx, dy, spatial) in NEIGHBOURS {
                    let u = x.wrapping_add_signed(dx);
                    let v = y.wrapping_add_signed(dy);
                    if u >= wu || v >= hu {
                        continue;
                    }
                    let [r1, g1, b1] = src[v * wu + u].map(f32::from);
                    let l1 = 0.2126 * r1 + 0.7152 * g1 + 0.0722 * b1;
                    let dl = l1 - l0;
                    let dr = (r1 - g1) - (r - g);
                    let db = (b1 - g1) - (b - g);
                    let l_term = dl * dl * inv_l2;
                    let c_term = (dr * dr + db * db) * inv_c2;
                    let kl = spatial / (1.0 + l_term + 0.25 * c_term).powi(2);
                    let kc = spatial / (1.0 + 0.35 * l_term + c_term).powi(2);
                    sl += dl * kl;
                    wl += kl;
                    sdr += dr * kc;
                    sdb += db * kc;
                    wc += kc;
                }
                let dl = (sl / wl) * luma_mix;
                let dr = (sdr / wc) * chroma_mix;
                let db = (sdb / wc) * chroma_mix;
                let dg = dl - 0.2126 * dr - 0.0722 * db;
                *pixel = [r + dr + dg, g + dg, b + db + dg]
                    .map(|v| v.clamp(0.0, 65535.0).round() as u16);
            }
        }
        out
    }

    #[test]
    fn band_denoise_matches_full_frame_reference_across_edges_and_nan() {
        for (w, h) in [
            (0, 0),
            (1, 1),
            (1, 130),
            (2, 129),
            (129, 1),
            (127, 128),
            (128, 127),
            (128, 129),
            (257, 260),
        ] {
            let src = Rgb16::from_fn(w, h, |x, y| {
                let v = x.wrapping_mul(1597).wrapping_add(y.wrapping_mul(3271));
                image::Rgb([
                    v as u16,
                    v.wrapping_mul(3).wrapping_add(x * 7) as u16,
                    v.wrapping_mul(5).wrapping_add(y * 11) as u16,
                ])
            });
            for amount in [f32::NAN, -0.5, 0.0, 0.45, 1.0] {
                let want = reference_full(&src, amount);
                let mut got = src.clone();
                reduce(&mut got, amount);
                assert_eq!(got, want, "mismatch for {w}x{h} amount={amount}");
            }
        }
    }
}
