//! A single colour matrix cannot vary its response with lightness or hue.
//! Estimate a small, global correction in opponent coordinates. Only the
//! coefficients survive estimation, never pixel positions or image patches.
use super::{
    CameraFit, Pair, System, adjusted, dot, is_censored_match, perceptual_weight, residual,
};

const TERMS: usize = 8;
// Bound extrapolation into colours absent from the embedded preview.
const LIMIT: f32 = 3000.;
// Reject ill-conditioned fits approaching i16 saturation during model selection.
const MAX_STABLE_COEFF: f32 = 30_000.;

/// Ridge penalties `[linear (0..3), lightness-chroma (3..5), quadratic (5..8)]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RidgeProfile {
    linear: f64,
    twist: f64,
    quad: f64,
}

const DEFAULT_RIDGE: RidgeProfile = RidgeProfile {
    linear: 0.0006,
    twist: 0.00012,
    quad: 0.00012,
};

// Candidate regularization profiles evaluated strictly on internal `(tune, check)`
// tiles (never on reserved `test` tiles) to balance rich-gamut fitting against
// quadratic extrapolation on sparse-colour scenes.
const RIDGE_CANDIDATES: [RidgeProfile; 5] = [
    RidgeProfile {
        linear: 0.00008,
        twist: 0.00002,
        quad: 0.00010,
    },
    RidgeProfile {
        linear: 0.00020,
        twist: 0.00004,
        quad: 0.00012,
    },
    DEFAULT_RIDGE,
    RidgeProfile {
        linear: 0.0006,
        twist: 0.00018,
        quad: 0.00055,
    },
    RidgeProfile {
        linear: 0.0012,
        twist: 0.00040,
        quad: 0.00180,
    },
];

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColorRefinement {
    pub enabled: bool,
    coefficients: [[i16; TERMS]; 3],
}

#[inline]
fn basis(input: [f32; 3]) -> [f32; TERMS] {
    let [r, g, b] = input.map(|v| v * (1. / 65535.));
    let l = (r + 2. * g + b) * 0.25;
    let t = 2. * l - 1.;
    let x = r - g;
    let y = b - g;
    [l * (1. - l), x, y, x * t, y * t, x * x, x * y, y * y]
}

impl ColorRefinement {
    #[inline]
    pub(super) fn apply(&self, input: [f32; 3], rgb: &mut [f32; 3]) {
        let terms = basis(input);
        for (value, row) in rgb.iter_mut().zip(&self.coefficients) {
            let mut delta = 0.;
            for i in 0..TERMS {
                delta += f32::from(row[i]) * terms[i];
            }
            *value += delta.clamp(-LIMIT, LIMIT);
        }
    }

    fn max_abs_coeff(&self) -> i32 {
        self.coefficients
            .iter()
            .flatten()
            .map(|&v| i32::from(v).abs())
            .max()
            .unwrap_or(0)
    }
}

struct PreparedSample {
    terms: [f32; TERMS],
    base_pred: [f32; 3],
    target: [u16; 3],
    error: [f32; 3],
    p_weight: f32,
}

fn prepare_samples(base: &CameraFit, pairs: &[Pair]) -> (Vec<PreparedSample>, f64) {
    let mut total_w = 0f64;
    let data = pairs
        .iter()
        .map(|&(x, y, t)| {
            let p = adjusted(x, t, base.corner_ev).map(|v| base.scalar(v));
            let base_pred: [f32; 3] = std::array::from_fn(|i| dot(base.matrix[i], p));
            let error: [f32; 3] = std::array::from_fn(|i| f32::from(y[i]) - base_pred[i]);
            let p_weight = perceptual_weight(y);
            total_w += f64::from(p_weight);
            PreparedSample {
                terms: basis(p),
                base_pred,
                target: y,
                error,
                p_weight,
            }
        })
        .collect();
    (data, total_w)
}

fn solve_with_ridge(
    data: &[PreparedSample],
    total_w: f64,
    ridge: RidgeProfile,
) -> Option<ColorRefinement> {
    let mut coefficients = [[0.; TERMS]; 3];
    for clip in [1500_f32, 750., 375.] {
        let mut equations: [System<TERMS>; 3] = Default::default();
        for sample in data {
            for c in 0..3 {
                let raw_guess: f32 = coefficients[c]
                    .iter()
                    .zip(sample.terms)
                    .map(|(w, x)| w * x)
                    .sum();
                let guess = raw_guess.clamp(-LIMIT, LIMIT);
                if is_censored_match(sample.target[c], sample.base_pred[c] + guess) {
                    continue;
                }
                let weight = sample.p_weight * (clip / (sample.error[c] - guess).abs().max(clip));
                equations[c].add(sample.terms, sample.error[c], weight);
            }
        }
        for (row, mut eq) in coefficients.iter_mut().zip(equations) {
            // Keep deviations small when colour coverage is sparse. Penalise
            // corrections to the existing linear matrix and ill-conditioned
            // quadratic terms according to the validated ridge profile.
            for (i, values) in eq.matrix.iter_mut().enumerate() {
                let penalty = if i < 3 {
                    ridge.linear
                } else if i < 5 {
                    ridge.twist
                } else {
                    ridge.quad
                };
                values[i] += total_w * penalty;
            }
            *row = eq.solve()?;
        }
    }
    if !coefficients.iter().flatten().all(|v| v.is_finite()) {
        return None;
    }
    Some(ColorRefinement {
        enabled: true,
        coefficients: coefficients.map(|row| {
            row.map(|v| v.round().clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16)
        }),
    })
}

pub(super) fn estimate_with_ridge(
    base: &CameraFit,
    pairs: &[Pair],
    ridge: RidgeProfile,
) -> Option<ColorRefinement> {
    let (data, total_w) = prepare_samples(base, pairs);
    solve_with_ridge(&data, total_w, ridge)
}

#[allow(dead_code)]
pub(super) fn estimate(base: &CameraFit, pairs: &[Pair]) -> Option<ColorRefinement> {
    estimate_with_ridge(base, pairs, DEFAULT_RIDGE)
}

pub(super) fn select_regularization(
    base: CameraFit,
    train: &[Pair],
    check: &[Pair],
) -> Option<RidgeProfile> {
    let before = residual(&base, check);
    let (data, total_w) = prepare_samples(&base, train);
    let mut best_err = before * 0.98;
    let mut best_ridge = None;
    for ridge in RIDGE_CANDIDATES {
        let Some(refinement) = solve_with_ridge(&data, total_w, ridge) else {
            continue;
        };
        if refinement.max_abs_coeff() > MAX_STABLE_COEFF as i32 {
            continue;
        }
        let mut candidate = base;
        candidate.color_refinement = Some(refinement);
        let err = residual(&candidate, check);
        if err < best_err {
            best_err = err;
            best_ridge = Some(ridge);
        }
    }
    best_ridge
}

#[allow(dead_code)]
pub(super) fn worth_using(fit: CameraFit, train: &[Pair], check: &[Pair]) -> bool {
    select_regularization(fit, train, check).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_endpoints_and_extrapolation_are_bounded() {
        let correction = ColorRefinement {
            enabled: true,
            coefficients: [[i16::MAX; TERMS]; 3],
        };
        for endpoint in [0., 65535.] {
            let mut rgb = [endpoint; 3];
            correction.apply(rgb, &mut rgb);
            assert_eq!(rgb, [endpoint; 3]);
        }
        let mut rgb = [0.; 3];
        correction.apply([65535., 0., 65535.], &mut rgb);
        assert_eq!(rgb, [LIMIT; 3]);
    }

    #[test]
    fn unseen_colours_must_benefit_and_disabling_restores_the_base() {
        let mut base = super::super::tests::model();
        base.corner_ev = 0.;
        let samples = (0..6000)
            .map(|i: u32| {
                let input = [137, 9277, 2441].map(|a| (2048 + i * a % 60000) as u16);
                let [r, g, b] = input.map(f32::from);
                let shift = (r - g) * (b - g) / 65535.;
                let target = [r + 0.04 * shift, g - 0.03 * shift, b + 0.035 * shift]
                    .map(|v| v.round() as u16);
                (input, target, 0.)
            })
            .collect::<Vec<_>>();
        let (train, check) = samples.split_at(4800);
        let before = residual(&base, check);
        assert!(worth_using(base, train, check));
        base.color_refinement = estimate(&base, train);
        assert!(residual(&base, check) < before * 0.1);
        let saved = toml::to_string(&base).unwrap();
        assert_eq!(toml::from_str::<CameraFit>(&saved).unwrap(), base);
        base.color_refinement.as_mut().unwrap().enabled = false;
        assert_eq!(residual(&base, check), before);
        let incompatible: Vec<_> = check.iter().map(|&(x, _, t)| (x, x, t)).collect();
        assert!(!worth_using(base, train, &incompatible));
    }

    #[test]
    fn regularization_selection_handles_clipped_highlights_without_overfitting() {
        let mut base = super::super::tests::model();
        base.corner_ev = 0.;
        // Mix of valid midtone/skin samples with a real lightness-chroma twist AND
        // 25% clipped white highlights whose linear prediction slightly overshoots 65535.
        let mut samples = Vec::with_capacity(5000);
        for i in 0..5000u32 {
            if i % 4 == 0 {
                // Clipped highlight target; base prediction == 65535 (zero clamped error).
                samples.push(([65535, 65535, 65535], [65535, 65535, 65535], 0.));
                continue;
            }
            let input = [137, 9277, 2441].map(|a| (4096 + (i * a) % 52000) as u16);
            let [r, g, b] = input.map(f32::from);
            let l = (r + 2. * g + b) * (0.25 / 65535.);
            let t = 2. * l - 1.;
            let target = [
                (r + 0.08 * (r - g) * t).clamp(0., 65535.).round() as u16,
                (g - 0.05 * (b - g) * t).clamp(0., 65535.).round() as u16,
                (b + 0.06 * (b - g) * t).clamp(0., 65535.).round() as u16,
            ];
            samples.push((input, target, 0.));
        }
        let (train, rest) = samples.split_at(3000);
        let (check, unseen) = rest.split_at(1000);
        let ridge = select_regularization(base, train, check).expect("should select valid ridge");
        let refinement = estimate_with_ridge(&base, train, ridge).unwrap();
        assert!(refinement.max_abs_coeff() <= MAX_STABLE_COEFF as i32);
        let before = residual(&base, unseen);
        let mut fitted = base;
        fitted.color_refinement = Some(refinement);
        let after = residual(&fitted, unseen);
        assert!(
            after < before * 0.25,
            "unseen error did not drop cleanly: {before} -> {after}"
        );
    }
}
