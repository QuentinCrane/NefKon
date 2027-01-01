//! Prepared exact image-space mappings for local editing and overlays.
//! Geometry is frozen once per input/paint frame, not recomputed at each
//! mesh vertex. Uses the same stage order and arithmetic as the legacy API.
use crate::{catalog::Edits, photo::manual_geometry};

pub struct LocalTransform {
    e: Edits,
    l: f32,
    t: f32,
    cw: f32,
    ch: f32,
    fw: f32,
    s: f32,
    c: f32,
}

impl LocalTransform {
    /// The geometry of the currently shown effective edit and fitted image.
    pub fn new(edits: &Edits, display_aspect: f32) -> Option<Self> {
        if !display_aspect.is_finite() || display_aspect <= 0. {
            return None;
        }
        let e = edits.independent_effective();
        let [l, t, r, b] = e.crop;
        let cw = 1. - l - r;
        let ch = 1. - t - b;
        let fw = display_aspect * ch / cw;
        let (s, c) = e.straighten.to_radians().sin_cos();
        Some(Self {
            e,
            l,
            t,
            cw,
            ch,
            fw,
            s,
            c,
        })
    }

    /// Original EXIF-forward aspect, before crop and quarter turns.
    pub fn source_aspect(&self) -> f32 {
        if self.e.turns.is_multiple_of(2) {
            self.fw
        } else {
            1. / self.fw
        }
    }

    /// Forward mapping produces normalized display coordinates; inverse
    /// mapping returns source coordinates. A clipped or invalid point is None.
    #[inline]
    pub fn map(&self, point: [f32; 2], inverse: bool) -> Option<[f32; 2]> {
        let Self {
            e,
            l,
            t,
            cw,
            ch,
            fw,
            s,
            c,
        } = self;
        let (l, t, cw, ch, fw, s, c) = (*l, *t, *cw, *ch, *fw, *s, *c);
        let fh = 1.;
        let (mut u, mut v) = (point[0], point[1]);
        if inverse {
            u = l + u * cw;
            v = t + v * ch;
            [u, v] = manual_geometry([u, v], e, true);
            let x = (u - 0.5) * fw;
            let y = (v - 0.5) * fh;
            u = (c * x + s * y) / fw + 0.5;
            v = (-s * x + c * y) / fh + 0.5;
            for _ in 0..e.turns {
                (u, v) = (v, 1. - u);
            }
        } else {
            for _ in 0..e.turns {
                (u, v) = (1. - v, u);
            }
            let x = (u - 0.5) * fw;
            let y = (v - 0.5) * fh;
            [u, v] = manual_geometry(
                [(c * x - s * y) / fw + 0.5, (s * x + c * y) / fh + 0.5],
                e,
                false,
            );
            u = (u - l) / cw;
            v = (v - t) / ch;
        }
        ((0.0..=1.).contains(&u) && (0.0..=1.).contains(&v)).then_some([u, v])
    }
}

#[cfg(test)]
fn legacy_position(
    point: [f32; 2],
    edits: &Edits,
    display_aspect: f32,
    inverse: bool,
) -> Option<[f32; 2]> {
    let e = edits.independent_effective();
    if !display_aspect.is_finite() || display_aspect <= 0. {
        return None;
    }
    let [l, t, r, b] = e.crop;
    let cw = 1. - l - r;
    let ch = 1. - t - b;
    let fw = display_aspect * ch / cw;
    let fh = 1.;
    let (s, c) = e.straighten.to_radians().sin_cos();
    let (mut u, mut v) = (point[0], point[1]);
    if inverse {
        u = l + u * cw;
        v = t + v * ch;
        [u, v] = crate::photo::manual_geometry([u, v], &e, true);
        let x = (u - 0.5) * fw;
        let y = (v - 0.5) * fh;
        u = (c * x + s * y) / fw + 0.5;
        v = (-s * x + c * y) / fh + 0.5;
        for _ in 0..e.turns {
            (u, v) = (v, 1. - u);
        }
    } else {
        for _ in 0..e.turns {
            (u, v) = (1. - v, u);
        }
        let x = (u - 0.5) * fw;
        let y = (v - 0.5) * fh;
        [u, v] = crate::photo::manual_geometry(
            [(c * x - s * y) / fw + 0.5, (s * x + c * y) / fh + 0.5],
            &e,
            false,
        );
        u = (u - l) / cw;
        v = (v - t) / ch;
    }
    ((0.0..=1.).contains(&u) && (0.0..=1.).contains(&v)).then_some([u, v])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::masks::{MaskOp, MaskShape};
    fn lens_fit() -> crate::calibration::CameraFit {
        let curve = (0..32u16)
            .map(|i| (i * 2048).to_string())
            .collect::<Vec<_>>()
            .join(",");
        let t = format!(
            "tone = false\ngeometry = true\ncurve = [{curve}]\nmatrix = [[1.0,0.0,0.0],[0.0,1.0,0.0],[0.0,0.0,1.0]]\nradial = [0.07,0.02,0.0]\nhorizontal = 0.6\ncorner_ev = 0.0\n"
        );
        let fit: crate::calibration::CameraFit = toml::from_str(&t).unwrap();
        assert!(fit.valid());
        fit
    }
    #[test]
    fn prepared_mapping_matches_old_geometry_at_every_sample() {
        let mut masked = Edits::default();
        let l = masked.masks.add_layer().unwrap();
        masked.masks.layers[l].adjustments.ev = 0.7;
        masked
            .masks
            .push_stroke(
                l,
                MaskOp::Add,
                &[[9000, 15000], [32000, 41000], [42000, 20000]],
                0.05,
                0.6,
                0.9,
            )
            .unwrap();
        masked
            .masks
            .push_component(
                l,
                MaskOp::Subtract,
                MaskShape::Radial {
                    center: [0.4, 0.6],
                    radii: [0.2, 0.12],
                    feather: 0.4,
                },
            )
            .unwrap();
        let warp = Edits {
            turns: 3,
            crop: [0.04, 0.10, 0.12, 0.03],
            straighten: -6.2,
            perspective: [0.13, -0.2],
            distortion: -0.18,
            camera_fit: Some(lens_fit()),
            ..masked
        };
        let variants = [
            Edits::default(),
            masked,
            warp,
            Edits {
                disabled_groups: 16,
                ..warp
            },
            Edits {
                bypass: true,
                ..warp
            },
        ];
        for e in variants {
            for aspect in [0.65, 1., 1.47, 3.2] {
                let p = LocalTransform::new(&e, aspect).unwrap();
                for y in 0..=40 {
                    for x in 0..=40 {
                        let point = [x as f32 / 40., y as f32 / 40.];
                        for inverse in [false, true] {
                            assert_eq!(
                                p.map(point, inverse),
                                legacy_position(point, &e, aspect, inverse)
                            );
                        }
                    }
                }
            }
        }
        for aspect in [0., -1., f32::NAN, f32::INFINITY] {
            assert!(LocalTransform::new(&warp, aspect).is_none());
            assert!(legacy_position([0.5, 0.5], &warp, aspect, false).is_none());
        }
    }
}
