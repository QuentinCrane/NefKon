//! Vendor-neutral, explicitly queried native RAW capability snapshot.
//! Absence means unknown/unavailable, never a fabricated zero or range.
use crate::{Result, catalog::Edits};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Selection {
    pub wb: u8,
    pub picture: u8,
    pub process: u8,
}
impl Selection {
    pub fn from_edits(e: &Edits) -> Self {
        Self {
            wb: e.native_wb,
            picture: e.native_picture,
            process: e.native_process,
        }
    }
    #[cfg(any(windows, target_os = "macos"))]
    pub(crate) fn request(self) -> Result<String> {
        crate::native_raw::request(&Edits {
            native_wb: self.wb,
            native_picture: self.picture,
            native_process: self.process,
            ..Default::default()
        })
    }
}
/// (effective baseline, minimum, maximum, step). Values are engine readbacks.
pub type Numeric = [f32; 4];
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Capabilities {
    pub schema: u8,
    pub color_process: Option<u8>,
    pub wb_kelvin: Option<u16>,
    /// [stable mode ID, min K, max K, default K]
    pub wb_ranges: Vec<[u16; 4]>,
    pub picture_modes: Vec<u8>,
    pub tint: Option<Numeric>,
    pub pc_contrast: Option<Numeric>,
    pub pc_saturation: Option<Numeric>,
    pub pc_brightness: Option<Numeric>,
    pub pc_hue: Option<Numeric>,
    pub pc_sharpness: Option<Numeric>,
    pub pc_clarity: Option<Numeric>,
    pub pc_mid_sharp: Option<Numeric>,
    pub flex_tone: Option<[i16; 6]>,
    pub flex_mixer: Option<[i16; 24]>,
    pub flex_grading: Option<[i16; 9]>,
    pub flex_shared: Option<[i16; 2]>,
    pub adl_available: bool,
    pub nr_available: bool,
    pub dehaze: Option<u8>,
    pub portrait: Option<[f32; 2]>,
    pub grain: Option<[u8; 2]>,
}
impl Capabilities {
    pub fn wb_range(&self, mode: u8) -> Option<[u16; 4]> {
        self.wb_ranges
            .iter()
            .find(|x| x[0] == u16::from(mode))
            .copied()
    }
    pub fn parse(text: &str) -> Result<Self> {
        if text.len() > 16384 {
            return Err("capability response too large".into());
        }
        let mut cap: Self = toml::from_str(text)?;
        if cap.schema != 1
            || cap.color_process.is_some_and(|v| !(1..=2).contains(&v))
            || cap
                .picture_modes
                .iter()
                .any(|x| *x == 0 || *x as usize >= crate::native_raw::PICTURE.len())
            || cap.picture_modes.len() > 12
            || cap.wb_ranges.len() > 7
            || cap.wb_kelvin.is_some_and(|v| v == 0)
        {
            return Err("invalid native capability metadata".into());
        }
        cap.picture_modes.sort_unstable();
        cap.picture_modes.dedup();
        for x in &mut cap.wb_ranges {
            if x[0] == 0
                || x[0] as usize >= crate::native_raw::WB.len()
                || x[1] > x[3]
                || x[3] > x[2]
                || x[1] == 0
            {
                return Err("invalid native WB range".into());
            }
            // The recipe wire currently accepts 2500..10000 K.
            x[1] = x[1].max(2500);
            x[2] = x[2].min(10000);
        }
        cap.wb_ranges.retain(|x| x[1] <= x[3] && x[3] <= x[2]);
        cap.wb_ranges.sort_by_key(|x| x[0]);
        if cap.wb_ranges.windows(2).any(|v| v[0][0] == v[1][0]) {
            return Err("duplicate native WB mode".into());
        }
        fn bound(value: &mut Option<Numeric>, lo: f32, hi: f32) {
            if let Some([v, l, h, s]) = *value
                && (![v, l, h, s].iter().all(|x| x.is_finite())
                    || l >= h
                    || s <= 0.
                    || v < l
                    || v > h
                    || l < lo
                    || h > hi
                    || ((v - l) / s - ((v - l) / s).round()).abs() > 0.01)
            {
                *value = None;
            }
        }
        bound(&mut cap.tint, -12., 12.);
        bound(&mut cap.pc_contrast, -3., 3.);
        bound(&mut cap.pc_saturation, -3., 3.);
        bound(&mut cap.pc_brightness, -1.5, 1.5);
        bound(&mut cap.pc_hue, -3., 3.);
        bound(&mut cap.pc_sharpness, -3., 9.);
        bound(&mut cap.pc_clarity, -5., 5.);
        bound(&mut cap.pc_mid_sharp, -5., 5.);
        // Never invent a default if the provider's current values cannot be
        // represented by the existing recipe and wire schema.
        let edit = Edits {
            native_flex_tone: cap.flex_tone,
            native_flex_mixer: cap.flex_mixer,
            native_flex_grading: cap.flex_grading,
            native_flex_shared: cap.flex_shared,
            native_dehaze: cap.dehaze,
            native_portrait: cap.portrait,
            native_grain: cap.grain,
            ..Default::default()
        };
        if !crate::flexible_color::valid(&edit) || !crate::native_detail::valid(&edit) {
            return Err("provider defaults outside recipe schema".into());
        }
        Ok(cap)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_capability_validation_rejects_invalid_and_keeps_nonzero_readback() {
        let c=Capabilities::parse("schema = 1\nwb_kelvin = 4880\nwb_ranges = [[3,2500,7042,5200]]\npicture_modes = [2,1]\npc_contrast = [-3.0,-3.0,3.0,0.25]\npc_saturation = [-1.0,-3.0,3.0,0.25]").unwrap();
        assert_eq!(c.pc_contrast.unwrap()[0], -3.);
        assert_eq!(c.pc_saturation.unwrap()[0], -1.);
        assert_eq!(c.wb_range(3), Some([3, 2500, 7042, 5200]));
        assert_eq!(c.wb_range(1), None);
        assert_eq!(c.picture_modes, [1, 2]);
        assert!(Capabilities::parse("schema = 1\npicture_modes = [99]").is_err());
        assert!(Capabilities::parse("schema = 1\nwb_ranges = [[3,4000,5000,6000]]").is_err());
        let c = Capabilities::parse("schema = 1\npc_contrast = [0.0,-3.0,3.0,0.0]").unwrap();
        assert!(c.pc_contrast.is_none());
    }
}
