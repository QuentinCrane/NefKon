//! Native Flexible Color recipe and semantic wire format, independent of SDK ABI.
use crate::catalog::Edits;

pub const TONE_LABELS: [&str; 6] = ["对比度", "高光", "阴影", "白色色阶", "黑色色阶", "饱和度"];
pub const MIX_LABELS: [&str; 8] = ["红", "橙", "黄", "绿", "青", "蓝", "紫", "洋红"];
pub const GRADE_LABELS: [&str; 3] = ["阴影", "中间色调", "亮部"];
pub const SHARED_DEFAULT: [i16; 2] = [50, 0];
pub fn active(e: &Edits) -> bool {
    e.native_flex_tone.is_some()
        || e.native_flex_mixer.is_some()
        || e.native_flex_grading.is_some()
        || e.native_flex_shared.is_some()
}
pub fn clear(e: &mut Edits) {
    e.native_flex_tone = None;
    e.native_flex_mixer = None;
    e.native_flex_grading = None;
    e.native_flex_shared = None;
}
pub fn valid(e: &Edits) -> bool {
    e.native_flex_tone
        .is_none_or(|v| v.iter().all(|x| (-100..=100).contains(x)))
        && e.native_flex_mixer
            .is_none_or(|v| v.iter().all(|x| (-100..=100).contains(x)))
        && e.native_flex_grading.is_none_or(|v| {
            v.as_chunks::<3>().0.iter().all(|r| {
                (0..=359).contains(&r[0])
                    && (0..=100).contains(&r[1])
                    && (-100..=100).contains(&r[2])
            })
        })
        && e.native_flex_shared
            .is_none_or(|v| (0..=100).contains(&v[0]) && (-100..=100).contains(&v[1]))
}
#[cfg(any(windows, target_os = "macos", test))]
pub(crate) fn request(e: &Edits, buf: &mut String) {
    fn field<const N: usize>(buf: &mut String, k: &str, value: Option<[i16; N]>) {
        use std::fmt::Write;
        if let Some(v) = value {
            let _ = write!(buf, "{k}=");
            for (i, x) in v.iter().enumerate() {
                if i > 0 {
                    buf.push(',');
                }
                let _ = write!(buf, "{x}");
            }
            buf.push('\n');
        }
    }
    field(buf, "flex-tone", e.native_flex_tone);
    field(buf, "flex-mixer", e.native_flex_mixer);
    field(buf, "flex-grading", e.native_flex_grading);
    field(buf, "flex-shared", e.native_flex_shared);
}
pub(crate) fn approximate(e: &mut Edits) {
    // No color-band/grading equivalent exists in the independent renderer;
    // preserve exact recipe, but the working fallback approximates only tone.
    if let Some(v) = e.native_flex_tone {
        if e.contrast == 0. {
            e.contrast = f32::from(v[0]) / 100.;
        }
        if e.highlights == 0. {
            e.highlights = f32::from(v[1]) / 100.;
        }
        if e.shadows == 0. {
            e.shadows = f32::from(v[2]) / 100.;
        }
        if e.tone_ends == [0.; 2] {
            e.tone_ends = [f32::from(v[4]) / 100., f32::from(v[3]) / 100.];
        }
        if e.saturation == 0. {
            e.saturation = f32::from(v[5]) / 100.;
        }
    }
    clear(e);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flexible_validation_defaults_and_wire() {
        let e = Edits {
            native_process: 1,
            native_picture: 12,
            native_flex_mixer: Some([0; 24]),
            native_flex_grading: Some([0, 0, 0, 205, 24, -7, 359, 100, -100]),
            native_flex_shared: Some(SHARED_DEFAULT),
            ..Default::default()
        };
        assert!(valid(&e));
        let mut req = String::new();
        request(&e, &mut req);
        assert!(req.contains("flex-shared=50,0\n"));
        assert!(req.contains("flex-grading=0,0,0,205,24,-7,359,100,-100\n"));
        assert!(!req.contains("flex-tone"));
        assert!(!valid(&Edits {
            native_flex_shared: Some([101, 0]),
            ..e
        }));
        let disabled = Edits {
            disabled_groups: 1,
            ..e
        }
        .effective();
        assert!(!active(&disabled));
        let mut copy = e;
        approximate(&mut copy);
        assert!(!active(&copy));
        assert!(active(&e));
    }
}
