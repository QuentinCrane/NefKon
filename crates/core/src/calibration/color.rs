//! A single colour matrix cannot vary its response with lightness or hue.
//! Estimate a small, global correction in opponent coordinates. Only the
//! coefficients survive estimation, never pixel positions or image patches.
use super::{CameraFit, Pair, System, adjusted, dot, residual};

const TERMS: usize = 8;
// Bound extrapolation into colours absent from the embedded preview.
const LIMIT: f32 = 3000.;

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
}

pub(super) fn estimate(base: &CameraFit, pairs: &[Pair]) -> Option<ColorRefinement> {
    let data = pairs
        .iter()
        .map(|&(x, y, t)| {
            let p = adjusted(x, t, base.corner_ev).map(|v| base.scalar(v));
            let error: [f32; 3] = std::array::from_fn(|i| f32::from(y[i]) - dot(base.matrix[i], p));
            (basis(p), error)
        })
        .collect::<Vec<_>>();
    let mut coefficients = [[0.; TERMS]; 3];
    for clip in [1500_f32, 750., 375.] {
        let mut equations: [System<TERMS>; 3] = Default::default();
        for &(terms, error) in &data {
            for c in 0..3 {
                let guess: f32 = coefficients[c].iter().zip(terms).map(|(w, x)| w * x).sum();
                let weight = clip / (error[c] - guess).abs().max(clip);
                equations[c].add(terms, error[c], weight);
            }
        }
        for (row, mut eq) in coefficients.iter_mut().zip(equations) {
            // Keep deviations small when colour coverage is sparse. Penalise
            // corrections to the existing linear matrix more than curvature.
            for (i, values) in eq.matrix.iter_mut().enumerate() {
                values[i] += data.len() as f64 * if i < 3 { 0.0006 } else { 0.00012 };
            }
            *row = eq.solve()?;
        }
    }
    Some(ColorRefinement {
        enabled: true,
        coefficients: coefficients.map(|row| row.map(|v| v.round() as i16)),
    })
}

pub(super) fn worth_using(mut fit: CameraFit, train: &[Pair], check: &[Pair]) -> bool {
    let before = residual(&fit, check);
    fit.color_refinement = estimate(&fit, train);
    fit.color_refinement.is_some() && residual(&fit, check) < before * 0.98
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
}
