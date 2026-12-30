//! Independent, stable photographic look identifiers and parameters.
//! These are original display-tone presets, not Nikon/Adobe proprietary profiles.
//! Existing recipe codes 0..=3 preserve exact historic arithmetic.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub id: u8,
    pub name_zh: &'static str,
    pub name_en: &'static str,
    pub contrast: f32,
    pub saturation: f32,
    pub shadows: f32,
    pub highlights: f32,
    pub brightness: f32,
    pub monochrome: bool,
}

// Stable, homogeneous const preset table; keep these exact numeric values explicit.
#[allow(clippy::too_many_arguments)]
const fn look(
    id: u8,
    name_zh: &'static str,
    name_en: &'static str,
    contrast: f32,
    saturation: f32,
    shadows: f32,
    highlights: f32,
    brightness: f32,
    monochrome: bool,
) -> Look {
    Look {
        id,
        name_zh,
        name_en,
        contrast,
        saturation,
        shadows,
        highlights,
        brightness,
        monochrome,
    }
}

/// Add IDs only at the end: recipe IDs are a persisted wire contract.
pub const LOOKS: [Look; 11] = [
    look(0, "标准", "Standard", 0., 0., 0., 0., 0., false),
    look(1, "柔和", "Soft", -0.16, 0., 0., 0., 0., false),
    look(2, "鲜艳", "Vivid", 0.20, 0.22, 0., 0., 0., false),
    look(3, "单色", "Monochrome", 0., 0., 0., 0., 0., true),
    look(4, "自然", "Natural", -0.08, -0.08, 0., 0., 0., false),
    look(
        5, "人像", "Portrait", -0.10, -0.04, 0.05, -0.05, 0.10, false,
    ),
    look(6, "风景", "Landscape", 0.22, 0.16, -0.05, 0.03, 0., false),
    look(7, "平坦", "Flat", -0.52, -0.18, 0.16, -0.18, 0., false),
    look(
        8,
        "丰富色调人像",
        "Rich-toned portrait",
        -0.03,
        0.06,
        0.08,
        -0.08,
        0.03,
        false,
    ),
    look(
        9,
        "平坦单色",
        "Flat monochrome",
        -0.35,
        0.,
        0.08,
        -0.08,
        0.,
        true,
    ),
    look(
        10,
        "深色调单色",
        "Deep monochrome",
        0.35,
        0.,
        -0.10,
        0.06,
        0.,
        true,
    ),
];

pub const MAX_STYLE: u8 = LOOKS.len() as u8 - 1;

pub fn get(id: u8) -> &'static Look {
    LOOKS.get(usize::from(id)).unwrap_or(&LOOKS[0])
}

/// Independent range presets share the existing normalized dynamic_tone wire
/// value. No new recipe field, rounding, or implicit auto adjustment.
pub const DYNAMIC_LEVELS: [(&str, f32); 5] = [
    ("关闭", 0.0),
    ("低", 0.25),
    ("标准", 0.5),
    ("高", 0.75),
    ("极高", 1.0),
];

pub fn dynamic_level_name(value: f32) -> &'static str {
    DYNAMIC_LEVELS
        .iter()
        .find(|(_, v)| *v == value)
        .map_or("自定义", |(name, _)| name)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_ids_and_range_labels() {
        for (i, look) in LOOKS.iter().enumerate() {
            assert_eq!(look.id as usize, i);
            assert_eq!(get(i as u8).name_zh, look.name_zh);
            assert!(
                LOOKS[..i]
                    .iter()
                    .all(|x| x.name_zh != look.name_zh && x.name_en != look.name_en)
            );
        }
        assert_eq!(get(255).id, 0);
        for (label, value) in DYNAMIC_LEVELS {
            assert_eq!(dynamic_level_name(value), label);
        }
        assert_eq!(dynamic_level_name(0.4), "自定义");
    }
}
