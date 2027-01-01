//! Quantitative tonal histogram & clipping analysis for independent RAW assist.
//! Never modifies recipes automatically; returns bounded opt-in suggestions.

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ToneAnalysis {
    pub highlight_clip_pct: f32,
    pub shadow_clip_pct: f32,
    pub p02: f32,
    pub p50: f32,
    pub p98: f32,
    pub suggested_ev: f32,
    pub suggested_highlights: f32,
    pub suggested_shadows: f32,
}

pub(super) fn analyze_rgb16(pixels: &[[u16; 3]]) -> Option<ToneAnalysis> {
    if pixels.is_empty() {
        return None;
    }
    let mut hist = [0u64; 256];
    let mut total = 0u64;
    let mut hi_clip = 0u64;
    let mut lo_clip = 0u64;
    let step = (pixels.len() / 65_536).max(1);
    for &[r, g, b] in pixels.iter().step_by(step) {
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        if max_c >= 64_764 {
            hi_clip += 1;
        }
        if min_c <= 771 {
            lo_clip += 1;
        }
        let luma = (0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)) / 257.0;
        let bin = (luma.round() as usize).min(255);
        hist[bin] += 1;
        total += 1;
    }
    if total == 0 {
        return None;
    }
    let percentile = |frac: f64| -> f32 {
        let target = ((total as f64 * frac).ceil() as u64).max(1);
        let mut acc = 0u64;
        for (i, &count) in hist.iter().enumerate() {
            acc += count;
            if acc >= target {
                return i as f32 / 255.0;
            }
        }
        1.0
    };
    let p02 = percentile(0.02);
    let p50 = percentile(0.50);
    let p98 = percentile(0.98);
    let highlight_clip_pct = (hi_clip as f64 * 100.0 / total as f64) as f32;
    let shadow_clip_pct = (lo_clip as f64 * 100.0 / total as f64) as f32;

    // Conservative independent starting guidance targeting balanced midtones (~0.46 sRGB)
    // while avoiding highlight blowout on backlit scenes or over-lifting dark night skies.
    let target_mid = if p98 > 0.90 && p50 < 0.35 {
        0.42
    } else if p50 < 0.25 && p98 < 0.55 {
        0.34
    } else {
        0.46
    };
    let raw_ev = if p50 > 0.03 {
        ((target_mid / p50).log2() * 0.75).clamp(-1.25, 1.25)
    } else {
        0.65
    };
    // Limit positive EV if highlights are already close to clipping.
    let ev_headroom = if highlight_clip_pct > 2.5 {
        0.0f32
    } else if p98 > 0.92 {
        0.25f32
    } else {
        1.25f32
    };
    let suggested_ev = ((raw_ev.min(ev_headroom) * 20.0).round() / 20.0).clamp(-1.25, 1.25);

    let suggested_highlights = if highlight_clip_pct > 1.0 || p98 > 0.93 {
        let strength = ((highlight_clip_pct / 8.0).clamp(0.15, 0.75))
            .max(((p98 - 0.90) * 4.0).clamp(0.0, 0.65));
        -((strength * 20.0).round() / 20.0)
    } else {
        0.0
    };

    let suggested_shadows = if shadow_clip_pct > 4.0 || (p02 < 0.12 && p50 < 0.32) {
        let strength =
            ((shadow_clip_pct / 30.0).clamp(0.15, 0.55)).max(((0.34 - p50) * 1.1).clamp(0.0, 0.45));
        (strength * 20.0).round() / 20.0
    } else {
        0.0
    };

    Some(ToneAnalysis {
        highlight_clip_pct,
        shadow_clip_pct,
        p02,
        p50,
        p98,
        suggested_ev,
        suggested_highlights,
        suggested_shadows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backlit_high_clip_suggests_highlight_recovery_and_no_positive_ev() {
        let mut pixels = vec![[12000u16, 12000, 12000]; 900];
        pixels.extend(std::iter::repeat_n([65500u16, 65500, 65500], 100));
        let a = analyze_rgb16(&pixels).unwrap();
        assert!(a.highlight_clip_pct >= 9.0);
        assert!(a.suggested_ev <= 0.0);
        assert!(a.suggested_highlights <= -0.25);
    }

    #[test]
    fn dark_underexposed_frame_suggests_bounded_lift_and_shadow_recovery() {
        let pixels = vec![[6000u16, 6000, 6000]; 1000];
        let a = analyze_rgb16(&pixels).unwrap();
        assert!(a.suggested_ev > 0.2 && a.suggested_ev <= 1.25);
        assert!(a.suggested_shadows > 0.0 && a.suggested_shadows <= 0.6);
    }

    #[test]
    fn balanced_frame_suggests_near_zero_adjustments() {
        let pixels = vec![[30000u16, 30000, 30000]; 1000];
        let a = analyze_rgb16(&pixels).unwrap();
        assert_eq!(a.highlight_clip_pct, 0.0);
        assert_eq!(a.shadow_clip_pct, 0.0);
        assert!(a.suggested_ev.abs() <= 0.1);
        assert_eq!(a.suggested_highlights, 0.0);
        assert_eq!(a.suggested_shadows, 0.0);
    }
}
