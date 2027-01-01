//! Bounded, independent photographic Auto adjustment. It recommends ordinary
//! authored slider values instead of a destructive filter or a black-box model.
//! The caller supplies the selected engine's working sRGB16 analysis preview.
use crate::{Rgb16, catalog::Edits, render};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AutoTone {
    pub ev: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub tone_ends: [f32; 2], // [black, white]
    pub saturation: f32,
    pub color_boost: f32,
}

pub fn can_apply(edit: &Edits) -> bool {
    !edit.bypass && edit.disabled_groups & 5 == 0
}
fn monochromatic(edit: &Edits) -> bool {
    edit.monochrome
        || crate::looks::get(edit.style).monochrome
        || (edit.style == 0
            && crate::native_raw::PICTURE
                .get(usize::from(edit.native_picture))
                .is_some_and(|p| crate::looks::get(p.2).monochrome))
}

/// Clear exactly the adjusted sliders for a repeatable absolute recommendation.
/// Preserve the actual engine/camera baseline, white balance, treatment, curves,
/// crop and other authored global settings. Local retouch/masks and artistic
/// edge-darkening/grain must not drive a global correction; omit them only in
/// this temporary analysis recipe (the original is never changed).
pub fn analysis_recipe(mut edit: Edits) -> Edits {
    edit.ev = 0.;
    edit.contrast = 0.;
    edit.highlights = 0.;
    edit.shadows = 0.;
    edit.tone_ends = [0.; 2];
    if !monochromatic(&edit) {
        edit.saturation = 0.;
        edit.color_boost = 0.;
    }
    edit.local = Default::default();
    edit.patches = Default::default();
    edit.masks = Default::default();
    edit.vignette = 0.;
    edit.grain = 0.;
    edit.grain_seed = 0;
    edit
}

/// Apply one absolute transaction while retaining every unrelated authored field.
/// Color sliders remain untouched while the photo has a monochromatic treatment.
pub fn apply(mut edit: Edits, auto: AutoTone) -> Edits {
    if !can_apply(&edit) || !auto.valid() {
        return edit;
    }
    edit.ev = auto.ev;
    edit.contrast = auto.contrast;
    edit.highlights = auto.highlights;
    edit.shadows = auto.shadows;
    edit.tone_ends = auto.tone_ends;
    if !monochromatic(&edit) {
        edit.saturation = auto.saturation;
        edit.color_boost = auto.color_boost;
    }
    edit
}
impl AutoTone {
    fn valid(self) -> bool {
        (-5.0..=5.0).contains(&self.ev)
            && [
                self.contrast,
                self.highlights,
                self.shadows,
                self.tone_ends[0],
                self.tone_ends[1],
                self.saturation,
                self.color_boost,
            ]
            .into_iter()
            .all(|v| (-1.0..=1.0).contains(&v))
    }
}

const BINS: usize = 1024;
const MAX_SAMPLES: usize = 32_768;
const PREDICT_SAMPLES: usize = 4096;
const HIGH_CLIP: u16 = 64880;
const LOW_CLIP: u16 = 655;

#[derive(Clone, Copy, Debug)]
struct Stats {
    p02: f32,
    p05: f32,
    p10: f32,
    p50: f32,
    p90: f32,
    p95: f32,
    p98: f32,
    peak98: f32,
    hi: f32,
    lo: f32,
    chroma50: f32,
    chroma90: f32,
    colored: f32,
    skin_like: f32,
}
fn ratio(count: usize, total: usize) -> f32 {
    count as f32 / total.max(1) as f32
}
fn hist_code(v: f32) -> usize {
    ((v.clamp(0., 1.) * (BINS - 1) as f32).round() as usize).min(BINS - 1)
}
fn quantile(hist: &[u32; BINS], total: usize, q: f32) -> f32 {
    let wanted = ((total as f32 * q).ceil() as u32).max(1);
    let mut sum = 0;
    for (index, count) in hist.iter().enumerate() {
        sum += count;
        if sum >= wanted {
            return index as f32 / (BINS - 1) as f32;
        }
    }
    1.
}
fn stats(pixels: &[[u16; 3]]) -> Option<Stats> {
    if pixels.is_empty() {
        return None;
    }
    let linear = render::linear_table();
    let mut tone = [0u32; BINS];
    let mut peak = [0u32; BINS];
    let mut chroma = [0u32; BINS];
    let (mut hi, mut lo, mut colored, mut skin_like) = (0, 0, 0, 0);
    for &pixel in pixels {
        let maximum = *pixel.iter().max().unwrap();
        let minimum = *pixel.iter().min().unwrap();
        hi += usize::from(maximum >= HIGH_CLIP);
        lo += usize::from(maximum <= LOW_CLIP);
        let [r, g, b] = pixel.map(|v| linear[usize::from(v)]);
        let y = f32::from(render::srgb(0.2126 * r + 0.7152 * g + 0.0722 * b)) / 65535.;
        tone[hist_code(y)] += 1;
        peak[hist_code(f32::from(maximum) / 65535.)] += 1;
        let c = f32::from(maximum - minimum) / 65535.;
        chroma[hist_code(c)] += 1;
        colored += usize::from(c > 0.035);
        // This is only a conservative warm-color proxy to avoid boosting skin
        // or warm portraits aggressively; no face detection is claimed.
        skin_like += usize::from(
            pixel[0] >= pixel[1]
                && pixel[1] >= pixel[2]
                && c > 0.04
                && c < 0.40
                && y > 0.12
                && y < 0.88,
        );
    }
    let n = pixels.len();
    let q = |x| quantile(&tone, n, x);
    Some(Stats {
        p02: q(0.02),
        p05: q(0.05),
        p10: q(0.10),
        p50: q(0.50),
        p90: q(0.90),
        p95: q(0.95),
        p98: q(0.98),
        peak98: quantile(&peak, n, 0.98),
        hi: ratio(hi, n),
        lo: ratio(lo, n),
        chroma50: quantile(&chroma, n, 0.5),
        chroma90: quantile(&chroma, n, 0.9),
        colored: ratio(colored, n),
        skin_like: ratio(skin_like, n),
    })
}
fn linear_code(x: f32) -> f32 {
    render::linear_table()[(x.clamp(0., 1.) * 65535.).round() as usize]
}
fn round_to(x: f32, step: f32) -> f32 {
    (x / step).round() * step
}
fn clipped(pixels: &[[u16; 3]]) -> (f32, f32) {
    let mut hi = 0;
    let mut lo = 0;
    for p in pixels {
        let m = p[0].max(p[1]).max(p[2]);
        hi += usize::from(m >= HIGH_CLIP);
        lo += usize::from(m <= LOW_CLIP);
    }
    (ratio(hi, pixels.len()), ratio(lo, pixels.len()))
}
// Evaluate the proposed sliders through the real shared independent renderer,
// on a separate tiny sample. This guards clipping in the actual raster math
// rather than assuming an Adobe curve or stretching histogram extremes.
fn predicted_clip(pixels: &[[u16; 3]], tone: AutoTone) -> Option<(f32, f32)> {
    let data = pixels
        .iter()
        .flat_map(|p| p.iter().copied())
        .collect::<Vec<_>>();
    let image = Rgb16::from_raw(pixels.len() as u32, 1, data)?;
    let edits = apply(Edits::default(), tone);
    let output = render::adjust_rgb(image::DynamicImage::ImageRgb16(image), &edits)
        .ok()?
        .into_rgb16();
    Some(clipped(output.as_raw().as_chunks::<3>().0))
}
fn protect_clipping(sample: &[[u16; 3]], mut tone: AutoTone) -> AutoTone {
    let (base_high, base_low) = clipped(sample);
    // Tiny quantile sampling tolerance: at most 0.25 percentage point of new
    // near-white/near-black pixels. Intentional existing clipping is not forced
    // gray; sensor headroom cannot be inferred from already clipped RGB alone.
    let tolerance = 0.0025;
    for _ in 0..3 {
        let Some((high, low)) = predicted_clip(sample, tone) else {
            return AutoTone::default();
        };
        let high_bad = high > base_high + tolerance;
        let low_bad = low > base_low + tolerance;
        if !high_bad && !low_bad {
            return tone;
        }
        if high_bad {
            tone.tone_ends[1] = tone.tone_ends[1].min(0.);
            tone.ev = if tone.ev > 0. {
                round_to(tone.ev * 0.5, 0.05)
            } else {
                tone.ev
            };
            tone.saturation = tone.saturation.min(0.);
            tone.color_boost = 0.;
        }
        if low_bad {
            tone.tone_ends[0] = tone.tone_ends[0].max(0.);
            tone.ev = if tone.ev < 0. {
                round_to(tone.ev * 0.5, 0.05)
            } else {
                tone.ev
            };
        }
        tone.contrast = tone.contrast.min(0.);
    }
    let Some((high, low)) = predicted_clip(sample, tone) else {
        return AutoTone::default();
    };
    if high > base_high + tolerance || low > base_low + tolerance {
        // A safe scene-aware fallback; no automatic endpoint or color clipping.
        tone.ev = 0.;
        tone.contrast = 0.;
        tone.tone_ends = [0.; 2];
        tone.saturation = 0.;
        tone.color_boost = 0.;
        if predicted_clip(sample, tone)
            .is_none_or(|(h, l)| h > base_high + tolerance || l > base_low + tolerance)
        {
            return AutoTone::default();
        }
    }
    tone
}

/// Estimate bounded absolute ordinary sliders from content statistics. Sampling
/// is deterministic and uniform, capped at 32,768 pixels; no ML runtime or
/// full-frame histogram buffer is needed. Scene-aware priors preserve night,
/// high-key and low-dynamic-range intent rather than normalizing every scene.
pub fn recommend(pixels: &[[u16; 3]]) -> Option<AutoTone> {
    if pixels.is_empty() {
        return None;
    }
    let step = pixels.len().div_ceil(MAX_SAMPLES).max(1);
    let sample = pixels.iter().step_by(step).copied().collect::<Vec<_>>();
    let s = stats(&sample)?;
    let spread = s.p95 - s.p05;
    if spread < 0.003 && (s.p50 < 0.02 || s.p50 > 0.98) {
        return Some(AutoTone::default());
    }
    let night = s.p50 < 0.24 && s.p90 < 0.48;
    let high_key = s.p10 > 0.38 && s.p50 > 0.66;
    let backlit = s.p98 > 0.85 && s.p50 < 0.36;
    let target_mid = if night {
        0.28
    } else if high_key {
        0.68
    } else if backlit {
        0.40
    } else {
        0.46
    };
    let ratio = (linear_code(target_mid).max(0.0001) / linear_code(s.p50).max(0.0001)).log2();
    let mut ev = (ratio * 0.62).clamp(-1.25, if night { 0.9 } else { 1.35 });
    if ev > 0. {
        let head = (linear_code(0.985) / linear_code(s.peak98).max(0.0001)).log2();
        ev = ev.min((head + 0.12).clamp(0., 1.35));
        if s.hi > 0.01 {
            ev = ev.min(0.10);
        }
    }
    if high_key {
        ev = ev.max(-0.55);
    }
    let shadows = if night {
        ((0.19 - s.p05).max(0.) * 1.45 + s.lo * 0.10).clamp(0., 0.24)
    } else if backlit || s.p50 < 0.40 {
        ((0.16 - s.p05).max(0.) * 2.3 + (0.40 - s.p50).max(0.) * 0.65 + s.lo * 0.2).clamp(0., 0.62)
    } else {
        0.
    };
    let highlights = if s.p98 > 0.90 || s.hi > 0.005 {
        -((s.p98 - 0.88).max(0.) * 2.2 + s.hi * 1.5).clamp(0.08, 0.70)
    } else {
        0.
    };
    // Do not manufacture contrast in uniformly foggy or intentionally dark
    // frames. On moderate scenes the existing contrast slider is enough.
    let contrast = if spread < 0.045 || night || high_key {
        0.
    } else if spread < 0.65 {
        ((0.65 - spread) * 0.48).clamp(0., 0.24)
    } else if spread > 0.82 {
        -((spread - 0.82) * 0.65).clamp(0., 0.15)
    } else {
        0.
    };
    let black = if !night && !high_key && spread > 0.12 && s.p02 > 0.065 {
        -(s.p02 * 0.48 / 0.24).min(0.25)
    } else {
        0.
    };
    let white = if !night && !high_key && spread > 0.12 && s.p98 < 0.84 && s.hi < 0.001 && ev < 0.3
    {
        ((0.91 - s.p98) * 0.35 / 0.24).min(0.25)
    } else {
        0.
    };
    let saturation = if s.chroma90 > 0.78 {
        -(s.chroma90 - 0.78).min(0.12)
    } else {
        0.
    };
    let color_boost =
        if s.colored > 0.12 && s.chroma50 > 0.025 && s.chroma50 < 0.20 && s.skin_like < 0.40 {
            ((0.20 - s.chroma50) * 0.7).min(0.14)
        } else {
            0.
        };
    let tone = AutoTone {
        ev: round_to(ev, 0.05).clamp(-1.25, if night { 0.9 } else { 1.35 }),
        contrast: round_to(contrast, 0.01),
        highlights: round_to(highlights, 0.01),
        shadows: round_to(shadows, 0.01),
        tone_ends: [round_to(black, 0.01), round_to(white, 0.01)],
        saturation: round_to(saturation, 0.01),
        color_boost: round_to(color_boost, 0.01),
    };
    let predict_step = sample.len().div_ceil(PREDICT_SAMPLES).max(1);
    let prediction = sample
        .iter()
        .step_by(predict_step)
        .copied()
        .collect::<Vec<_>>();
    Some(protect_clipping(&prediction, tone))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn gradient(low: u16, high: u16) -> Vec<[u16; 3]> {
        (0..4096)
            .map(|i| {
                let v = (u32::from(low) + (u32::from(high - low) * i / 4095)) as u16;
                [v; 3]
            })
            .collect()
    }
    #[test]
    fn flat_clipped_and_balanced_are_not_normalized_aggressively() {
        assert_eq!(recommend(&[[0; 3]; 64]), Some(AutoTone::default()));
        assert_eq!(recommend(&[[65535; 3]; 64]), Some(AutoTone::default()));
        let neutral = recommend(&[[30000; 3]; 512]).unwrap();
        assert!(neutral.ev.abs() <= 0.1 && neutral.contrast == 0. && neutral.color_boost == 0.);
        let high_key = recommend(&gradient(41000, 61000)).unwrap();
        assert!(high_key.ev >= -0.55 && high_key.tone_ends == [0.; 2]);
    }
    #[test]
    fn dark_and_backlit_recommendations_protect_clipping() {
        let dark = gradient(3500, 25000);
        let a = recommend(&dark).unwrap();
        assert!(a.ev > 0. && a.ev <= 0.9 && a.shadows > 0. && a.tone_ends[1] == 0.);
        let mut backlit = gradient(1600, 20500);
        backlit.extend(std::iter::repeat_n([65000; 3], 512));
        let b = recommend(&backlit).unwrap();
        assert!(b.ev <= 0.10 && b.highlights < 0. && b.shadows > 0.);
        for (pixels, tone) in [(&dark, a), (&backlit, b)] {
            let (h, l) = clipped(pixels);
            let (ph, pl) = predicted_clip(pixels, tone).unwrap();
            assert!(ph <= h + 0.0025 && pl <= l + 0.0025);
        }
    }
    #[test]
    fn auto_transaction_is_absolute_and_preserves_unrelated_edits() {
        let mut old = Edits {
            ev: -2.,
            contrast: 0.4,
            highlights: 0.2,
            shadows: 0.1,
            style: 5,
            warmth: 0.25,
            tone_ends: [0.25, -0.1],
            crop: [0.1, 0., 0., 0.],
            rating: 4,
            native_adl: 3,
            dynamic_tone: 0.25,
            dynamic_tone_explicit: true,
            ..Default::default()
        };
        old.bw_mix[0] = 0.5;
        let suggestion = recommend(&gradient(3000, 45000)).unwrap();
        let changed = apply(old, suggestion);
        assert_eq!(apply(changed, suggestion), changed);
        assert_eq!(analysis_recipe(old), analysis_recipe(changed));
        assert_eq!(changed.warmth, old.warmth);
        assert_eq!(changed.style, old.style);
        assert_eq!(changed.crop, old.crop);
        assert_eq!(changed.rating, old.rating);
        assert_eq!(changed.bw_mix, old.bw_mix);
        assert_eq!(changed.native_adl, old.native_adl);
        assert_eq!(changed.dynamic_tone, old.dynamic_tone);
        let mono = Edits {
            monochrome: true,
            saturation: 0.7,
            color_boost: -0.2,
            ..old
        };
        let after = apply(mono, suggestion);
        assert_eq!(after.saturation, mono.saturation);
        assert_eq!(after.color_boost, mono.color_boost);
        assert!(after.monochrome);
        let bypass = Edits {
            bypass: true,
            ..old
        };
        assert_eq!(apply(bypass, suggestion), bypass);
        assert!(changed.validate().is_ok());
    }
}
