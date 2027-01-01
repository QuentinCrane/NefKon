//! Native detail controls are separate from independent and AI denoising.
use crate::catalog::Edits;
pub const NR: [(&str, &str, f32); 5] = [
    ("拍摄时设定", "", 0.),
    ("关闭", "off", 0.),
    ("低", "low", 0.25),
    ("标准", "normal", 0.5),
    ("高", "high", 0.75),
];
pub const GRAIN: [(&str, &str); 3] = [("小", "small"), ("中", "medium"), ("大", "large")];

pub fn active(e: &Edits) -> bool {
    e.native_nr != 0
        || e.native_dehaze.is_some()
        || e.native_portrait.is_some()
        || e.native_grain.is_some()
}
pub fn valid(e: &Edits) -> bool {
    (e.native_nr as usize) < NR.len()
        && e.native_dehaze.is_none_or(|v| v <= 9)
        && e.native_portrait.is_none_or(|v| {
            v.iter()
                .all(|x| (-3.0..=3.0).contains(x) && (*x * 4. - (*x * 4.).round()).abs() < 0.001)
        })
        && e.native_grain
            .is_none_or(|v| v[0] <= 6 && (v[1] as usize) < GRAIN.len())
}
#[cfg(any(windows, target_os = "macos", test))]
pub(crate) fn request(e: &Edits, buf: &mut String) {
    use std::fmt::Write;
    if e.native_nr != 0 {
        let _ = writeln!(buf, "nr={}", NR[e.native_nr as usize].1);
    }
    if let Some(v) = e.native_dehaze {
        let _ = writeln!(buf, "dehaze={v}");
    }
    if let Some(v) = e.native_portrait {
        let _ = writeln!(buf, "portrait={},{}", v[0], v[1]);
    }
    if let Some(v) = e.native_grain {
        let _ = writeln!(buf, "grain={},{}", v[0], GRAIN[v[1] as usize].1);
    }
}
pub(crate) fn approximate(e: &mut Edits) {
    if e.native_nr != 0 && e.denoise == 0. && e.ai_denoise == 0 && e.raw_denoise == 0 {
        e.denoise = NR.get(e.native_nr as usize).map_or(0., |x| x.2);
    }
    if let Some(v) = e.native_dehaze
        && e.dehaze == 0.
    {
        e.dehaze = f32::from(v) / 9.;
    }
    if let Some(v) = e.native_grain
        && e.grain == 0.
    {
        e.grain = f32::from(v[0]) / 6.;
    }
    // The independent processor has no matching native portrait hue/brightness
    // or native grain-size algorithm; retain the recipe, not false equivalence.
    e.native_nr = 0;
    e.native_dehaze = None;
    e.native_portrait = None;
    e.native_grain = None;
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detail_wire_explicit_zero_and_invalid_ranges() {
        let e = Edits {
            native_nr: 1,
            native_dehaze: Some(0),
            native_portrait: Some([1.25, -0.75]),
            native_grain: Some([4, 2]),
            ..Default::default()
        };
        assert!(valid(&e));
        let mut req = String::new();
        request(&e, &mut req);
        assert_eq!(
            req,
            "nr=off\ndehaze=0\nportrait=1.25,-0.75\ngrain=4,large\n"
        );
        assert!(!valid(&Edits {
            native_dehaze: Some(10),
            ..e
        }));
        assert!(!valid(&Edits {
            native_portrait: Some([0.1, 0.]),
            ..e
        }));
        assert!(!valid(&Edits {
            native_grain: Some([0, 3]),
            ..e
        }));
        let mut fallback = e;
        approximate(&mut fallback);
        assert!(!active(&fallback));
        assert!(active(&e));
        assert_eq!(fallback.raw_denoise, 0);
        assert_eq!(fallback.ai_denoise, 0);
        assert!(!active(&Edits { bypass: true, ..e }.effective()));
    }
}
