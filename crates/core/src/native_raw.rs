//! Stable semantic controls for an explicitly configured native RAW provider.
//! The protocol uses names, not vendor ABI values. Independent approximations
//! are explicitly labelled by engine routing and never claim exact equivalence.
use crate::catalog::Edits;
pub const WB: [(&str, &str, u16); 8] = [
    ("拍摄时设定", "", 0),
    ("自动／色温", "auto", 0),
    ("白炽灯", "incandescent", 3000),
    ("晴天", "daylight", 5200),
    ("阴天", "cloudy", 6000),
    ("背阴", "shade", 7500),
    ("闪光灯", "flash", 5600),
    ("荧光灯", "fluorescent", 4000),
];
pub const PICTURE: [(&str, &str, u8); 13] = [
    ("拍摄时设定", "", 0),
    ("标准", "standard", 0),
    ("自然", "neutral", 4),
    ("鲜艳", "vivid", 2),
    ("单色", "monochrome", 3),
    ("人像", "portrait", 5),
    ("风景", "landscape", 6),
    ("平坦", "flat", 7),
    ("自动", "auto", 0),
    ("丰富色调人像", "rich-portrait", 8),
    ("平坦单色", "flat-mono", 9),
    ("深色调单色", "deep-mono", 10),
    ("灵活颜色", "flexible", 0),
];
pub const ADL: [(&str, &str, f32); 7] = [
    ("拍摄时设定", "", 0.),
    ("关闭", "off", 0.),
    ("低", "low", 0.25),
    ("标准", "normal", 0.5),
    ("高", "high", 0.75),
    ("极高", "extra-high", 1.),
    ("极高 2", "extra-high-2", 1.),
];
pub(crate) fn zero_u8(x: &u8) -> bool {
    *x == 0
}
pub(crate) fn zero_u16(x: &u16) -> bool {
    *x == 0
}
pub fn valid(e: &Edits) -> bool {
    crate::native_detail::valid(e)
        && crate::flexible_color::valid(e)
        && e.native_process <= 2
        && (e.native_tint.is_none() || e.native_wb != 0)
        && e.native_tint.is_none_or(|v| (-12.0..=12.0).contains(&v))
        && e.native_pc_contrast
            .is_none_or(|v| (-3.0..=3.0).contains(&v))
        && e.native_pc_saturation
            .is_none_or(|v| (-3.0..=3.0).contains(&v))
        && e.native_pc_brightness
            .is_none_or(|v| (-1.5..=1.5).contains(&v))
        && e.native_pc_hue.is_none_or(|v| (-3.0..=3.0).contains(&v))
        && e.native_pc_sharpness
            .is_none_or(|v| (-3.0..=9.0).contains(&v))
        && e.native_pc_clarity
            .is_none_or(|v| (-5.0..=5.0).contains(&v))
        && e.native_pc_mid_sharp
            .is_none_or(|v| (-5.0..=5.0).contains(&v))
        && (e.native_wb as usize) < WB.len()
        && (e.native_picture as usize) < PICTURE.len()
        && (e.native_adl as usize) < ADL.len()
        && (e.native_kelvin == 0 || (e.native_wb != 0 && (2500..=10000).contains(&e.native_kelvin)))
}
pub fn active(e: &Edits) -> bool {
    crate::native_detail::active(e)
        || crate::flexible_color::active(e)
        || e.native_wb != 0
        || e.native_picture != 0
        || e.native_adl != 0
        || e.native_process != 0
        || e.native_tint.is_some()
        || e.native_pc_contrast.is_some()
        || e.native_pc_saturation.is_some()
        || e.native_pc_brightness.is_some()
        || e.native_pc_hue.is_some()
        || e.native_pc_sharpness.is_some()
        || e.native_pc_clarity.is_some()
        || e.native_pc_mid_sharp.is_some()
}
#[cfg(any(windows, target_os = "macos", test))]
pub(crate) fn request(e: &Edits) -> crate::Result<String> {
    if !valid(e) {
        return Err("invalid native RAW controls".into());
    }
    let mut req = String::new();
    if e.native_wb != 0 {
        req.push_str(&format!(
            "wb={}\nkelvin={}\n",
            WB[e.native_wb as usize].1, e.native_kelvin
        ));
    }
    if e.native_picture != 0 {
        req.push_str(&format!(
            "picture={}\n",
            PICTURE[e.native_picture as usize].1
        ));
    }
    if e.native_adl != 0 {
        req.push_str(&format!("adl={}\n", ADL[e.native_adl as usize].1));
    }
    if e.native_process != 0 {
        req.push_str(if e.native_process == 1 {
            "process=latest\n"
        } else {
            "process=camera\n"
        });
    }
    if let Some(v) = e.native_tint {
        req.push_str(&format!("tint={v}\n"));
    }
    if let Some(v) = e.native_pc_contrast {
        req.push_str(&format!("pc-contrast={v}\n"));
    }
    if let Some(v) = e.native_pc_saturation {
        req.push_str(&format!("pc-saturation={v}\n"));
    }
    if let Some(v) = e.native_pc_brightness {
        req.push_str(&format!("pc-brightness={v}\n"));
    }
    if let Some(v) = e.native_pc_hue {
        req.push_str(&format!("pc-hue={v}\n"));
    }
    if let Some(v) = e.native_pc_sharpness {
        req.push_str(&format!("pc-sharpness={v}\n"));
    }
    if let Some(v) = e.native_pc_clarity {
        req.push_str(&format!("pc-clarity={v}\n"));
    }
    if let Some(v) = e.native_pc_mid_sharp {
        req.push_str(&format!("pc-mid-sharp={v}\n"));
    }
    crate::native_detail::request(e, &mut req);
    crate::flexible_color::request(e, &mut req);
    Ok(req)
}
/// Preserve explicit independent edits on a mixed recipe rather than silently
/// replacing them. This is a fallback approximation, not a native algorithm.
pub(crate) fn approximate(mut e: Edits) -> Edits {
    if e.native_wb != 0 && e.wb_kelvin == 0 && e.wb_preset == 0 && e.warmth == 0. && e.tint == 0. {
        let def = WB.get(e.native_wb as usize).map_or(0, |x| x.2);
        e.wb_kelvin = if e.native_kelvin != 0 {
            e.native_kelvin
        } else {
            def
        };
    }
    if e.native_picture != 0 && e.style == 0 {
        e.style = PICTURE.get(e.native_picture as usize).map_or(0, |x| x.2);
    }
    if e.native_adl != 0 {
        let native = ADL.get(e.native_adl as usize).map_or(0., |x| x.2);
        if e.dynamic_tone_explicit {
            // Two authored stages share a bounded independent approximation.
            // Retain the native baseline and use only its remaining headroom.
            e.dynamic_tone = native + (1. - native) * e.dynamic_tone;
        } else if e.dynamic_tone == 0. {
            // Exact historic interpretation for recipes authored before the
            // independent/native controls were disambiguated.
            e.dynamic_tone = native;
        }
    }
    e.dynamic_tone_explicit = false;
    if let Some(v) = e.native_tint
        && e.tint == 0.
    {
        e.tint = v / 12.0;
    }
    if let Some(v) = e.native_pc_contrast
        && e.contrast == 0.
    {
        e.contrast = v / 3.0;
    }
    if let Some(v) = e.native_pc_saturation
        && e.saturation == 0.
    {
        e.saturation = v / 3.0;
    }
    if let Some(v) = e.native_pc_brightness
        && e.brightness == 0.
    {
        e.brightness = v / 1.5;
    }
    if let Some(v) = e.native_pc_hue
        && e.hue == 0.
    {
        e.hue = v / 0.1;
    }
    if let Some(v) = e.native_pc_sharpness
        && e.sharpness == 0.
    {
        e.sharpness = v / 3.0;
    }
    if let Some(v) = e.native_pc_clarity
        && e.clarity == 0.
    {
        e.clarity = v / 5.0;
    }
    if let Some(v) = e.native_pc_mid_sharp
        && e.mid_sharp == 0.
    {
        e.mid_sharp = v / 5.0;
    }
    crate::native_detail::approximate(&mut e);
    crate::flexible_color::approximate(&mut e);
    e.native_process = 0;
    e.native_tint = None;
    e.native_pc_contrast = None;
    e.native_pc_saturation = None;
    e.native_pc_brightness = None;
    e.native_pc_hue = None;
    e.native_pc_sharpness = None;
    e.native_pc_clarity = None;
    e.native_pc_mid_sharp = None;
    e.native_wb = 0;
    e.native_kelvin = 0;
    e.native_picture = 0;
    e.native_adl = 0;
    e
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_advanced_preserves_explicit_zero_and_rejects_invalid_values() {
        let e = Edits {
            native_process: 1,
            native_wb: 3,
            native_tint: Some(0.0),
            native_pc_contrast: Some(1.25),
            native_pc_sharpness: Some(5.5),
            ..Default::default()
        };
        assert!(valid(&e));
        assert!(active(&e));
        let req = request(&e).unwrap();
        assert!(req.contains("process=latest\n"));
        assert!(req.contains("tint=0\n"));
        assert!(req.contains("pc-contrast=1.25\n"));
        assert!(!req.contains("pc-saturation"));
        assert_eq!(approximate(e).native_pc_contrast, None);
        assert!(!active(&approximate(e)));
        assert!(!valid(&Edits {
            native_tint: Some(0.),
            ..Default::default()
        }));
        assert!(!valid(&Edits {
            native_pc_sharpness: Some(f32::NAN),
            ..Default::default()
        }));
        let disabled = Edits {
            disabled_groups: 3,
            ..e
        }
        .effective();
        assert!(!active(&disabled));
    }
    #[test]
    fn native_parameters_are_not_confused_with_independent_ids() {
        let e = Edits {
            native_wb: 3,
            native_kelvin: 6000,
            native_picture: 3,
            native_adl: 4,
            ..Default::default()
        };
        assert!(valid(&e));
        assert_eq!(
            request(&e).unwrap(),
            "wb=daylight\nkelvin=6000\npicture=vivid\nadl=high\n"
        );
        assert_eq!(e.style, 0);
        assert_eq!(e.dynamic_tone, 0.);
        let a = approximate(e);
        assert_eq!(a.wb_kelvin, 6000);
        assert_eq!(a.style, 2);
        assert_eq!(a.dynamic_tone, 0.75);
        assert!(!active(&a));
        assert!(!valid(&Edits {
            native_picture: 255,
            ..Default::default()
        }));
    }
    #[test]
    fn separate_dynamic_balance_keeps_native_adl_and_legacy_output() {
        let legacy = Edits {
            native_adl: 3,
            dynamic_tone: 0.5,
            ..Default::default()
        };
        let old_default = Edits {
            dynamic_tone: 0.,
            ..legacy
        };
        assert_eq!(approximate(legacy).dynamic_tone, 0.5);
        assert_eq!(approximate(old_default).dynamic_tone, 0.5);
        let explicit = Edits {
            dynamic_tone_explicit: true,
            ..legacy
        };
        assert_eq!(approximate(explicit).dynamic_tone, 0.75);
        assert!(!approximate(explicit).dynamic_tone_explicit);
        assert_eq!(
            approximate(Edits {
                dynamic_tone: 0.,
                ..explicit
            })
            .dynamic_tone,
            0.5
        );
        assert_eq!(
            approximate(Edits {
                native_adl: 1,
                ..explicit
            })
            .dynamic_tone,
            0.5
        );
        assert_eq!(
            approximate(Edits {
                native_adl: 5,
                dynamic_tone: 1.,
                ..explicit
            })
            .dynamic_tone,
            1.
        );
        let input = image::DynamicImage::ImageRgb16(image::ImageBuffer::from_fn(128, 8, |x, _| {
            image::Rgb([x as u16 * 500, x as u16 * 480, x as u16 * 490])
        }));
        let first = crate::render::adjust_rgb(input.clone(), &old_default).unwrap();
        let old = crate::render::adjust_rgb(input.clone(), &legacy).unwrap();
        let new = crate::render::adjust_rgb(input, &explicit).unwrap();
        assert_eq!(first, old);
        assert_ne!(new, old);
        assert_eq!(explicit.native_adl, 3);
    }
}
