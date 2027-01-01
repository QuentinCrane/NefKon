use crate::{Result, decode::is_raw};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Default, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LocalPoint {
    pub active: bool,
    pub position: [f32; 2],
    pub radius: f32,
    pub ev: f32,
    pub saturation: f32,
}
#[derive(Clone, Copy, Default, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FreeCurve {
    pub active: bool,
    pub count: u8,
    pub nodes: [[f32; 2]; 8],
}
impl FreeCurve {
    pub fn valid(&self) -> bool {
        if self.count > 8 {
            return false;
        }
        let n = &self.nodes[..self.count as usize];
        let rest = &self.nodes[self.count as usize..];
        n.iter()
            .all(|[x, y]| (0.005..=0.995).contains(x) && (0.0..=1.).contains(y))
            && n.windows(2).all(|w| w[1][0] - w[0][0] >= 0.0049)
            && rest.iter().flatten().all(|v| v.is_finite())
    }
    pub fn insert(&mut self, node: [f32; 2]) -> Option<usize> {
        if self.count >= 8 || !(0.005..=0.995).contains(&node[0]) || !(0.0..=1.).contains(&node[1])
        {
            return None;
        }
        let n = self.count as usize;
        let i = self.nodes[..n].partition_point(|p| p[0] < node[0]);
        if (i > 0 && node[0] - self.nodes[i - 1][0] < 0.005)
            || (i < n && self.nodes[i][0] - node[0] < 0.005)
        {
            return None;
        }
        self.nodes.copy_within(i..n, i + 1);
        self.nodes[i] = node;
        self.count += 1;
        Some(i)
    }
    pub fn move_node(&mut self, i: usize, node: [f32; 2]) {
        if i >= self.count as usize || !node[0].is_finite() || !node[1].is_finite() {
            return;
        }
        let lo = if i == 0 {
            0.005
        } else {
            self.nodes[i - 1][0] + 0.005
        };
        let hi = if i + 1 == self.count as usize {
            0.995
        } else {
            self.nodes[i + 1][0] - 0.005
        };
        if lo <= hi {
            self.nodes[i] = [node[0].clamp(lo, hi), node[1].clamp(0., 1.)];
        }
    }
    pub fn remove(&mut self, i: usize) {
        if i < self.count as usize {
            let n = self.count as usize;
            self.nodes.copy_within(i + 1..n, i);
            self.nodes[n - 1] = [0.; 2];
            self.count -= 1;
        }
    }
}
#[derive(Clone, Copy, Default, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClonePatch {
    pub active: bool,
    pub source: [f32; 2],
    pub target: [f32; 2],
    pub radius: f32,
}
#[derive(Clone, Copy, Default, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Edits {
    /// -1 = candidate for deletion (metadata only), 0 = unrated, 1..=5 = stars.
    pub rating: i8,
    /// 0 = no label, 1..=9 = numbered label.
    pub label: u8,
    pub protected: bool,
    pub ev: f32,
    pub warmth: f32,
    pub wb_preset: u8,
    pub wb_kelvin: u16,
    pub tint: f32,
    pub mid: f32,
    pub shadows: f32,
    pub highlights: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub bypass: bool,
    /// Individual independent panel bypass flags: optimization, white balance, exposure.
    pub disabled_groups: u8,
    /// Stable independent style ID; see looks::LOOKS. Existing 0..=3 never change.
    pub style: u8,
    /// Independent black-and-white treatment, separate from the authored look.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub monochrome: bool,
    /// Red, orange, yellow, green, aqua, blue, purple, magenta luminance mix.
    #[serde(default, skip_serializing_if = "no_bw_mix")]
    pub bw_mix: [f32; 8],
    /// Explicit native RAW controls; distinct from independent effects.
    #[serde(default, skip_serializing_if = "crate::native_raw::zero_u8")]
    pub native_wb: u8,
    #[serde(default, skip_serializing_if = "crate::native_raw::zero_u16")]
    pub native_kelvin: u16,
    #[serde(default, skip_serializing_if = "crate::native_raw::zero_u8")]
    pub native_picture: u8,
    #[serde(default, skip_serializing_if = "crate::native_raw::zero_u8")]
    pub native_adl: u8,
    #[serde(default, skip_serializing_if = "crate::native_raw::zero_u8")]
    pub native_process: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_tint: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_pc_contrast: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_pc_saturation: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_pc_brightness: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_pc_hue: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_pc_sharpness: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_pc_clarity: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_pc_mid_sharp: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_flex_tone: Option<[i16; 6]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_flex_mixer: Option<[i16; 24]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_flex_grading: Option<[i16; 9]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_flex_shared: Option<[i16; 2]>,
    #[serde(default, skip_serializing_if = "crate::native_raw::zero_u8")]
    pub native_nr: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_dehaze: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_portrait: Option<[f32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_grain: Option<[u8; 2]>,
    pub brightness: f32,
    pub dehaze: f32,
    pub hue: f32,
    pub color_boost: f32,
    pub lch: [f32; 3],
    pub skin_softness: f32,
    pub skin_tone: f32,
    pub patches: [ClonePatch; 8],
    #[serde(default, skip_serializing_if = "no_raw_denoise")]
    pub raw_denoise: u8,
    #[serde(default, skip_serializing_if = "no_raw_denoise")]
    pub ai_denoise: u8,
    #[serde(default, skip_serializing_if = "no_raw_denoise")]
    pub ai_model: u8, // 0 = RawNIND, 1 = Greycard v20, 2 = Nonlocal
    #[serde(default, skip_serializing_if = "no_raw_denoise")]
    pub ai_detail: u8,
    #[serde(default, skip_serializing_if = "no_raw_denoise")]
    pub ai_last_amount: u8,
    pub denoise: f32,
    pub sharpness: f32,
    pub quick_sharp: f32,
    pub mid_sharp: f32,
    pub clarity: f32,
    pub dynamic_tone: f32,
    /// True if the independent balance was deliberately set separately from ADL.
    /// Missing in old recipes preserves their original fallback precedence.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dynamic_tone_explicit: bool,
    pub grain: f32,
    pub grain_seed: u32,
    pub negative: bool,
    pub local: [LocalPoint; 8],
    /// Bounded independent adjustment masks in pre-geometry image coordinates.
    #[serde(default, skip_serializing_if = "crate::masks::MaskStack::is_empty")]
    pub masks: crate::masks::MaskStack,
    pub turns: u8,
    pub straighten: f32,
    pub perspective: [f32; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera_fit: Option<crate::calibration::CameraFit>,
    pub distortion: f32,
    pub vignette: f32,
    /// Black/white insets and RGB/master point deltas at 25/50/75%.
    pub levels: [f32; 2],
    /// Signed independent black and white endpoint controls, normalized -1..=1.
    pub tone_ends: [f32; 2],
    pub curves: [[f32; 3]; 4],
    pub free_curves: [FreeCurve; 4],
    /// Natural splines with RGB master last. Missing in existing linear recipes.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub smooth_curves: bool,
    /// Fractional left/top/right/bottom insets in display orientation.
    pub crop: [f32; 4],
}
/// Partial transfer leaves the target's global bypass, review flags and all
/// unrelated tools alone. Crop coordinates travel with the rotation.
#[derive(Clone, Copy, Default)]
pub struct PasteFields {
    pub exposure: bool,
    pub white_balance: bool,
    pub curves: bool,
    pub geometry: bool,
    pub local: bool,
    pub color: bool,
    pub style: bool,
}
impl PasteFields {
    pub const fn all() -> Self {
        Self {
            exposure: true,
            white_balance: true,
            curves: true,
            geometry: true,
            local: true,
            color: true,
            style: true,
        }
    }
    pub fn any(self) -> bool {
        self.exposure
            || self.white_balance
            || self.curves
            || self.geometry
            || self.local
            || self.style
            || self.color
    }
    pub fn apply(self, mut target: Edits, source: Edits) -> Edits {
        macro_rules! transfer {
            ($enabled:expr,$mask:expr,$($field:ident),+) => {
                if $enabled {
                    $(target.$field=source.$field;)+
                    target.disabled_groups=(target.disabled_groups & !$mask) | (source.disabled_groups & $mask);
                }
            }
        }
        transfer!(self.exposure, 4, ev);
        transfer!(
            self.white_balance,
            2,
            wb_preset,
            wb_kelvin,
            warmth,
            tint,
            native_wb,
            native_kelvin,
            native_tint
        );
        transfer!(self.curves, 8, levels, curves, free_curves, smooth_curves);
        transfer!(
            self.geometry,
            16,
            turns,
            crop,
            straighten,
            perspective,
            distortion,
            vignette
        );
        transfer!(self.local, 32, patches, local, masks);
        transfer!(
            self.color,
            0,
            mid,
            saturation,
            brightness,
            dehaze,
            hue,
            color_boost,
            lch,
            skin_softness,
            skin_tone,
            dynamic_tone,
            dynamic_tone_explicit,
            native_adl,
            native_dehaze,
            native_portrait,
            negative
        );
        transfer!(
            self.style,
            1,
            style,
            monochrome,
            bw_mix,
            native_picture,
            native_process,
            native_pc_contrast,
            native_pc_saturation,
            native_pc_brightness,
            native_pc_hue,
            native_pc_sharpness,
            native_pc_clarity,
            native_pc_mid_sharp,
            native_flex_tone,
            native_flex_mixer,
            native_flex_grading,
            native_flex_shared,
            native_nr,
            native_grain,
            quick_sharp,
            sharpness,
            mid_sharp,
            clarity,
            contrast,
            highlights,
            shadows,
            tone_ends,
            raw_denoise,
            ai_denoise,
            ai_model,
            ai_detail,
            ai_last_amount,
            denoise,
            grain,
            grain_seed
        );
        target
    }
}

/// Keep RAW authoring attached to its original input domain when transferring edits.
/// Unknown source provenance retains historical preset behavior on RAW targets.
/// Legacy recipes are not migrated: only newly transferred values are filtered.
pub fn preserve_raw_authoring(
    before: &Edits,
    after: &mut Edits,
    source_raw: Option<bool>,
    target_raw: bool,
) -> bool {
    if target_raw && source_raw != Some(false) {
        return false;
    }
    let mut changed = false;
    macro_rules! keep {
        ($($field:ident),+ $(,)?) => {
            $(
                changed |= after.$field != before.$field;
                after.$field = before.$field;
            )+
        };
    }
    keep!(
        wb_preset,
        wb_kelvin,
        native_wb,
        native_kelvin,
        native_tint,
        native_picture,
        native_process,
        native_pc_contrast,
        native_pc_saturation,
        native_pc_brightness,
        native_pc_hue,
        native_pc_sharpness,
        native_pc_clarity,
        native_pc_mid_sharp,
        native_flex_tone,
        native_flex_mixer,
        native_flex_grading,
        native_flex_shared,
        native_adl,
        native_dehaze,
        native_portrait,
        native_nr,
        native_grain,
        raw_denoise,
        ai_denoise,
        ai_model,
        ai_detail,
        ai_last_amount,
        dynamic_tone_explicit,
    );
    changed
}

#[test]
fn transferring_adjustments_respects_raw_input_domain() {
    let target = Edits {
        native_wb: 4,
        native_kelvin: 6500,
        native_adl: 3,
        ai_denoise: 20,
        dynamic_tone_explicit: true,
        rating: 4,
        ..Default::default()
    };
    let source = Edits {
        native_picture: 3,
        native_adl: 4,
        native_wb: 4,
        native_kelvin: 3700,
        wb_kelvin: 4200,
        ai_denoise: 50,
        ev: 1.0,
        warmth: 0.2,
        dynamic_tone: 0.5,
        monochrome: true,
        ..Default::default()
    };
    for target_raw in [false, true] {
        for source_raw in [None, Some(false), Some(true)] {
            let transferred = PasteFields::all().apply(target, source);
            let mut accepted = transferred;
            let preserve = !target_raw || source_raw == Some(false);
            assert_eq!(preserve_raw_authoring(&target, &mut accepted, source_raw, target_raw), preserve);
            assert_eq!(accepted.ev, source.ev);
            assert_eq!(accepted.warmth, source.warmth);
            assert_eq!(accepted.dynamic_tone, source.dynamic_tone);
            assert!(accepted.monochrome);
            assert_eq!(accepted.rating, target.rating);
            if preserve {
                assert_eq!(accepted.native_wb, target.native_wb);
                assert_eq!(accepted.native_kelvin, target.native_kelvin);
                assert_eq!(accepted.native_picture, target.native_picture);
                assert_eq!(accepted.native_adl, target.native_adl);
                assert_eq!(accepted.ai_denoise, target.ai_denoise);
                assert_eq!(accepted.wb_kelvin, target.wb_kelvin);
                assert!(accepted.dynamic_tone_explicit);
            } else {
                assert_eq!(accepted, transferred);
            }
        }
    }
    let mut unchanged = target;
    assert!(!preserve_raw_authoring(&target, &mut unchanged, Some(false), false));
}

#[test]
fn partial_paste_copies_group_switches_without_overwriting_review_or_crop() {
    let source = Edits {
        ev: 1.,
        rating: -1,
        disabled_groups: 4,
        turns: 1,
        wb_kelvin: 3700,
        wb_preset: 7,
        ..Default::default()
    };
    let target = Edits {
        protected: true,
        label: 5,
        rating: 3,
        disabled_groups: 18,
        crop: [0.1, 0., 0., 0.],
        bypass: true,
        ..Default::default()
    };
    let fields = PasteFields {
        exposure: true,
        white_balance: true,
        ..Default::default()
    };
    assert_eq!(
        fields.apply(target, source),
        Edits {
            ev: 1.,
            disabled_groups: 20,
            wb_kelvin: 3700,
            wb_preset: 7,
            ..target
        }
    );
    assert_eq!(PasteFields::default().apply(target, source), target);
}
impl Edits {
    /// Crop insets use display orientation. Keep the same area after turning.
    pub fn rotate(&mut self, clockwise_quarters: u8) {
        let n = clockwise_quarters % 4;
        self.turns = (self.turns + n) % 4;
        self.crop.rotate_right(n as usize);
    }

    pub fn validate(&self) -> crate::Result<()> {
        if self.camera_fit.is_some_and(|fit| !fit.valid())
            || !(-1..=5).contains(&self.rating)
            || self.raw_denoise > 100
            || self.ai_denoise > 100
            || self.ai_model > 2
            || self.ai_detail > 100
            || self.ai_last_amount > 100
            || (self.raw_denoise > 0 && self.ai_denoise > 0)
            || self.label > 9
            || !(-5.0..=5.0).contains(&self.ev)
            || [
                self.warmth,
                self.tint,
                self.mid,
                self.shadows,
                self.highlights,
                self.contrast,
                self.saturation,
                self.brightness,
                self.dehaze,
                self.color_boost,
                self.denoise,
                self.clarity,
                self.quick_sharp,
                self.mid_sharp,
            ]
            .iter()
            .any(|v| !(-1.0..=1.0).contains(v))
            || !(-1.0..=3.0).contains(&self.sharpness)
            || self.tone_ends.iter().any(|v| !(-1.0..=1.0).contains(v))
            || self.bw_mix.iter().any(|v| !(-1.0..=1.0).contains(v))
            || self.disabled_groups & !63 != 0
            || !(0.0..=1.).contains(&self.dynamic_tone)
            || !(0.0..=1.).contains(&self.grain)
            || !self.masks.valid()
            || self.local.iter().any(|p| {
                !p.position.iter().all(|v| v.is_finite())
                    || !p.radius.is_finite()
                    || !p.ev.is_finite()
                    || !p.saturation.is_finite()
                    || (p.active
                        && (!p.position.iter().all(|v| (0.0..=1.).contains(v))
                            || !(0.01..=0.5).contains(&p.radius)
                            || !(-3.0..=3.).contains(&p.ev)
                            || !(-1.0..=1.).contains(&p.saturation)))
            })
            || self.lch.iter().any(|v| !(-1.0..=1.).contains(v))
            || !(0.0..=1.).contains(&self.skin_softness)
            || !(-1.0..=1.).contains(&self.skin_tone)
            || self.patches.iter().any(|p| {
                !p.source
                    .iter()
                    .chain(p.target.iter())
                    .all(|v| v.is_finite())
                    || !p.radius.is_finite()
                    || (p.active
                        && (!p
                            .source
                            .iter()
                            .chain(p.target.iter())
                            .all(|v| (0.0..=1.).contains(v))
                            || !(0.01..=0.25).contains(&p.radius)))
            })
            || self.wb_preset > 7
            || (self.wb_kelvin != 0 && !(2500..=10000).contains(&self.wb_kelvin))
            || self.free_curves.iter().any(|c| !c.valid())
            || self.style > crate::looks::MAX_STYLE
            || !crate::native_raw::valid(self)
            || self.turns > 3
            || !(-180.0..=180.).contains(&self.hue)
            || !(-15.0..=15.).contains(&self.straighten)
            || self.perspective.iter().any(|v| !(-1.0..=1.).contains(v))
            || !(-1.0..=1.).contains(&self.distortion)
            || !(-1.0..=1.).contains(&self.vignette)
            || self.levels.iter().any(|v| !(0.0..=0.49).contains(v))
            || self
                .curves
                .iter()
                .flatten()
                .any(|v| !(-0.25..=0.25).contains(v))
            || self.crop.iter().any(|v| !(0.0..=0.95).contains(v))
            || self.crop[0] + self.crop[2] > 0.96
            || self.crop[1] + self.crop[3] > 0.96
        {
            return Err("invalid or out-of-range adjustment".into());
        }
        Ok(())
    }
    pub fn effective(&self) -> Self {
        if self.bypass {
            Self {
                rating: self.rating,
                label: self.label,
                protected: self.protected,
                ..Default::default()
            }
        } else {
            let mut e = *self;
            if e.native_adl == 0 || e.dynamic_tone == 0. {
                e.dynamic_tone_explicit = false;
            }
            if !e.monochrome {
                e.bw_mix = [0.; 8];
            }
            if e.disabled_groups & 1 != 0 {
                e.style = 0;
                e.native_picture = 0;
                e.native_process = 0;
                e.native_pc_contrast = None;
                e.native_pc_saturation = None;
                e.native_pc_brightness = None;
                e.native_pc_hue = None;
                e.native_pc_sharpness = None;
                e.native_pc_clarity = None;
                e.native_pc_mid_sharp = None;
                crate::flexible_color::clear(&mut e);
                e.quick_sharp = 0.;
                e.sharpness = 0.;
                e.mid_sharp = 0.;
                e.clarity = 0.;
                e.contrast = 0.;
                e.highlights = 0.;
                e.shadows = 0.;
                e.tone_ends = [0.; 2];
            }
            if e.disabled_groups & 2 != 0 {
                e.warmth = 0.;
                e.tint = 0.;
                e.wb_kelvin = 0;
                e.wb_preset = 0;
                e.native_wb = 0;
                e.native_kelvin = 0;
                e.native_tint = None;
            }
            if e.disabled_groups & 4 != 0 {
                e.ev = 0.;
            }
            if e.disabled_groups & 8 != 0 {
                e.curves = [[0.; 3]; 4];
                e.free_curves = [FreeCurve::default(); 4];
                e.smooth_curves = false;
            }
            if e.disabled_groups & 16 != 0 {
                e.crop = [0.; 4];
            }
            if e.disabled_groups & 32 != 0 {
                e.local = [LocalPoint::default(); 8];
                e.patches = [ClonePatch::default(); 8];
                e.masks = crate::masks::MaskStack::default();
            } else {
                e.masks = e.masks.effective();
            }
            e.disabled_groups = 0;
            e
        }
    }
    pub fn independent_effective(&self) -> Self {
        crate::native_raw::approximate(self.effective())
    }
    pub fn appearance(&self) -> Self {
        Self {
            rating: 0,
            label: 0,
            protected: false,
            ..*self
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum FileFormat {
    #[default]
    All,
    Raw,
    Jpeg,
    Tiff,
    Png,
}
impl FileFormat {
    pub fn matches(self, file: &Path) -> bool {
        match self {
            Self::All => true,
            Self::Raw => is_raw(file),
            Self::Jpeg => is_jpeg(file),
            Self::Tiff => has_extension(file, &["tif", "tiff"]),
            Self::Png => has_extension(file, &["png"]),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全部格式",
            Self::Raw => "NEF / NRW",
            Self::Jpeg => "JPEG",
            Self::Tiff => "TIFF",
            Self::Png => "PNG",
        }
    }
}
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Sort {
    #[default]
    NameAsc,
    NameDesc,
    Newest,
    Oldest,
    Rating,
    RatingAsc,
    Label,
    LabelDesc,
    Smallest,
    Largest,
    FileType,
}
impl Sort {
    pub const ALL: [Self; 11] = [
        Self::NameAsc,
        Self::NameDesc,
        Self::Newest,
        Self::Oldest,
        Self::Rating,
        Self::RatingAsc,
        Self::Label,
        Self::LabelDesc,
        Self::Smallest,
        Self::Largest,
        Self::FileType,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::NameAsc => "文件名升序",
            Self::NameDesc => "文件名降序",
            Self::Newest => "修改时间降序",
            Self::Oldest => "修改时间升序",
            Self::Rating => "评级降序",
            Self::RatingAsc => "评级升序",
            Self::Label => "标签升序",
            Self::LabelDesc => "标签降序",
            Self::Smallest => "文件大小升序",
            Self::Largest => "文件大小降序",
            Self::FileType => "文件类型",
        }
    }
}
#[derive(Clone, Default)]
pub struct Filter {
    pub pair: bool,
    pub labels: [bool; 10],
    /// Index 0 is reject, index 1 is unrated and indices 2..=6 are 1..=5 stars.
    pub ratings: [bool; 7],
    pub protected: Option<bool>,
    pub format: FileFormat,
    pub search: String,
    pub sort: Sort,
}

impl Filter {
    pub fn clear(&mut self) {
        *self = Self {
            pair: self.pair,
            sort: self.sort,
            ..Default::default()
        };
    }
    pub fn active(&self) -> bool {
        self.labels.contains(&true)
            || self.ratings.contains(&true)
            || self.protected.is_some()
            || self.format != FileFormat::All
            || !self.search.is_empty()
    }
    /// Share the same review semantics between filtering and selection.
    pub fn matches_review(&self, e: &Edits) -> bool {
        let rating = usize::try_from(i16::from(e.rating) + 1).ok();
        (!self.ratings.contains(&true) || rating.and_then(|i| self.ratings.get(i)) == Some(&true))
            && (!self.labels.contains(&true)
                || self.labels.get(usize::from(e.label)) == Some(&true))
            && self.protected.is_none_or(|p| e.protected == p)
    }
}

#[derive(Debug, PartialEq)]
pub struct Item {
    pub path: PathBuf,
    pub jpeg: Option<PathBuf>,
}

/// Dot-prefixed basenames are hidden during automatic discovery on every OS.
/// Explicit roots and explicitly chosen photos are not subject to this rule.
pub fn is_dot_hidden_name(name: &std::ffi::OsStr) -> bool {
    name.as_encoded_bytes().starts_with(b".")
}

pub fn scan(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if is_dot_hidden_name(&entry.file_name()) || !entry.file_type()?.is_file() {
            continue;
        }
        let path = entry.path();
        if is_photo(&path) {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}
pub fn is_photo(path: &Path) -> bool {
    // Finder stores AppleDouble metadata beside photos on removable media.
    if path
        .file_name()
        .is_some_and(|n| n.as_encoded_bytes().starts_with(b"._"))
    {
        return false;
    }
    is_raw(path) || is_jpeg(path) || has_extension(path, &["tiff", "tif", "png"])
}
fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .is_some_and(|ext| extensions.iter().any(|name| ext.eq_ignore_ascii_case(name)))
}
fn is_jpeg(path: &Path) -> bool {
    has_extension(path, &["jpg", "jpeg"])
}

/// Owns the active file inventory and its derived, path-only index. All
/// membership mutations invalidate the index. Review state and filesystem
/// metadata are deliberately not cached here.
#[derive(Default)]
pub struct GalleryFiles {
    paths: Vec<PathBuf>,
    names: Option<Vec<String>>,
    pairs: Option<PairIndex>,
}
impl std::ops::Deref for GalleryFiles {
    type Target = [PathBuf];
    fn deref(&self) -> &Self::Target {
        &self.paths
    }
}
impl GalleryFiles {
    fn invalidate(&mut self) {
        self.names = None;
        self.pairs = None;
    }
    pub fn replace(&mut self, paths: Vec<PathBuf>) {
        self.paths = paths;
        self.invalidate();
    }
    pub fn clear(&mut self) {
        self.paths.clear();
        self.invalidate();
    }
    pub fn extend(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        self.paths.extend(paths);
        self.invalidate();
    }
    pub fn push(&mut self, path: PathBuf) {
        self.paths.push(path);
        self.invalidate();
    }
    pub fn retain(&mut self, predicate: impl FnMut(&PathBuf) -> bool) {
        self.paths.retain(predicate);
        self.invalidate();
    }
    pub fn visible(&mut self, edits: &HashMap<PathBuf, Edits>, filter: &Filter) -> Vec<Item> {
        let names = self.names.get_or_insert_with(|| lower_names(&self.paths));
        let pairs = (filter.pair && filter.format != FileFormat::Jpeg).then(|| {
            &*self
                .pairs
                .get_or_insert_with(|| PairIndex::new(&self.paths))
        });
        visible_indexed(&self.paths, names, pairs, edits, filter)
    }
}

fn lower_names(files: &[PathBuf]) -> Vec<String> {
    files
        .iter()
        .map(|file| {
            file.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase()
        })
        .collect()
}

struct PairIndex {
    // One index for the raw's partner; the JPEG itself remains in the
    // inventory, but is hidden only while unambiguous pairing is enabled.
    attached: Vec<Option<usize>>,
    hidden: Vec<bool>,
}
impl PairIndex {
    fn new(files: &[PathBuf]) -> Self {
        #[derive(Default)]
        struct Pair {
            raw: Option<usize>,
            jpeg: Option<usize>,
            ambiguous: bool,
        }
        let mut groups = HashMap::<_, Pair>::new();
        for (i, file) in files.iter().enumerate() {
            let raw = is_raw(file);
            if (raw || is_jpeg(file))
                && let Some(stem) = file.file_stem()
            {
                let pair = groups
                    .entry((file.parent(), stem.to_ascii_lowercase()))
                    .or_default();
                let slot = if raw { &mut pair.raw } else { &mut pair.jpeg };
                if slot.replace(i).is_some() {
                    pair.ambiguous = true;
                }
            }
        }
        let mut attached = vec![None; files.len()];
        let mut hidden = vec![false; files.len()];
        for pair in groups.values() {
            if !pair.ambiguous
                && let (Some(raw), Some(jpg)) = (pair.raw, pair.jpeg)
            {
                attached[raw] = Some(jpg);
                hidden[jpg] = true;
            }
        }
        Self { attached, hidden }
    }
}

pub fn visible(files: &[PathBuf], edits: &HashMap<PathBuf, Edits>, filter: &Filter) -> Vec<Item> {
    let names = lower_names(files);
    let pairs = (filter.pair && filter.format != FileFormat::Jpeg).then(|| PairIndex::new(files));
    visible_indexed(files, &names, pairs.as_ref(), edits, filter)
}

fn visible_indexed(
    files: &[PathBuf],
    names: &[String],
    pairs: Option<&PairIndex>,
    edits: &HashMap<PathBuf, Edits>,
    filter: &Filter,
) -> Vec<Item> {
    let query = filter.search.trim().to_lowercase();
    let default = Edits::default();
    let mut result: Vec<usize> = files
        .iter()
        .enumerate()
        .filter_map(|(i, file)| {
            if pairs.is_some_and(|p| p.hidden[i])
                || !filter.format.matches(file)
                || (!query.is_empty() && !names[i].contains(&query))
                || !filter.matches_review(edits.get(file).unwrap_or(&default))
            {
                None
            } else {
                Some(i)
            }
        })
        .collect();
    let name_key = |i: &usize| names[*i].as_str();
    match filter.sort {
        Sort::NameAsc => result.sort_by_key(name_key),
        Sort::NameDesc => result.sort_by_key(|i| std::cmp::Reverse(name_key(i))),
        Sort::FileType => result.sort_by_cached_key(|i| {
            (
                files[*i]
                    .extension()
                    .unwrap_or_default()
                    .to_ascii_lowercase(),
                name_key(i),
            )
        }),
        Sort::Smallest | Sort::Largest => result.sort_by_cached_key(|i| {
            let size = std::fs::metadata(&files[*i]).ok().map(|m| m.len());
            (
                size.is_none(),
                size.map(|v| if filter.sort == Sort::Largest { !v } else { v }),
                name_key(i),
            )
        }),
        Sort::RatingAsc | Sort::Label | Sort::LabelDesc => result.sort_by_cached_key(|i| {
            let e = edits.get(&files[*i]).unwrap_or(&default);
            let key = match filter.sort {
                Sort::RatingAsc => i16::from(e.rating),
                Sort::LabelDesc => -i16::from(e.label),
                _ => i16::from(e.label),
            };
            (key, name_key(i))
        }),
        Sort::Rating => result.sort_by_cached_key(|i| {
            (
                std::cmp::Reverse(edits.get(&files[*i]).map(|e| e.rating).unwrap_or(0)),
                name_key(i),
            )
        }),
        Sort::Newest => result.sort_by_cached_key(|i| {
            (
                std::cmp::Reverse(
                    std::fs::metadata(&files[*i])
                        .and_then(|m| m.modified())
                        .ok(),
                ),
                name_key(i),
            )
        }),
        Sort::Oldest => result.sort_by_cached_key(|i| {
            (
                std::fs::metadata(&files[*i])
                    .and_then(|m| m.modified())
                    .ok(),
                name_key(i),
            )
        }),
    }
    result
        .into_iter()
        .map(|i| Item {
            path: files[i].clone(),
            jpeg: pairs.and_then(|p| p.attached[i]).map(|j| files[j].clone()),
        })
        .collect()
}

#[cfg(test)]
fn reference_visible(
    files: &[PathBuf],
    edits: &HashMap<PathBuf, Edits>,
    filter: &Filter,
) -> Vec<Item> {
    // Only merge unambiguous pairs within a single folder. Keep both identities.
    let mut groups = HashMap::<_, (Vec<&PathBuf>, Vec<&PathBuf>)>::new();
    if filter.pair && filter.format != FileFormat::Jpeg {
        for file in files {
            if let Some(stem) = file.file_stem() {
                let pair = groups
                    .entry((file.parent(), stem.to_ascii_lowercase()))
                    .or_default();
                if is_raw(file) {
                    pair.0.push(file);
                } else if is_jpeg(file) {
                    pair.1.push(file);
                }
            }
        }
    }
    let mut matches = HashMap::new();
    let mut hidden = std::collections::HashSet::new();
    for (raws, jpegs) in groups.values() {
        if let ([raw], [jpg]) = (raws.as_slice(), jpegs.as_slice()) {
            matches.insert(*raw, *jpg);
            hidden.insert(*jpg);
        }
    }
    let query = filter.search.trim().to_lowercase();
    let mut result: Vec<Item> = files
        .iter()
        .filter(|file| !hidden.contains(*file))
        .filter_map(|file| {
            if !filter.format.matches(file)
                || (!query.is_empty()
                    && !file
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase()
                        .contains(&query))
            {
                return None;
            }
            let e = edits.get(file).copied().unwrap_or_default();
            if !filter.matches_review(&e) {
                return None;
            }
            Some(Item {
                path: file.clone(),
                jpeg: matches.get(file).map(|p| (*p).clone()),
            })
        })
        .collect();
    let name_key = |i: &Item| {
        i.path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase()
    };
    match filter.sort {
        Sort::NameAsc => result.sort_by_cached_key(name_key),
        Sort::NameDesc => result.sort_by_cached_key(|i| std::cmp::Reverse(name_key(i))),
        Sort::FileType => result.sort_by_cached_key(|i| {
            (
                i.path.extension().unwrap_or_default().to_ascii_lowercase(),
                name_key(i),
            )
        }),
        Sort::Smallest | Sort::Largest => result.sort_by_cached_key(|i| {
            let size = std::fs::metadata(&i.path).ok().map(|m| m.len());
            (
                size.is_none(),
                size.map(|v| if filter.sort == Sort::Largest { !v } else { v }),
                name_key(i),
            )
        }),
        Sort::RatingAsc | Sort::Label | Sort::LabelDesc => result.sort_by_cached_key(|i| {
            let e = edits.get(&i.path).copied().unwrap_or_default();
            let key = match filter.sort {
                Sort::RatingAsc => i16::from(e.rating),
                Sort::LabelDesc => -i16::from(e.label),
                _ => i16::from(e.label),
            };
            (key, name_key(i))
        }),
        Sort::Rating => result.sort_by_cached_key(|i| {
            (
                std::cmp::Reverse(edits.get(&i.path).map(|e| e.rating).unwrap_or(0)),
                name_key(i),
            )
        }),
        Sort::Newest => result.sort_by_cached_key(|i| {
            (
                std::cmp::Reverse(std::fs::metadata(&i.path).and_then(|m| m.modified()).ok()),
                name_key(i),
            )
        }),
        Sort::Oldest => result.sort_by_cached_key(|i| {
            (
                std::fs::metadata(&i.path).and_then(|m| m.modified()).ok(),
                name_key(i),
            )
        }),
    }
    result
}

#[test]
fn compact_gallery_pairing_matches_reference_at_all_sorts() {
    let mut files = Vec::new();
    for i in 0..1200 {
        let folder = format!("album{}", i % 3);
        files.push(PathBuf::from(format!("{folder}/photo{i:04}.NEF")));
        if i % 3 != 1 {
            files.push(PathBuf::from(format!("{folder}/PHOTO{i:04}.jpg")));
        }
        if i % 7 == 0 {
            files.push(PathBuf::from(format!("{folder}/photo{i:04}.jpeg")));
        }
        if i % 11 == 0 {
            files.push(PathBuf::from(format!("{folder}/photo{i:04}.NRW")));
        }
        if i % 13 == 0 {
            files.push(PathBuf::from(format!("{folder}/photo{i:04}.tif")));
        }
    }
    let edits = files
        .iter()
        .enumerate()
        .step_by(7)
        .map(|(i, p)| {
            (
                p.clone(),
                Edits {
                    rating: (i % 5 + 1) as i8,
                    label: (i % 9) as u8,
                    ..Default::default()
                },
            )
        })
        .collect::<HashMap<_, _>>();
    for pair in [true, false] {
        for search in ["", "PHOTO07", "jpeg"] {
            for sort in [
                Sort::NameAsc,
                Sort::NameDesc,
                Sort::FileType,
                Sort::Rating,
                Sort::RatingAsc,
                Sort::Label,
                Sort::LabelDesc,
                Sort::Smallest,
                Sort::Largest,
                Sort::Newest,
                Sort::Oldest,
            ] {
                let f = Filter {
                    pair,
                    search: search.into(),
                    sort,
                    ..Default::default()
                };
                assert_eq!(
                    visible(&files, &edits, &f),
                    reference_visible(&files, &edits, &f)
                );
            }
        }
    }
}

#[test]
fn gallery_index_invalidates_on_all_inventory_mutations_and_updates_review() {
    let mut gallery = GalleryFiles::default();
    let a = PathBuf::from("one/A.NEF");
    let b = PathBuf::from("one/a.JPG");
    let c = PathBuf::from("one/a.jpeg");
    let mut edits = HashMap::new();
    let mut f = Filter {
        pair: true,
        ..Default::default()
    };
    let check = |gallery: &mut GalleryFiles, edits: &HashMap<PathBuf, Edits>, f: &Filter| {
        let reference = reference_visible(&gallery.paths, edits, f);
        assert_eq!(gallery.visible(edits, f), reference);
    };
    gallery.replace(vec![a.clone(), b.clone()]);
    check(&mut gallery, &edits, &f);
    check(&mut gallery, &edits, &f);
    gallery.push(c.clone());
    check(&mut gallery, &edits, &f);
    gallery.retain(|p| p != &b);
    check(&mut gallery, &edits, &f);
    edits.insert(
        a.clone(),
        Edits {
            rating: 5,
            ..Default::default()
        },
    );
    f.ratings[6] = true;
    check(&mut gallery, &edits, &f);
    f.ratings = [false; 7];
    gallery.extend([b.clone()]);
    check(&mut gallery, &edits, &f);
    gallery.replace(vec![a.clone(), PathBuf::from("two/a.JPG")]);
    check(&mut gallery, &edits, &f);
    f.pair = false;
    check(&mut gallery, &edits, &f);
    f.pair = true;
    f.format = FileFormat::Jpeg;
    check(&mut gallery, &edits, &f);
    gallery.clear();
    check(&mut gallery, &edits, &f);
}

#[test]
#[ignore = "synthetic 50k gallery release benchmark"]
fn compare_gallery_pairing_cost() {
    let mut files = Vec::new();
    for i in 0..25000 {
        files.push(PathBuf::from(format!("album{}/photo{i:06}.NEF", i % 30)));
        files.push(PathBuf::from(format!("album{}/PHOTO{i:06}.JPG", i % 30)));
    }
    let edits = HashMap::new();
    for search in ["", "photo012"] {
        let f = Filter {
            pair: true,
            search: search.into(),
            ..Default::default()
        };
        let mut old = Vec::new();
        let mut new = Vec::new();
        let mut gallery = GalleryFiles::default();
        gallery.replace(files.clone());
        for n in 0..12 {
            let mut a = None;
            let mut b = None;
            for j in 0..2 {
                let t = std::time::Instant::now();
                if (n + j) % 2 == 0 {
                    a = Some(reference_visible(&files, &edits, &f));
                    if n > 1 {
                        old.push(t.elapsed().as_micros());
                    }
                } else {
                    b = Some(gallery.visible(&edits, &f));
                    if n > 1 {
                        new.push(t.elapsed().as_micros());
                    }
                }
            }
            assert_eq!(a, b);
        }
        old.sort_unstable();
        new.sort_unstable();
        eprintln!(
            "gallery 50k search={search:?} old={}us new={}us",
            (old[4] + old[5]) / 2,
            (new[4] + new[5]) / 2
        );
    }
}
fn no_bw_mix(v: &[f32; 8]) -> bool {
    *v == [0.; 8]
}
fn no_raw_denoise(v: &u8) -> bool {
    *v == 0
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotate_preserves_crop_and_review_metadata() {
        let original = Edits {
            crop: [0.1, 0.2, 0.3, 0.4],
            rating: 3,
            label: 1,
            protected: true,
            ..Default::default()
        };
        let mut edit = original;
        edit.rotate(3);
        assert_eq!(edit.crop, [0.2, 0.3, 0.4, 0.1]);
        edit.rotate(1);
        assert_eq!(edit, original);
        edit.rotate(2);
        assert_eq!(edit.crop, [0.3, 0.4, 0.1, 0.2]);
        edit.rotate(2);
        assert_eq!(edit, original);
    }
    #[test]
    fn selection_sequence() {
        let mut paths = vec![PathBuf::from("4305.JPG")];
        for i in [4301, 4333, 4335, 4345, 4356, 4365, 4376, 4387, 4393, 4405] {
            for ext in ["NEF", "jpg"] {
                paths.push(format!("{i}.{ext}").into());
            }
        }
        let edits = HashMap::from([
            (
                "4335.NEF".into(),
                Edits {
                    label: 1,
                    ..Default::default()
                },
            ),
            (
                "4345.NEF".into(),
                Edits {
                    label: 1,
                    rating: 3,
                    ..Default::default()
                },
            ),
        ]);
        let mut f = Filter::default();
        assert_eq!(visible(&paths, &edits, &f).len(), 21);
        f.pair = true;
        let all = visible(&paths, &edits, &f);
        assert_eq!(all.len(), 11);
        assert_eq!(all.iter().filter(|v| v.jpeg.is_some()).count(), 10);
        f.labels[1] = true;
        assert_eq!(visible(&paths, &edits, &f).len(), 2);
        f.ratings[4] = true;
        let keep = visible(&paths, &edits, &f);
        assert_eq!(keep.len(), 1);
        assert_eq!(keep[0].path, Path::new("4345.NEF"));
    }
    #[test]
    fn review_filter_union_intersection_and_clear() {
        let mut filter = Filter {
            pair: true,
            sort: Sort::Rating,
            ..Default::default()
        };
        filter.labels[0] = true;
        filter.labels[9] = true;
        filter.ratings[0] = true;
        filter.ratings[5] = true;
        filter.protected = Some(false);
        for label in 0..=9 {
            for rating in -1..=5 {
                for protected in [true, false] {
                    let e = Edits {
                        label,
                        rating,
                        protected,
                        ..Default::default()
                    };
                    assert_eq!(
                        filter.matches_review(&e),
                        matches!(label, 0 | 9) && matches!(rating, -1 | 4) && !protected
                    );
                }
            }
        }
        assert!(filter.active());
        filter.clear();
        assert!(filter.pair && filter.sort == Sort::Rating && !filter.active());
        let e = Edits {
            label: 8,
            rating: -1,
            protected: true,
            bypass: true,
            ev: 0.5,
            ..Default::default()
        };
        assert_eq!(
            e.effective(),
            Edits {
                label: 8,
                rating: -1,
                protected: true,
                ..Default::default()
            }
        );
        assert_eq!(
            e.appearance(),
            Edits {
                ev: 0.5,
                bypass: true,
                ..Default::default()
            }
        );
    }

    #[test]
    fn filter_format_search_and_sort() {
        let files: Vec<PathBuf> = ["A.NEF", "A.JPG", "B.PNG", "C.jpg"]
            .into_iter()
            .map(Into::into)
            .collect();
        let e = HashMap::new();
        let f = Filter {
            pair: true,
            format: FileFormat::Jpeg,
            sort: Sort::NameDesc,
            ..Default::default()
        };
        assert_eq!(
            visible(&files, &e, &f)
                .iter()
                .map(|i| i.path.to_string_lossy().to_string())
                .collect::<Vec<_>>(),
            ["C.jpg", "A.JPG"]
        );
        let f = Filter {
            search: "a".into(),
            ..f
        };
        assert_eq!(visible(&files, &e, &f).len(), 1);
    }
    #[test]
    fn review_and_disk_orders_keep_file_identities() {
        let dir = tempfile::tempdir().unwrap();
        let files = ["b.NEF", "a.JPG", "c.jpg"].map(|n| dir.path().join(n));
        std::fs::write(&files[0], [1, 2]).unwrap();
        std::fs::write(&files[1], [1]).unwrap();
        let edits = HashMap::from([(
            files[0].clone(),
            Edits {
                rating: -1,
                label: 9,
                ..Default::default()
            },
        )]);
        for (sort, expected) in [
            (Sort::RatingAsc, [0, 1, 2]),
            (Sort::Label, [1, 2, 0]),
            (Sort::LabelDesc, [0, 1, 2]),
            (Sort::FileType, [1, 2, 0]),
            (Sort::Largest, [0, 1, 2]),
            (Sort::Smallest, [1, 0, 2]),
        ] {
            let items = visible(
                &files,
                &edits,
                &Filter {
                    sort,
                    ..Default::default()
                },
            );
            assert_eq!(
                items.iter().map(|item| &item.path).collect::<Vec<_>>(),
                expected.map(|i| &files[i]),
                "{sort:?}"
            );
        }
    }
    #[test]
    fn no_ambiguous_merge() {
        let files = ["a/x.NEF", "b/x.jpg", "a/x.jpeg", "a/X.JPG"].map(PathBuf::from);
        assert_eq!(
            visible(
                &files,
                &HashMap::new(),
                &Filter {
                    pair: true,
                    ..Default::default()
                }
            )
            .len(),
            4
        );
    }

    #[test]
    fn paste_fields_all_transfers_every_adjustment_and_preserves_review_bypass_and_camera_fit() {
        let mut src_curve = FreeCurve {
            active: true,
            ..Default::default()
        };
        src_curve.insert([0.25, 0.35]).unwrap();
        src_curve.insert([0.75, 0.85]).unwrap();
        let mut dst_curve = FreeCurve {
            active: true,
            ..Default::default()
        };
        dst_curve.insert([0.5, 0.4]).unwrap();

        let source = Edits {
            rating: 5,
            label: 7,
            protected: true,
            ev: 1.25,
            warmth: 0.3,
            wb_preset: 4,
            wb_kelvin: 5200,
            tint: -0.2,
            mid: 0.15,
            shadows: 0.4,
            highlights: -0.35,
            contrast: 0.25,
            saturation: 0.2,
            bypass: true,
            disabled_groups: 0b010101,
            style: 2,
            monochrome: true,
            bw_mix: [0.15, -0.2, 0., 0.1, 0., 0.3, 0., -0.1],
            native_wb: 3,
            native_kelvin: 6000,
            native_picture: 3,
            native_adl: 4,
            native_process: 1,
            native_tint: Some(0.5),
            native_pc_contrast: Some(0.5),
            native_pc_saturation: Some(0.5),
            native_pc_brightness: Some(0.5),
            native_pc_hue: Some(0.5),
            native_pc_sharpness: Some(0.5),
            native_pc_clarity: Some(0.5),
            native_pc_mid_sharp: Some(0.5),
            native_flex_tone: None,
            native_flex_mixer: None,
            native_flex_grading: None,
            native_flex_shared: None,
            native_nr: 0,
            native_dehaze: None,
            native_portrait: None,
            native_grain: None,
            brightness: 0.1,
            dehaze: 0.3,
            hue: 15.0,
            color_boost: 0.45,
            lch: [0.1, -0.2, 0.3],
            skin_softness: 0.4,
            skin_tone: -0.15,
            patches: [
                ClonePatch {
                    active: true,
                    source: [0.2, 0.3],
                    target: [0.6, 0.7],
                    radius: 0.08,
                },
                ClonePatch::default(),
                ClonePatch::default(),
                ClonePatch::default(),
                ClonePatch::default(),
                ClonePatch::default(),
                ClonePatch::default(),
                ClonePatch::default(),
            ],
            raw_denoise: 45,
            ai_denoise: 0,
            ai_model: 0,
            ai_detail: 0,
            ai_last_amount: 0,
            denoise: 0.5,
            sharpness: 1.5,
            quick_sharp: 0.2,
            mid_sharp: -0.1,
            clarity: 0.35,
            dynamic_tone: 0.6,
            dynamic_tone_explicit: true,
            grain: 0.25,
            grain_seed: 42,
            negative: true,
            local: [
                LocalPoint {
                    active: true,
                    position: [0.4, 0.6],
                    radius: 0.2,
                    ev: 0.75,
                    saturation: -0.25,
                },
                LocalPoint::default(),
                LocalPoint::default(),
                LocalPoint::default(),
                LocalPoint::default(),
                LocalPoint::default(),
                LocalPoint::default(),
                LocalPoint::default(),
            ],
            masks: {
                let mut masks = crate::masks::MaskStack::default();
                let i = masks.add_layer().unwrap();
                masks.layers[i].adjustments.ev = 0.5;
                masks
                    .push_component(
                        i,
                        crate::masks::MaskOp::Add,
                        crate::masks::MaskShape::default(),
                    )
                    .unwrap();
                masks
            },
            turns: 1,
            straighten: 2.5,
            perspective: [0.1, -0.2],
            camera_fit: None,
            distortion: -0.3,
            vignette: 0.25,
            levels: [0.05, 0.08],
            tone_ends: [-0.2, 0.3],
            curves: [[0.05, -0.05, 0.1]; 4],
            free_curves: [
                src_curve,
                FreeCurve::default(),
                FreeCurve::default(),
                FreeCurve::default(),
            ],
            smooth_curves: true,
            crop: [0.05, 0.1, 0.15, 0.2],
        };
        let target = Edits {
            rating: -1,
            label: 2,
            protected: false,
            ev: -0.5,
            warmth: -0.4,
            wb_preset: 1,
            wb_kelvin: 3200,
            tint: 0.3,
            mid: -0.2,
            shadows: -0.1,
            highlights: 0.2,
            contrast: -0.3,
            saturation: -0.25,
            bypass: false,
            disabled_groups: 0b101010,
            style: 1,
            monochrome: false,
            bw_mix: [0.; 8],
            native_wb: 1,
            native_kelvin: 4500,
            native_picture: 5,
            native_adl: 2,
            native_process: 1,
            native_tint: Some(0.5),
            native_pc_contrast: Some(0.5),
            native_pc_saturation: Some(0.5),
            native_pc_brightness: Some(0.5),
            native_pc_hue: Some(0.5),
            native_pc_sharpness: Some(0.5),
            native_pc_clarity: Some(0.5),
            native_pc_mid_sharp: Some(0.5),
            native_flex_tone: None,
            native_flex_mixer: None,
            native_flex_grading: None,
            native_flex_shared: None,
            native_nr: 0,
            native_dehaze: None,
            native_portrait: None,
            native_grain: None,
            brightness: -0.15,
            dehaze: -0.2,
            hue: -30.0,
            color_boost: -0.1,
            lch: [-0.3, 0.2, -0.1],
            skin_softness: 0.1,
            skin_tone: 0.2,
            patches: [ClonePatch::default(); 8],
            raw_denoise: 10,
            ai_denoise: 0,
            ai_model: 0,
            ai_detail: 0,
            ai_last_amount: 0,
            denoise: 0.1,
            sharpness: 0.2,
            quick_sharp: -0.3,
            mid_sharp: 0.4,
            clarity: -0.15,
            dynamic_tone: 0.1,
            dynamic_tone_explicit: false,
            grain: 0.05,
            grain_seed: 99,
            negative: false,
            local: [LocalPoint::default(); 8],
            masks: Default::default(),
            turns: 3,
            straighten: -1.5,
            perspective: [-0.2, 0.15],
            camera_fit: None,
            distortion: 0.2,
            vignette: -0.15,
            levels: [0.02, 0.03],
            tone_ends: [0.1, -0.1],
            curves: [[-0.02, 0.03, -0.04]; 4],
            free_curves: [
                dst_curve,
                FreeCurve::default(),
                FreeCurve::default(),
                FreeCurve::default(),
            ],
            smooth_curves: false,
            crop: [0.01, 0.02, 0.03, 0.04],
        };
        source.validate().unwrap();
        target.validate().unwrap();

        let all = PasteFields::all().apply(target, source);
        all.validate().unwrap();

        // Exhaustive destructuring ensures any new Edits field fails to compile until covered.
        let Edits {
            rating,
            label,
            protected,
            bypass,
            camera_fit,
            ev,
            warmth,
            wb_preset,
            wb_kelvin,
            tint,
            mid,
            shadows,
            highlights,
            contrast,
            saturation,
            disabled_groups,
            style,
            monochrome,
            bw_mix,
            native_wb,
            native_kelvin,
            native_picture,
            native_adl,
            native_process,
            native_tint,
            native_pc_contrast,
            native_pc_saturation,
            native_pc_brightness,
            native_pc_hue,
            native_pc_sharpness,
            native_pc_clarity,
            native_pc_mid_sharp,
            native_flex_tone,
            native_flex_mixer,
            native_flex_grading,
            native_flex_shared,
            native_nr,
            native_dehaze,
            native_portrait,
            native_grain,
            brightness,
            dehaze,
            hue,
            color_boost,
            lch,
            skin_softness,
            skin_tone,
            patches,
            raw_denoise,
            ai_denoise,
            ai_model,
            ai_detail,
            ai_last_amount,
            denoise,
            sharpness,
            quick_sharp,
            mid_sharp,
            clarity,
            dynamic_tone,
            dynamic_tone_explicit,
            grain,
            grain_seed,
            negative,
            local,
            masks,
            turns,
            straighten,
            perspective,
            distortion,
            vignette,
            levels,
            tone_ends,
            curves,
            free_curves,
            smooth_curves,
            crop,
        } = all;

        assert_eq!(rating, target.rating);
        assert_eq!(label, target.label);
        assert_eq!(protected, target.protected);
        assert_eq!(bypass, target.bypass);
        assert_eq!(camera_fit, target.camera_fit);

        assert_eq!(ev, source.ev);
        assert_eq!(warmth, source.warmth);
        assert_eq!(wb_preset, source.wb_preset);
        assert_eq!(wb_kelvin, source.wb_kelvin);
        assert_eq!(tint, source.tint);
        assert_eq!(mid, source.mid);
        assert_eq!(shadows, source.shadows);
        assert_eq!(highlights, source.highlights);
        assert_eq!(contrast, source.contrast);
        assert_eq!(saturation, source.saturation);
        assert_eq!(disabled_groups, source.disabled_groups);
        assert_eq!(style, source.style);
        assert_eq!(monochrome, source.monochrome);
        assert_eq!(bw_mix, source.bw_mix);
        assert_eq!(native_wb, source.native_wb);
        assert_eq!(native_kelvin, source.native_kelvin);
        assert_eq!(native_picture, source.native_picture);
        assert_eq!(native_adl, source.native_adl);
        assert_eq!(native_process, source.native_process);
        assert_eq!(native_tint, source.native_tint);
        assert_eq!(native_pc_contrast, source.native_pc_contrast);
        assert_eq!(native_pc_saturation, source.native_pc_saturation);
        assert_eq!(native_pc_brightness, source.native_pc_brightness);
        assert_eq!(native_pc_hue, source.native_pc_hue);
        assert_eq!(native_pc_sharpness, source.native_pc_sharpness);
        assert_eq!(native_pc_clarity, source.native_pc_clarity);
        assert_eq!(native_pc_mid_sharp, source.native_pc_mid_sharp);
        assert_eq!(native_flex_tone, source.native_flex_tone);
        assert_eq!(native_flex_mixer, source.native_flex_mixer);
        assert_eq!(native_flex_grading, source.native_flex_grading);
        assert_eq!(native_flex_shared, source.native_flex_shared);
        assert_eq!(native_nr, source.native_nr);
        assert_eq!(native_dehaze, source.native_dehaze);
        assert_eq!(native_portrait, source.native_portrait);
        assert_eq!(native_grain, source.native_grain);

        assert_eq!(brightness, source.brightness);
        assert_eq!(dehaze, source.dehaze);
        assert_eq!(hue, source.hue);
        assert_eq!(color_boost, source.color_boost);
        assert_eq!(lch, source.lch);
        assert_eq!(skin_softness, source.skin_softness);
        assert_eq!(skin_tone, source.skin_tone);
        assert_eq!(patches, source.patches);
        assert_eq!(raw_denoise, source.raw_denoise);
        assert_eq!(ai_denoise, source.ai_denoise);
        assert_eq!(ai_model, source.ai_model);
        assert_eq!(ai_detail, source.ai_detail);
        assert_eq!(ai_last_amount, source.ai_last_amount);
        assert_eq!(denoise, source.denoise);
        assert_eq!(sharpness, source.sharpness);
        assert_eq!(quick_sharp, source.quick_sharp);
        assert_eq!(mid_sharp, source.mid_sharp);
        assert_eq!(clarity, source.clarity);
        assert_eq!(dynamic_tone, source.dynamic_tone);
        assert_eq!(dynamic_tone_explicit, source.dynamic_tone_explicit);
        assert_eq!(grain, source.grain);
        assert_eq!(grain_seed, source.grain_seed);
        assert_eq!(negative, source.negative);
        assert_eq!(local, source.local);
        assert_eq!(masks, source.masks);
        assert_eq!(turns, source.turns);
        assert_eq!(straighten, source.straighten);
        assert_eq!(perspective, source.perspective);
        assert_eq!(distortion, source.distortion);
        assert_eq!(vignette, source.vignette);
        assert_eq!(levels, source.levels);
        assert_eq!(tone_ends, source.tone_ends);
        assert_eq!(curves, source.curves);
        assert_eq!(free_curves, source.free_curves);
        assert_eq!(smooth_curves, source.smooth_curves);
        assert_eq!(crop, source.crop);

        // Sequential application of the 7 disjoint groups must equal PasteFields::all().
        let groups = [
            PasteFields {
                exposure: true,
                ..Default::default()
            },
            PasteFields {
                white_balance: true,
                ..Default::default()
            },
            PasteFields {
                curves: true,
                ..Default::default()
            },
            PasteFields {
                geometry: true,
                ..Default::default()
            },
            PasteFields {
                local: true,
                ..Default::default()
            },
            PasteFields {
                color: true,
                ..Default::default()
            },
            PasteFields {
                style: true,
                ..Default::default()
            },
        ];
        let mut combined = target;
        for group in groups {
            assert!(group.any());
            combined = group.apply(combined, source);
        }
        assert_eq!(combined, all);
    }

    #[test]
    fn non_finite_inactive_slots_and_nan_curve_moves_are_rejected() {
        let mut bad_local = Edits::default();
        bad_local.local[0].position[0] = f32::NAN;
        assert!(bad_local.validate().is_err());

        let mut bad_patch = Edits::default();
        bad_patch.patches[1].radius = f32::INFINITY;
        assert!(bad_patch.validate().is_err());

        let mut bad_curve = Edits::default();
        bad_curve.free_curves[0].nodes[3][1] = f32::NEG_INFINITY;
        assert!(bad_curve.validate().is_err());

        let mut curve = FreeCurve {
            active: true,
            ..Default::default()
        };
        curve.insert([0.5, 0.5]).unwrap();
        assert!(curve.insert([f32::NAN, 0.5]).is_none());
        curve.move_node(0, [f32::NAN, 0.2]);
        curve.move_node(0, [0.4, f32::INFINITY]);
        assert_eq!(curve.nodes[0], [0.5, 0.5]);
        assert!(curve.valid());
    }
}

#[test]
fn apple_double_files_are_not_photos_or_import_candidates() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["._IMG.NEF", "._IMG.JPG", "IMG.NEF"] {
        std::fs::write(dir.path().join(name), []).unwrap();
    }
    assert_eq!(scan(dir.path()).unwrap(), [dir.path().join("IMG.NEF")]);
    assert_eq!(
        crate::ingest::inventory(dir.path(), true).unwrap(),
        [PathBuf::from("IMG.NEF")]
    );
}

#[test]
fn dot_hidden_discovery_ignores_files_and_descendants_not_explicit_roots() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join(".chosen-root");
    for child in ["visible", ".hidden", "visible/.nested", ".hidden/visible"] {
        std::fs::create_dir_all(root.join(child)).unwrap();
    }
    for name in [
        "visible.JPG",
        "照片.PNG",
        ".thumb.NEF",
        ".隐藏.JPG",
        "._sidecar.NEF",
        ".DS_Store",
        "visible/real.NEF",
        "visible/.secret.PNG",
        "visible/.nested/ghost.JPG",
        ".hidden/inside.JPG",
        ".hidden/visible/explicit.PNG",
    ] {
        std::fs::write(root.join(name), name.as_bytes()).unwrap();
    }
    let mut expected = vec![root.join("visible.JPG"), root.join("照片.PNG")];
    expected.sort();
    assert_eq!(scan(&root).unwrap(), expected);
    let mut recursive = vec![
        PathBuf::from("visible.JPG"),
        PathBuf::from("照片.PNG"),
        PathBuf::from("visible/real.NEF"),
    ];
    recursive.sort();
    assert_eq!(crate::ingest::inventory(&root, true).unwrap(), recursive);
    assert_eq!(
        crate::ingest::inventory(&root, false).unwrap(),
        expected
            .iter()
            .map(|p| p.strip_prefix(&root).unwrap().to_owned())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        scan(&root.join(".hidden")).unwrap(),
        [root.join(".hidden/inside.JPG")]
    );
    let mut explicit = vec![
        PathBuf::from("inside.JPG"),
        PathBuf::from("visible/explicit.PNG"),
    ];
    explicit.sort();
    assert_eq!(
        crate::ingest::inventory(&root.join(".hidden"), true).unwrap(),
        explicit
    );
    assert!(is_photo(&root.join(".thumb.NEF"))); // Explicitly selected genuine image.
    assert!(!is_photo(&root.join("._sidecar.NEF"))); // AppleDouble remains unsupported.
    let out = tempfile::tempdir().unwrap();
    let copied = crate::ingest::copy_directory(&root, out.path(), true, |_, _, _| {}).unwrap();
    assert_eq!(copied.copied, recursive.len());
    assert!(copied.errors.is_empty());
    for rel in recursive {
        assert_eq!(
            std::fs::read(root.join(&rel)).unwrap(),
            std::fs::read(out.path().join(&rel)).unwrap()
        );
    }
    for name in [
        ".thumb.NEF",
        ".隐藏.JPG",
        "._sidecar.NEF",
        ".DS_Store",
        "visible/.secret.PNG",
        "visible/.nested/ghost.JPG",
        ".hidden/inside.JPG",
    ] {
        assert_eq!(std::fs::read(root.join(name)).unwrap(), name.as_bytes());
        assert!(!out.path().join(name).exists());
    }
}
