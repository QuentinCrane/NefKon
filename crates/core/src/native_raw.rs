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
pub const PICTURE: [(&str, &str, u8); 12] = [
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
    (e.native_wb as usize) < WB.len()
        && (e.native_picture as usize) < PICTURE.len()
        && (e.native_adl as usize) < ADL.len()
        && (e.native_kelvin == 0 || (e.native_wb != 0 && (2500..=10000).contains(&e.native_kelvin)))
}
pub fn active(e: &Edits) -> bool {
    e.native_wb != 0 || e.native_picture != 0 || e.native_adl != 0
}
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
    if e.native_adl != 0 && e.dynamic_tone == 0. {
        e.dynamic_tone = ADL.get(e.native_adl as usize).map_or(0., |x| x.2);
    }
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
}
