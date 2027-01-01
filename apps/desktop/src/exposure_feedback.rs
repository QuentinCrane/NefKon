//! Transient fitted-view feedback for a slow externally developed RAW.
//! Does not change the recipe, histogram, original frame, or final result.
use eframe::egui::{Color32, ColorImage};
use nefkon_core::catalog::Edits;

pub(super) fn delta(before: Edits, after: Edits) -> Option<f32> {
    let before = before.effective().appearance();
    let mut after = after.effective().appearance();
    let delta = after.ev - before.ev;
    after.ev = before.ev;
    (after == before && delta.is_finite() && delta.abs() > 0.0001 && delta.abs() <= 0.5)
        .then_some(delta)
}

pub(super) fn image(src: &ColorImage, delta: f32) -> ColorImage {
    let [w, h] = src.size;
    let scale = (640_f32 / w.max(h).max(1) as f32).min(1.);
    let ow = ((w as f32 * scale).round() as usize).max(1);
    let oh = ((h as f32 * scale).round() as usize).max(1);
    let gain = delta.exp2();
    let lut: [u8; 256] = std::array::from_fn(|i| {
        let v = i as f32 / 255.;
        let lin = if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        };
        let lin = (lin * gain).clamp(0., 1.);
        let v = if lin <= 0.0031308 {
            12.92 * lin
        } else {
            1.055 * lin.powf(1. / 2.4) - 0.055
        };
        (255. * v).round().clamp(0., 255.) as u8
    });
    let pixels = (0..oh)
        .flat_map(|y| {
            let yy = ((2 * y + 1) * h / (2 * oh)).min(h - 1);
            (0..ow).map(move |x| {
                let c = src.pixels[yy * w + ((2 * x + 1) * w / (2 * ow)).min(w - 1)];
                Color32::from_rgb(
                    lut[c.r() as usize],
                    lut[c.g() as usize],
                    lut[c.b() as usize],
                )
            })
        })
        .collect();
    ColorImage::new([ow, oh], pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_exposure_change_qualifies_and_feedback_is_bounded() {
        let before = Edits::default();
        let after = Edits { ev: 0.5, ..before };
        assert_eq!(delta(before, after), Some(0.5));
        assert_eq!(
            delta(
                before,
                Edits {
                    ev: 1.,
                    contrast: 10.,
                    ..before
                }
            ),
            None
        );
        assert_eq!(delta(before, before), None);
        assert_eq!(delta(before, Edits { ev: 1.5, ..before }), None);
        let source = ColorImage::filled([2000, 1000], Color32::from_gray(100));
        let brighter = image(&source, 1.);
        let darker = image(&source, -1.);
        assert_eq!(brighter.size, [640, 320]);
        assert!(brighter.pixels[0].r() > 100 && darker.pixels[0].r() < 100);
        assert_eq!(source.pixels[0].r(), 100);
    }
}
