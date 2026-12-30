//! Physically grounded Auto White Balance (AWB) estimator for linear sRGB images.
//!
//! Combines highlight/shadow exclusion, Planckian-corridor weighting to reject
//! saturated dominant surfaces (foliage, red walls, deep sky) where naive
//! gray-world fails, Shades-of-Gray Minkowski (`p = 6`) illuminant estimation,
//! and exact projection onto NefKon's `(wb_kelvin, warmth, tint)` model.

use std::sync::OnceLock;

/// Minimum and maximum correlated color temperatures matching `Edits::validate`.
pub const MIN_KELVIN: u16 = 2500;
pub const MAX_KELVIN: u16 = 10000;
/// Neutral reference temperature where `render::linear_gains` yields unity gains.
pub const REF_KELVIN: f32 = 5500.0;

const SHADOW_LUMA_MIN: f32 = 0.02;
const CHANNEL_MIN: f32 = 1e-4;
const HIGHLIGHT_CLIP_MAX: f32 = 0.95;
/// Soft corridor width around the Planckian locus in `(log2(R/G), log2(B/G))` stops.
const PLANCKIAN_SIGMA: f32 = 0.40;
/// Maximum number of pixels inspected across a frame (deterministic uniform stride).
const MAX_SAMPLES: usize = 262_144;
/// Number of knots approximating the Planckian curve in mired space.
const LOCUS_KNOTS: usize = 17;

/// Result of estimating a scene's illuminant and projecting it onto NefKon's
/// linear white balance controls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AwbEstimate {
    /// Correlated color temperature in Kelvin (`2500..=10000`), for `Edits::wb_kelvin`.
    pub kelvin: u16,
    /// Residual warm/cool offset (`-1.0..=1.0`), for `Edits::warmth`.
    /// Near zero whenever the illuminant falls inside `2500K..=10000K`.
    pub warmth: f32,
    /// Off-Planckian green/magenta compensation (`-1.0..=1.0`), for `Edits::tint`.
    pub tint: f32,
    /// Estimated linear sRGB illuminant chromaticity (normalized to luminance 1.0).
    pub illuminant: [f32; 3],
    /// Luminance-preserving linear RGB gains corresponding to `(kelvin, warmth, tint)`.
    pub gains: [f32; 3],
    /// Number of valid unclipped, non-shadow pixels inspected.
    pub valid_samples: usize,
}

/// Planckian locus chromaticity (Kang et al. 2002) converted to linear sRGB.
/// Mirrors `render::kelvin_srgb_white` so AWB projections match rendering gains.
pub fn kelvin_srgb_white(kelvin: f32) -> [f32; 3] {
    let t = f64::from(kelvin.clamp(f32::from(MIN_KELVIN), f32::from(MAX_KELVIN)));
    let t2 = t * t;
    let t3 = t2 * t;
    let x = if t <= 4000.0 {
        -0.2661239e9 / t3 - 0.2343589e6 / t2 + 0.8776956e3 / t + 0.179910
    } else {
        -3.0258469e9 / t3 + 2.1070379e6 / t2 + 0.2226347e3 / t + 0.240390
    };
    let x2 = x * x;
    let x3 = x2 * x;
    let y = if t <= 2222.0 {
        -1.1063814 * x3 - 1.34811020 * x2 + 2.18555832 * x - 0.20219683
    } else if t <= 4000.0 {
        -0.9549476 * x3 - 1.37418593 * x2 + 2.09137015 * x - 0.16748867
    } else {
        3.0817580 * x3 - 5.87338670 * x2 + 3.75112997 * x - 0.37001483
    };
    let big_x = x / y;
    let big_z = (1.0 - x - y) / y;
    [
        (3.2404542 * big_x - 1.5371385 - 0.4985314 * big_z).max(0.05) as f32,
        (-0.9692660 * big_x + 1.8760108 + 0.0415560 * big_z).max(0.05) as f32,
        (0.0556434 * big_x - 0.2040259 + 1.0572252 * big_z).max(0.05) as f32,
    ]
}

/// Linear RGB white balance gains at 0 EV matching `render::linear_gains`.
pub fn gains_for(kelvin: u16, warmth: f32, tint: f32) -> [f32; 3] {
    let [kr, kg, kb] = if kelvin == 0 {
        [1.0, 1.0, 1.0]
    } else {
        let ref_w = kelvin_srgb_white(REF_KELVIN);
        let cur_w = kelvin_srgb_white(f32::from(kelvin));
        let raw = [
            ref_w[0] / cur_w[0],
            ref_w[1] / cur_w[1],
            ref_w[2] / cur_w[2],
        ];
        let luma = (0.2126 * raw[0] + 0.7152 * raw[1] + 0.0722 * raw[2]).max(1e-4);
        raw.map(|v| v / luma)
    };
    let mut rgb = [
        kr * (warmth * 0.65 + tint * 0.2).exp2(),
        kg * (-tint * 0.4).exp2(),
        kb * (-warmth * 0.65 + tint * 0.2).exp2(),
    ];
    if kelvin != 0 || warmth != 0.0 || tint != 0.0 {
        let luma = (0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]).max(1e-4);
        rgb = rgb.map(|v| v / luma);
    }
    rgb
}

/// Relative linear illuminant color `(cur_w(K) / ref_w(5500))` in `(log2(R/G), log2(B/G))`.
fn planckian_log_uv(kelvin: f32, ref_w: [f32; 3]) -> [f32; 2] {
    let cur = kelvin_srgb_white(kelvin);
    let r_rel = cur[0] / ref_w[0];
    let g_rel = cur[1] / ref_w[1];
    let b_rel = cur[2] / ref_w[2];
    [(r_rel / g_rel).log2(), (b_rel / g_rel).log2()]
}

fn locus_polyline() -> &'static [[f32; 2]; LOCUS_KNOTS] {
    static LOCUS: OnceLock<[[f32; 2]; LOCUS_KNOTS]> = OnceLock::new();
    LOCUS.get_or_init(|| {
        let ref_w = kelvin_srgb_white(REF_KELVIN);
        let mired_lo = 1_000_000.0_f32 / f32::from(MAX_KELVIN);
        let mired_hi = 1_000_000.0_f32 / f32::from(MIN_KELVIN);
        std::array::from_fn(|i| {
            let frac = i as f32 / (LOCUS_KNOTS - 1) as f32;
            let mired = mired_lo + frac * (mired_hi - mired_lo);
            planckian_log_uv(1_000_000.0 / mired, ref_w)
        })
    })
}

/// Minimum squared Euclidean distance from point `(u, v)` to the `[2500K, 10000K]`
/// Planckian polyline in `(log2(R/G), log2(B/G))` chromaticity space.
#[inline]
fn planckian_dist_sq(u: f32, v: f32, locus: &[[f32; 2]; LOCUS_KNOTS]) -> f32 {
    let mut best = f32::MAX;
    for seg in locus.windows(2) {
        let [ax, ay] = seg[0];
        let [bx, by] = seg[1];
        let dx = bx - ax;
        let dy = by - ay;
        let len2 = dx * dx + dy * dy;
        let t = if len2 > 0.0 {
            (((u - ax) * dx + (v - ay) * dy) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let px = ax + t * dx;
        let py = ay + t * dy;
        let d2 = (u - px) * (u - px) + (v - py) * (v - py);
        if d2 < best {
            best = d2;
        }
    }
    best
}

/// Project a positive linear sRGB illuminant estimate onto `(kelvin, warmth, tint)`
/// matching `render::linear_gains`.
///
/// The returned controls satisfy `Edits::validate()` bounds and neutralize `illuminant`
/// back to achromatic gray whenever it lies within the representable gamut.
pub fn project_illuminant(illuminant: [f32; 3]) -> Option<(u16, f32, f32)> {
    if !illuminant.iter().all(|v| v.is_finite() && *v > 1e-6) {
        return None;
    }
    let [ir, ig, ib] = illuminant;
    let ref_w = kelvin_srgb_white(REF_KELVIN);
    let target_log_rb = (ir / ib).log2();

    // `log2((cur_w(K)[0]/cur_w(K)[2]) / (ref_w[0]/ref_w[2]))` strictly decreases with K.
    let ref_log_rb = (ref_w[0] / ref_w[2]).log2();
    let eval_log_rb = |k: f32| -> f32 {
        let c = kelvin_srgb_white(k);
        (c[0] / c[2]).log2() - ref_log_rb
    };

    let rb_min_k = eval_log_rb(f32::from(MIN_KELVIN));
    let rb_max_k = eval_log_rb(f32::from(MAX_KELVIN));
    let kelvin_f = if target_log_rb >= rb_min_k {
        f32::from(MIN_KELVIN)
    } else if target_log_rb <= rb_max_k {
        f32::from(MAX_KELVIN)
    } else {
        let (mut lo, mut hi) = (f32::from(MIN_KELVIN), f32::from(MAX_KELVIN));
        for _ in 0..24 {
            let mid = 0.5 * (lo + hi);
            if eval_log_rb(mid) > target_log_rb {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        0.5 * (lo + hi)
    };
    let kelvin = (kelvin_f.round() as u16).clamp(MIN_KELVIN, MAX_KELVIN);

    // Solve the exact residual `(warmth, tint)` on top of the quantized `kelvin`.
    let cur_w = kelvin_srgb_white(f32::from(kelvin));
    let kr = ref_w[0] / cur_w[0];
    let kg = ref_w[1] / cur_w[1];
    let kb = ref_w[2] / cur_w[2];
    let dr = ((ig / ir) / (kr / kg)).log2();
    let db = ((ig / ib) / (kb / kg)).log2();
    let mut warmth = ((dr - db) / 1.3).clamp(-1.0, 1.0);
    let mut tint = ((dr + db) / 1.2).clamp(-1.0, 1.0);
    if warmth.abs() < 1e-4 {
        warmth = 0.0;
    }
    if tint.abs() < 1e-4 {
        tint = 0.0;
    }
    Some((kelvin, warmth, tint))
}

/// Estimate Auto White Balance from linear sRGB pixel samples.
///
/// Uses highlight/shadow exclusion, Planckian-corridor weighting to suppress
/// saturated single-hue dominant regions, and Shades-of-Gray Minkowski (`p = 6`)
/// aggregation before projecting onto `(kelvin, warmth, tint)`.
pub fn estimate(pixels: &[[f32; 3]]) -> Option<AwbEstimate> {
    if pixels.is_empty() {
        return None;
    }
    let locus = locus_polyline();
    let inv_sigma2 = 1.0 / (PLANCKIAN_SIGMA * PLANCKIAN_SIGMA);
    let step = pixels.len().div_ceil(MAX_SAMPLES).max(1);

    let mut weighted_p6 = [0.0f64; 3];
    let mut sum_w = 0.0f64;
    let mut raw_p6 = [0.0f64; 3];
    let mut valid_samples = 0usize;

    for &[r, g, b] in pixels.iter().step_by(step) {
        if !r.is_finite() || !g.is_finite() || !b.is_finite() {
            continue;
        }
        if r <= CHANNEL_MIN || g <= CHANNEL_MIN || b <= CHANNEL_MIN {
            continue;
        }
        if r.max(g).max(b) >= HIGHLIGHT_CLIP_MAX {
            continue;
        }
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        if luma < SHADOW_LUMA_MIN {
            continue;
        }
        let u = (r / g).log2();
        let v = (b / g).log2();
        let d2 = planckian_dist_sq(u, v, locus);
        let q = d2 * inv_sigma2;
        let w = f64::from(1.0 / (1.0 + q * q));

        let r2 = f64::from(r) * f64::from(r);
        let g2 = f64::from(g) * f64::from(g);
        let b2 = f64::from(b) * f64::from(b);
        let r6 = r2 * r2 * r2;
        let g6 = g2 * g2 * g2;
        let b6 = b2 * b2 * b2;

        weighted_p6[0] += w * r6;
        weighted_p6[1] += w * g6;
        weighted_p6[2] += w * b6;
        sum_w += w;

        raw_p6[0] += r6;
        raw_p6[1] += g6;
        raw_p6[2] += b6;
        valid_samples += 1;
    }

    if valid_samples == 0 {
        return None;
    }

    // Smoothly fall back to unweighted Shades-of-Gray if almost no pixels lie
    // near the Planckian corridor (e.g., monochromatic or neon-lit scenes).
    let min_w = (0.02 * valid_samples as f64).max(1.0);
    let alpha = (sum_w / min_w).clamp(0.0, 1.0);
    let inv_n = 1.0 / valid_samples as f64;
    let inv_w = if sum_w > 0.0 { 1.0 / sum_w } else { 0.0 };

    let mut illum = [0.0f32; 3];
    for c in 0..3 {
        let raw_est = (raw_p6[c] * inv_n).powf(1.0 / 6.0);
        let w_est = if sum_w > 0.0 {
            (weighted_p6[c] * inv_w).powf(1.0 / 6.0)
        } else {
            raw_est
        };
        illum[c] = (alpha * w_est + (1.0 - alpha) * raw_est) as f32;
    }

    let luma = 0.2126 * illum[0] + 0.7152 * illum[1] + 0.0722 * illum[2];
    if !luma.is_finite() || luma <= 1e-6 {
        return None;
    }
    let illuminant = illum.map(|v| v / luma);
    let (kelvin, warmth, tint) = project_illuminant(illuminant)?;
    let gains = gains_for(kelvin, warmth, tint);

    Some(AwbEstimate {
        kelvin,
        warmth,
        tint,
        illuminant,
        gains,
        valid_samples,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthesize a scene illuminated by a relative illuminant cast (where `[1, 1, 1]`
    /// corresponds to the 5500K reference).
    fn relative_planckian(kelvin: f32) -> [f32; 3] {
        let ref_w = kelvin_srgb_white(REF_KELVIN);
        let cur = kelvin_srgb_white(kelvin);
        [cur[0] / ref_w[0], cur[1] / ref_w[1], cur[2] / ref_w[2]]
    }

    /// Build a realistic multi-reflectance scene lit by `illum`: a mix of neutral
    /// grays, shadows, specular highlights, and diverse colored surfaces.
    fn synthetic_scene(illum: [f32; 3]) -> Vec<[f32; 3]> {
        let reflectances: [([f32; 3], usize); 10] = [
            ([0.60, 0.60, 0.60], 220),    // light gray
            ([0.35, 0.35, 0.35], 260),    // mid gray
            ([0.18, 0.18, 0.18], 220),    // dark gray
            ([0.52, 0.40, 0.30], 180),    // warm skin/wood
            ([0.22, 0.38, 0.18], 180),    // foliage
            ([0.20, 0.32, 0.48], 180),    // slate blue
            ([0.46, 0.24, 0.22], 140),    // brick red
            ([0.55, 0.50, 0.25], 120),    // muted yellow
            ([0.008, 0.005, 0.003], 120), // deep shadow (excluded)
            ([1.25, 1.15, 1.05], 80),     // clipped highlight (excluded)
        ];
        let mut pixels = Vec::with_capacity(1700);
        for (refl, count) in reflectances {
            let rgb = [
                (refl[0] * illum[0]).min(1.0),
                (refl[1] * illum[1]).min(1.0),
                (refl[2] * illum[2]).min(1.0),
            ];
            for _ in 0..count {
                pixels.push(rgb);
            }
        }
        pixels
    }

    /// Measure max chromaticity residual (relative to G) after applying AWB gains to
    /// a true white reflector lit by `illum`.
    fn neutral_residual(illum: [f32; 3], gains: [f32; 3]) -> f32 {
        let out = [
            illum[0] * gains[0],
            illum[1] * gains[1],
            illum[2] * gains[2],
        ];
        let r_err = (out[0] / out[1] - 1.0).abs();
        let b_err = (out[2] / out[1] - 1.0).abs();
        r_err.max(b_err)
    }

    #[test]
    fn neutral_daylight_scene_preserves_unity_gains() {
        let pixels = vec![[0.5, 0.5, 0.5]; 1024];
        let est = estimate(&pixels).unwrap();
        assert_eq!(est.kelvin, 5500);
        assert_eq!(est.warmth, 0.0);
        assert_eq!(est.tint, 0.0);
        for g in est.gains {
            assert!(
                (g - 1.0).abs() < 1e-4,
                "expected unity gains: {:?}",
                est.gains
            );
        }
    }

    #[test]
    fn recovers_tungsten_daylight_and_shade_illuminants() {
        for (name, target_k, tol_k) in [
            ("tungsten-3000K", 3000.0_f32, 350_i32),
            ("tungsten-3200K", 3200.0, 350),
            ("daylight-5500K", 5500.0, 350),
            ("overcast-6500K", 6500.0, 450),
            ("shade-8000K", 8000.0, 600),
        ] {
            let illum = relative_planckian(target_k);
            let scene = synthetic_scene(illum);
            let est = estimate(&scene).unwrap();
            let err_k = (i32::from(est.kelvin) - target_k as i32).abs();
            assert!(
                err_k <= tol_k,
                "{name}: expected ~{target_k}K, got {}K (warmth={}, tint={})",
                est.kelvin,
                est.warmth,
                est.tint
            );
            assert!(
                est.warmth.abs() < 0.05,
                "{name}: in-range Planckian should not spill into warmth: {}",
                est.warmth
            );
            let resid = neutral_residual(illum, est.gains);
            assert!(
                resid < 0.08,
                "{name}: residual white error too high: {resid:.4} ({est:?})"
            );
        }
    }

    #[test]
    fn recovers_off_planckian_fluorescent_green_tint() {
        let base = relative_planckian(4200.0);
        // Simulate a 25% green fluorescent spike on top of 4200K.
        let illum = [base[0], base[1] * 1.25, base[2]];
        let scene = synthetic_scene(illum);
        let est = estimate(&scene).unwrap();
        assert!(
            est.tint > 0.15,
            "expected positive magenta tint compensation, got {est:?}"
        );
        assert!(
            (i32::from(est.kelvin) - 4200).abs() <= 450,
            "expected ~4200K, got {est:?}"
        );
        let resid = neutral_residual(illum, est.gains);
        assert!(resid < 0.08, "fluorescent residual too high: {resid:.4}");
    }

    #[test]
    fn resists_saturated_dominant_scenes_where_naive_gray_world_fails() {
        // 85% vivid green foliage + 15% neutral concrete under daylight.
        let mut green_dominant = vec![[0.09, 0.52, 0.07]; 8500];
        green_dominant.extend(std::iter::repeat_n([0.45, 0.45, 0.45], 1500));

        // Naive gray-world sees a massive green illuminant.
        let naive_mean = [
            green_dominant.iter().map(|p| p[0]).sum::<f32>() / green_dominant.len() as f32,
            green_dominant.iter().map(|p| p[1]).sum::<f32>() / green_dominant.len() as f32,
            green_dominant.iter().map(|p| p[2]).sum::<f32>() / green_dominant.len() as f32,
        ];
        let naive_green_bias = (naive_mean[1] / naive_mean[0] - 1.0).abs();
        assert!(
            naive_green_bias > 1.5,
            "sanity check: naive gray-world fails"
        );

        let est_green = estimate(&green_dominant).unwrap();
        let resid_green = neutral_residual([1.0, 1.0, 1.0], est_green.gains);
        assert!(
            resid_green < 0.05,
            "green-dominant scene biased AWB: resid={resid_green:.4} est={est_green:?}"
        );

        // 85% bright vivid red wall + 15% neutral white trim under daylight.
        let mut red_dominant = vec![[0.78, 0.09, 0.07]; 8500];
        red_dominant.extend(std::iter::repeat_n([0.55, 0.55, 0.55], 1500));
        let est_red = estimate(&red_dominant).unwrap();
        let resid_red = neutral_residual([1.0, 1.0, 1.0], est_red.gains);
        assert!(
            resid_red < 0.05,
            "red-dominant scene biased AWB: resid={resid_red:.4} est={est_red:?}"
        );

        // 85% deep blue sky + 15% neutral white clouds under daylight.
        let mut blue_dominant = vec![[0.14, 0.34, 0.84]; 8500];
        blue_dominant.extend(std::iter::repeat_n([0.70, 0.70, 0.70], 1500));
        let est_blue = estimate(&blue_dominant).unwrap();
        let resid_blue = neutral_residual([1.0, 1.0, 1.0], est_blue.gains);
        assert!(
            resid_blue < 0.05,
            "blue-dominant scene biased AWB: resid={resid_blue:.4} est={est_blue:?}"
        );
    }

    #[test]
    fn excludes_clipped_highlights_noisy_shadows_and_non_finite_samples() {
        let illum = relative_planckian(3200.0);
        let mut pixels = vec![[0.35 * illum[0], 0.35 * illum[1], 0.35 * illum[2]]; 600];
        // Add clipped highlights that collapsed to fake white `[1.0, 0.99, 0.98]`.
        pixels.extend(std::iter::repeat_n([1.0, 0.99, 0.98], 2000));
        // Add noisy shadow floor with strong blue/green bias.
        pixels.extend(std::iter::repeat_n([0.002, 0.008, 0.015], 2000));
        // Add NaN/Inf and negative pixels.
        pixels.extend([
            [f32::NAN, 0.5, 0.5],
            [0.5, f32::INFINITY, 0.5],
            [-0.1, 0.5, 0.5],
        ]);
        let est = estimate(&pixels).unwrap();
        assert_eq!(est.valid_samples, 600);
        assert!(
            (i32::from(est.kelvin) - 3200).abs() <= 20,
            "clipped/shadow/NaN pixels polluted AWB: {est:?}"
        );
    }

    #[test]
    fn handles_degenerate_inputs_and_extreme_temperatures_within_edit_bounds() {
        assert!(estimate(&[]).is_none());
        assert!(estimate(&[[0.0, 0.0, 0.0]; 64]).is_none());
        assert!(estimate(&[[1.0, 1.0, 1.0]; 64]).is_none());
        assert!(estimate(&[[f32::NAN, f32::NAN, f32::NAN]; 16]).is_none());

        // Extreme candle-like amber (warmer than 2500K): clamps kelvin and spills into warmth.
        let extreme_warm = estimate(&[[0.80, 0.25, 0.03]; 128]).unwrap();
        assert_eq!(extreme_warm.kelvin, MIN_KELVIN);
        assert!(
            extreme_warm.warmth < 0.0 && (-1.0..=1.0).contains(&extreme_warm.warmth),
            "expected negative warmth spillover to cool extreme amber: {extreme_warm:?}"
        );
        assert!((-1.0..=1.0).contains(&extreme_warm.tint));

        // Extreme blue twilight (cooler than 10000K): clamps kelvin and spills into warmth.
        let extreme_cool = estimate(&[[0.12, 0.30, 0.85]; 128]).unwrap();
        assert_eq!(extreme_cool.kelvin, MAX_KELVIN);
        assert!(
            extreme_cool.warmth > 0.0 && (-1.0..=1.0).contains(&extreme_cool.warmth),
            "expected positive warmth spillover to warm extreme blue: {extreme_cool:?}"
        );
        assert!((-1.0..=1.0).contains(&extreme_cool.tint));
    }

    #[test]
    fn gains_conserve_luminance_across_valid_range() {
        for kelvin in [2500, 3200, 4200, 5500, 6500, 8000, 10000] {
            for warmth in [-0.5, 0.0, 0.5] {
                for tint in [-0.4, 0.0, 0.4] {
                    let g = gains_for(kelvin, warmth, tint);
                    let luma = 0.2126 * g[0] + 0.7152 * g[1] + 0.0722 * g[2];
                    assert!(
                        (luma - 1.0).abs() < 1e-4,
                        "luma drift at {kelvin}K w={warmth} t={tint}: {luma}"
                    );
                }
            }
        }
    }

    #[test]
    fn minkowski_p6_prefers_bright_neutrals_over_warm_wood_background() {
        // 80% warm terracotta/wood (lies near Planckian locus, so only bright-surface
        // Minkowski p=6 weighting distinguishes it from tungsten lighting) + 20% bright white trim.
        let mut pixels = vec![[0.42, 0.24, 0.13]; 8000];
        pixels.extend(std::iter::repeat_n([0.82, 0.82, 0.82], 2000));

        let naive = [
            pixels.iter().map(|p| p[0]).sum::<f32>() / pixels.len() as f32,
            pixels.iter().map(|p| p[1]).sum::<f32>() / pixels.len() as f32,
            pixels.iter().map(|p| p[2]).sum::<f32>() / pixels.len() as f32,
        ];
        let (naive_k, _, _) = project_illuminant(naive).unwrap();
        let est = estimate(&pixels).unwrap();
        assert!(
            naive_k < 4300,
            "sanity check: naive gray-world pulled >1200K off daylight ({naive_k}K)"
        );
        assert!(
            (i32::from(est.kelvin) - 5500).abs() < 350,
            "Shades-of-Gray p=6 should stay near 5500K daylight, got {est:?}"
        );
    }

    #[test]
    fn off_locus_fallback_and_large_frame_subsampling_are_well_behaved() {
        // Pure neon magenta (far off Planckian): must fall back smoothly without NaN.
        let neon = vec![[0.72, 0.08, 0.68]; 256];
        let est = estimate(&neon).unwrap();
        assert!((MIN_KELVIN..=MAX_KELVIN).contains(&est.kelvin));
        assert!(est.warmth.is_finite() && (-1.0..=1.0).contains(&est.warmth));
        assert!(est.tint.is_finite() && (-1.0..=1.0).contains(&est.tint));
        assert!(
            est.tint < -0.3,
            "neon magenta should push tint negative (green): {est:?}"
        );

        // Large buffer (> MAX_SAMPLES): deterministic and subsampled to <= MAX_SAMPLES.
        let illum = relative_planckian(6500.0);
        let large = vec![[0.5 * illum[0], 0.5 * illum[1], 0.5 * illum[2]]; MAX_SAMPLES + 50_000];
        let a = estimate(&large).unwrap();
        let b = estimate(&large).unwrap();
        assert_eq!(a, b);
        assert!(a.valid_samples <= MAX_SAMPLES);
        assert!((i32::from(a.kelvin) - 6500).abs() <= 20);
    }
}
