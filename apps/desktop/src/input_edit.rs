//! The UI describes the input domain rather than pretending rendered RGB
//! retains an adjustable sensor exposure or a camera white-balance setting.
use nefkon_core::decode;
use std::path::Path;

#[derive(Clone, Copy)]
pub(super) struct ExposurePresentation {
    pub label: &'static str,
    pub key: &'static str,
    pub range: f32,
    pub factor: f32,
    pub step: f32,
}
impl ExposurePresentation {
    pub(super) fn for_raw(raw: bool) -> Self {
        if raw {
            Self {
                label: "曝光度",
                key: "EV",
                range: 5.,
                factor: 1.,
                step: 0.01,
            }
        } else {
            // Same non-destructive logarithmic gain in the existing recipe.
            // Present it as relative post-processing (-100..100), not capture EV.
            Self {
                label: "后期曝光",
                key: "后期曝光",
                range: 100.,
                factor: 20.,
                step: 0.2,
            }
        }
    }
}
pub(super) fn exposure_caption(path: &Path, amount: f32) -> String {
    if decode::is_raw(path) {
        format!("{amount:+.2} EV")
    } else {
        format!("后期曝光 {:+.1}", amount * 20.)
    }
}
pub(super) fn exposure_file_suffix(path: &Path, amount: f32) -> String {
    if decode::is_raw(path) {
        format!("{amount:+.2}EV")
    } else {
        format!("tone{:+.1}", amount * 20.)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raw_and_raster_exposure_share_recipe_not_sensor_labels() {
        let raw = ExposurePresentation::for_raw(true);
        let rgb = ExposurePresentation::for_raw(false);
        assert_eq!(raw.range / raw.factor, rgb.range / rgb.factor);
        assert!((raw.step / raw.factor - rgb.step / rgb.factor).abs() < 1e-6);
        assert_eq!(raw.key, "EV");
        assert_eq!(rgb.key, "后期曝光");
        for ext in ["jpg", "jpeg", "png", "tif", "tiff"] {
            let f = format!("fixture.{ext}");
            assert_eq!(exposure_caption(Path::new(&f), 0.65), "后期曝光 +13.0");
            assert_eq!(exposure_file_suffix(Path::new(&f), 0.65), "tone+13.0");
        }
        assert_eq!(exposure_caption(Path::new("fixture.NEF"), 0.65), "+0.65 EV");
    }
}
