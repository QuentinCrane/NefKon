//! Band-parallel edge-preserving bilateral luminance and chroma noise reduction.
//! Works in bounded row bands with two-row overlap so memory overhead stays comparable
//! even on 45 MP sensors, while adapting range tolerances to sRGB shadow noise
//! amplification and suppressing false-color chroma zipper along crisp edges.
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
// 64 feature rows take approximately the same storage as 128 RGB16 rows.
const ROWS: usize = 64;
const BLOCK: usize = 128;

#[inline(always)]
fn sort2(a: &mut f32, b: &mut f32) {
    let lo = a.min(*b);
    let hi = a.max(*b);
    *a = lo;
    *b = hi;
}

/// Branchless 9-element median network (19 compare-swaps).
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

/// Shadow-adaptive range variance scaling. In encoded sRGB, the steeper transfer
/// slope near black amplifies CMOS read and shot noise in dark shadows.
#[inline(always)]
fn shadow_inv_sigmas(l0: f32, inv_l2: f32, inv_c2: f32) -> (f32, f32, f32) {
    let shadow = (1.0 - l0 * (2.5 / 65535.0)).clamp(0.0, 1.0);
    let s2 = shadow * shadow;
    let l_scale = 1.0 + 0.65 * s2;
    let c_scale = 1.0 + 1.35 * s2;
    (
        inv_l2 / (l_scale * l_scale),
        inv_c2 / (c_scale * c_scale),
        s2,
    )
}

/// Compute 3x3 opponent-chroma median `(r - g, b - g)` and local luminance range
/// using replicated image borders (matches identically across band boundaries).
#[inline(always)]
fn local_chroma_median_and_contrast(
    source: &[[f32; 3]],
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
        let row = &source[ry * w..(ry + 1) * w];
        for &rx in &xs {
            let [l, rg, bg] = row[rx];
            l_min = l_min.min(l);
            l_max = l_max.max(l);
            rgs[idx] = rg;
            bgs[idx] = bg;
            idx += 1;
        }
    }
    (median9(rgs), median9(bgs), l_max - l_min)
}

#[cfg(test)]
fn reference_local_chroma_median_and_contrast(
    source: &[[u16; 3]],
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
        let row = &source[ry * w..(ry + 1) * w];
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

/// Combine bilateral chroma update with false-color / chroma-zipper suppression
/// on high-contrast luminance edges and isolated high-ISO chroma speckles.
#[inline(always)]
fn fuse_chroma_delta(
    chroma: [f32; 2],
    bilat: [f32; 2],
    w_c: f32,
    median: [f32; 2],
    luma_contrast: f32,
    chroma_mix: f32,
) -> [f32; 2] {
    let [rg0, bg0] = chroma;
    let [bilat_dr, bilat_db] = bilat;
    let [med_rg, med_bg] = median;
    let edge_w = (luma_contrast * (1.0 / 65535.0) - 0.06).clamp(0.0, 0.16) * (1.0 / 0.16);
    let c0_sq = rg0 * rg0 + bg0 * bg0;
    let cm_sq = med_rg * med_rg + med_bg * med_bg;
    let excess_w = if c0_sq > cm_sq {
        ((c0_sq - cm_sq) / (c0_sq + 400.0 * 400.0)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let iso = 1.0 / (1.0 + 0.5 * (w_c - 1.0).max(0.0));
    let zipper_w = (edge_w * excess_w).max(iso * iso * excess_w);
    let dr_med = (med_rg - rg0) * chroma_mix;
    let db_med = (med_bg - bg0) * chroma_mix;
    [
        bilat_dr * (1.0 - zipper_w) + dr_med * zipper_w,
        bilat_db * (1.0 - zipper_w) + db_med * zipper_w,
    ]
}

/// Edge-preserving bilateral filter with separate luminance and chroma range
/// thresholds, shadow-adaptive noise resilience, and edge false-color suppression.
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
    // Compute each source sample's luminance and opponent chroma once per
    // band, not again for every one of its 20 bilateral neighbours and nine
    // median neighbours. Keep the same arithmetic order and 2-row overlap.
    // RGB itself is still read directly from each original destination pixel
    // before it is modified. No full-frame feature buffer is allocated.
    let mut buf = vec![[0.0f32; 3]; (ROWS.min(h) + 4) * w];

    for base in (0..h).step_by(ROWS) {
        let end = (base + ROWS).min(h);
        let count = ((end + 2).min(h) - base) * w;
        if base != 0 {
            buf.copy_within(ROWS * w..(ROWS + 2) * w, 0);
        }
        buf[2 * w..2 * w + count]
            .par_chunks_mut(w)
            .zip(pixels[base * w..base * w + count].par_chunks(w))
            .for_each(|(dst, src)| {
                for (d, &pixel) in dst.iter_mut().zip(src) {
                    let [r, g, b] = pixel.map(f32::from);
                    *d = [0.2126 * r + 0.7152 * g + 0.0722 * b, r - g, b - g];
                }
            });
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
                    let len = dst.len();
                    let mut sum_l = [0.0f32; BLOCK];
                    let mut w_l = [1.0f32; BLOCK];
                    let mut sum_dr = [0.0f32; BLOCK];
                    let mut sum_db = [0.0f32; BLOCK];
                    let mut w_c = [1.0f32; BLOCK];
                    let mut l0_blk = [0.0f32; BLOCK];
                    let mut inv_l2_blk = [0.0f32; BLOCK];
                    let mut inv_c2_blk = [0.0f32; BLOCK];
                    let mut shadow_blk = [0.0f32; BLOCK];

                    for i in 0..len {
                        let l0 = centre[x + i][0];
                        l0_blk[i] = l0;
                        let (il, ic, s2) = shadow_inv_sigmas(l0, inv_l2, inv_c2);
                        inv_l2_blk[i] = il;
                        inv_c2_blk[i] = ic;
                        shadow_blk[i] = s2;
                    }

                    for (dx, dy, spatial) in NEIGHBOURS {
                        let v = sy.wrapping_add_signed(dy);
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
                        let neighbours = &source[j..j + n];
                        let original = &centre[left..right];
                        let span = left - x..right - x;
                        let sl = &mut sum_l[span.clone()];
                        let wl = &mut w_l[span.clone()];
                        let sdr = &mut sum_dr[span.clone()];
                        let sdb = &mut sum_db[span.clone()];
                        let wc = &mut w_c[span.clone()];
                        let l0s = &l0_blk[span.clone()];
                        let il2s = &inv_l2_blk[span.clone()];
                        let ic2s = &inv_c2_blk[span];

                        for i in 0..n {
                            let [_, rg, bg] = original[i];
                            let [l1, rg1, bg1] = neighbours[i];
                            let dl = l1 - l0s[i];
                            let dr = rg1 - rg;
                            let db = bg1 - bg;
                            let l_term = dl * dl * il2s[i];
                            let c_term = (dr * dr + db * db) * ic2s[i];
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
                        let [r, g, b] = pixel.map(f32::from);
                        let dl = (sum_l[i] / w_l[i]) * luma_mix;
                        let c_mix = (chroma_mix + 0.18 * shadow_blk[i] * strength).min(1.0);
                        let bilat_dr = (sum_dr[i] / w_c[i]) * c_mix;
                        let bilat_db = (sum_db[i] / w_c[i]) * c_mix;
                        let (med_rg, med_bg, contrast) =
                            local_chroma_median_and_contrast(source, w, src_rows, x + i, sy);
                        let [dr, db] = fuse_chroma_delta(
                            [r - g, b - g],
                            [bilat_dr, bilat_db],
                            w_c[i],
                            [med_rg, med_bg],
                            contrast,
                            c_mix,
                        );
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
    fn median9_matches_sorted_median_for_all_binary_inputs() {
        // By Knuth's 0-1 principle, correctness on all 2^9 binary vectors
        // proves exactness for arbitrary ordered values.
        for mask in 0u16..512 {
            let input = std::array::from_fn(|i| if (mask >> i) & 1 != 0 { 1.0 } else { 0.0 });
            let mut sorted = input;
            sorted.sort_by(f32::total_cmp);
            assert_eq!(median9(input), sorted[4], "mask={mask:#011b}");
        }
    }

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
            u32::from(after_flat) * 3 < u32::from(before_flat),
            "flat noise not reduced: {before_flat} -> {after_flat}"
        );
        assert!(
            u32::from(after_step) > u32::from(before_step) * 9 / 10,
            "edge blurred excessively: {before_step} -> {after_step}"
        );
    }

    #[test]
    fn dark_shadow_noise_gets_stronger_resilience_without_smearing_shadow_edges() {
        // High-ISO shadow patch (base ~4000) with strong read/chroma noise
        // adjacent to a dark-to-midtone edge (4000 -> 26000). Compare against
        // identical noise amplitude in midtones (38000) to verify shadow adaptation.
        let noise_at = |x: u32, y: u32| -> (i32, i32, i32) {
            let mut h = x.wrapping_mul(0x9e3779b9) ^ y.wrapping_mul(0x85ebca6b);
            h ^= h >> 16;
            h = h.wrapping_mul(0x7feb352d);
            h ^= h >> 15;
            let s0 = if (h & 1) == 0 { 1 } else { -1 };
            let s1 = if ((h >> 1) & 1) == 0 { 1 } else { -1 };
            (s0 * 2200, s1 * 800, -s0 * 2400)
        };
        let mut shadow_img = Rgb16::from_fn(64, 32, |x, y| {
            if x < 32 {
                let (nr, ng, nb) = noise_at(x, y);
                image::Rgb([
                    (4000 + nr).clamp(0, 65535) as u16,
                    (4000 + ng).clamp(0, 65535) as u16,
                    (4000 + nb).clamp(0, 65535) as u16,
                ])
            } else {
                image::Rgb([26000, 26000, 26000])
            }
        });
        let mut mid_img = Rgb16::from_fn(64, 32, |x, y| {
            let (nr, ng, nb) = noise_at(x, y);
            image::Rgb([
                (38000 + nr).clamp(0, 65535) as u16,
                (38000 + ng).clamp(0, 65535) as u16,
                (38000 + nb).clamp(0, 65535) as u16,
            ])
        });
        let mean_chroma = |im: &Rgb16| -> f32 {
            let mut sum = 0.0f32;
            let mut n = 0;
            for y in 4..28 {
                for x in 4..28 {
                    let p = im[(x, y)];
                    sum += f32::from(p[0].abs_diff(p[2]));
                    n += 1;
                }
            }
            sum / n as f32
        };
        let before_shadow = mean_chroma(&shadow_img);
        let before_edge = shadow_img[(32, 16)][1].abs_diff(shadow_img[(31, 16)][1]);
        reduce(&mut shadow_img, 0.7);
        reduce(&mut mid_img, 0.7);
        let after_shadow = mean_chroma(&shadow_img);
        let after_mid = mean_chroma(&mid_img);
        let after_edge = shadow_img[(32, 16)][1].abs_diff(shadow_img[(31, 16)][1]);
        assert!(
            after_shadow * 2.0 < before_shadow,
            "shadow chroma noise not strongly suppressed: {before_shadow:.1} -> {after_shadow:.1}"
        );
        assert!(
            after_shadow < after_mid * 0.85,
            "shadow adaptation should suppress deep-shadow chroma more strongly than midtones: shadow={after_shadow:.1} mid={after_mid:.1}"
        );
        assert!(
            u32::from(after_edge) > u32::from(before_edge) * 85 / 100,
            "shadow edge contrast blurred: {before_edge} -> {after_edge}"
        );
    }

    #[test]
    fn suppresses_false_color_zipper_on_high_contrast_edge_while_keeping_edge_crisp() {
        // Sharp vertical black-to-white edge with alternating orange/cyan Bayer zipper
        // on column x == 32.
        let mut img = Rgb16::from_fn(64, 32, |x, y| {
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
        let before_zipper = img[(32, 16)][0].abs_diff(img[(32, 16)][2]);
        let before_step = img[(33, 16)][1].abs_diff(img[(31, 16)][1]);
        reduce(&mut img, 0.75);
        let after_zipper = img[(32, 16)][0].abs_diff(img[(32, 16)][2]);
        let after_step = img[(33, 16)][1].abs_diff(img[(31, 16)][1]);
        assert!(
            u32::from(after_zipper) * 3 < u32::from(before_zipper),
            "false-color edge zipper not suppressed: {before_zipper} -> {after_zipper}"
        );
        assert!(
            u32::from(after_step) > u32::from(before_step) * 95 / 100,
            "high-contrast edge blurred: {before_step} -> {after_step}"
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
                let (il2, ic2, s2) = shadow_inv_sigmas(l0, inv_l2, inv_c2);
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
                    let l_term = dl * dl * il2;
                    let c_term = (dr * dr + db * db) * ic2;
                    let kl = spatial / (1.0 + l_term + 0.25 * c_term).powi(2);
                    let kc = spatial / (1.0 + 0.35 * l_term + c_term).powi(2);
                    sl += dl * kl;
                    wl += kl;
                    sdr += dr * kc;
                    sdb += db * kc;
                    wc += kc;
                }
                let dl = (sl / wl) * luma_mix;
                let c_mix = (chroma_mix + 0.18 * s2 * strength).min(1.0);
                let bilat_dr = (sdr / wc) * c_mix;
                let bilat_db = (sdb / wc) * c_mix;
                let (med_rg, med_bg, contrast) =
                    reference_local_chroma_median_and_contrast(src, wu, hu, x, y);
                let [dr, db] = fuse_chroma_delta(
                    [r - g, b - g],
                    [bilat_dr, bilat_db],
                    wc,
                    [med_rg, med_bg],
                    contrast,
                    c_mix,
                );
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
            (63, 63),
            (64, 64),
            (65, 65),
            (129, 66),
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
