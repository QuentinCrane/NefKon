//! Exchange the four point lists of an enabled NX Studio LevelsCurves filter.
//! Accept only the observed neutral level settings and fixed endpoints. Never
//! reserialize the surrounding XML or carry a curve across an unknown variant.
use super::*;
use crate::catalog::FreeCurve;
use serde::{Deserialize, Serialize};
use std::ops::Range;

const CHANNELS: [&str; 4] = ["luminance", "red", "green", "blue"];
const UNSUPPORTED: &str = "仅支持已启用、色阶为默认值的 RGB 和红绿蓝四通道曲线";
const HEADER: &str = r#"<filter id="nik::LevelsCurves"><active>true</active><parameters>"#;
const START: &str = r#"<pointOfPoints x="0" y="0"/>"#;
const END: &str = r#"<pointOfPoints x="1" y="1"/>"#;

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CurveSet([FreeCurve; 4]);

impl CurveSet {
    pub fn from_edits(edit: &Edits) -> Result<Self> {
        if edit.bypass || edit.disabled_groups & 8 != 0 {
            return Err("请先启用曲线调整".into());
        }
        if edit.levels != [0.; 2] || edit.curves != [[0.; 3]; 4] {
            return Err("本地有色阶或固定三点调整，仅能同步自由节点曲线".into());
        }
        let mut curves = Self::default();
        for (out, channel) in curves.0.iter_mut().zip(edit.free_curves) {
            if !channel.valid() || (!channel.active && channel.count != 0) {
                return Err("本地有无效或暂时停用的曲线节点".into());
            }
            if channel.count != 0 {
                let n = usize::from(channel.count);
                out.active = true;
                out.count = channel.count;
                out.nodes[..n].copy_from_slice(&channel.nodes[..n]);
            }
        }
        Ok(curves)
    }

    pub fn apply(self, mut edit: Edits) -> Result<Edits> {
        let prior = Self::from_edits(&edit)?;
        if !self.valid() {
            return Err("曲线节点无效".into());
        }
        if prior != self {
            edit.smooth_curves = self.0.iter().any(|c| c.active);
        }
        for (i, curve) in self.0.into_iter().enumerate() {
            if prior.0[i] != curve {
                edit.free_curves[i] = curve;
            }
        }
        edit.validate()?;
        Ok(edit)
    }

    pub(super) fn valid(&self) -> bool {
        self.0.iter().all(|c| {
            c.valid()
                && c.active == (c.count > 0)
                && c.nodes[usize::from(c.count)..]
                    .iter()
                    .all(|p| *p == [0.; 2])
        })
    }

    pub fn channels(&self) -> &[FreeCurve; 4] {
        &self.0
    }
}

fn encode(text: &str) -> String {
    text.replace('<', "&lt;").replace('>', "&gt;")
}

fn coord(input: &mut &str, suffix: &str) -> Result<f32> {
    let (number, tail) = input.split_once(suffix).ok_or(UNSUPPORTED)?;
    if number.len() > 32 || !number.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return Err(UNSUPPORTED.into());
    }
    let value = number.parse::<f64>()?;
    let rounded = value as f32;
    if !(0.0..=1.0).contains(&value) || (f64::from(rounded) - value).abs() > 1e-12 {
        return Err("曲线点精度超出范围".into());
    }
    *input = tail;
    Ok(rounded)
}

fn prefix(channel: &str) -> String {
    let mut text = String::new();
    for (name, value) in [
        ("ymax", 1),
        ("ymin", 0),
        ("black", 0),
        ("gammaVal", 1),
        ("white", 1),
    ] {
        text.push_str(&format!(
            r#"<double name="Curves.{channel}.{name}">{value}</double>"#
        ));
    }
    text.push_str(&format!(
        r#"<points name="Curves.{channel}.pointsOut">{START}"#
    ));
    text
}

struct Payload {
    curves: CurveSet,
    ranges: [Range<usize>; 4],
}

impl Payload {
    fn parse(xml: &str) -> Result<Self> {
        let doc = Document::parse(xml)?;
        let container = exchange::verified_container(&doc, xml)?;
        let edits = unique(
            container
                .children()
                .filter(|n| n.has_tag_name((NINE, "NineEdits"))),
        )?
        .ok_or(UNSUPPORTED)?;
        let inner = edits.text().ok_or(UNSUPPORTED)?;
        let nested = Document::parse(inner)?;
        let root = nested.root_element();
        let node = unique(
            nested
                .descendants()
                .filter(|n| n.attribute("id") == Some("nik::LevelsCurves")),
        )?
        .ok_or(UNSUPPORTED)?;
        if !root.has_tag_name("userData") || node.parent_element() != Some(root) {
            return Err(UNSUPPORTED.into());
        }
        let raw = &inner[node.range()];
        let mut rest = raw.strip_prefix(HEADER).ok_or(UNSUPPORTED)?;
        let outer = edits.first_child().ok_or(UNSUPPORTED)?.range();
        let encoded = encode(raw);
        let mut hits = xml[outer.clone()].match_indices(&encoded);
        let start = outer.start + hits.next().ok_or(UNSUPPORTED)?.0;
        if hits.next().is_some() {
            return Err(UNSUPPORTED.into());
        }
        let mut offset = start + encode(HEADER).len();
        let mut curves = CurveSet::default();
        let mut ranges = [const { 0..0 }; 4];
        for (i, name) in CHANNELS.iter().enumerate() {
            let header = prefix(name);
            rest = rest.strip_prefix(&header).ok_or(UNSUPPORTED)?;
            offset += encode(&header).len();
            let before = rest;
            let curve = &mut curves.0[i];
            while !rest.starts_with(END) {
                rest = rest
                    .strip_prefix(r#"<pointOfPoints x=""#)
                    .ok_or(UNSUPPORTED)?;
                let x = coord(&mut rest, r#"" y=""#)?;
                let y = coord(&mut rest, r#""/>"#)?;
                let n = usize::from(curve.count);
                if n >= curve.nodes.len() {
                    return Err("每通道最多支持 8 个内部节点".into());
                }
                curve.nodes[n] = [x, y];
                curve.count += 1;
                curve.active = true;
            }
            let size = encode(&before[..before.len() - rest.len()]).len();
            ranges[i] = offset..offset + size;
            let footer = format!("{END}</points>");
            rest = rest.strip_prefix(&footer).ok_or(UNSUPPORTED)?;
            offset += size + encode(&footer).len();
        }
        if rest != "</parameters></filter>" || !curves.valid() {
            return Err(UNSUPPORTED.into());
        }
        Ok(Self { curves, ranges })
    }
}

impl Snapshot {
    pub fn curves(&self) -> Result<CurveSet> {
        Ok(Payload::parse(&self.xml)?.curves)
    }

    pub(super) fn with_curves(&self, target: CurveSet) -> Result<String> {
        if !target.valid() {
            return Err("无效曲线节点".into());
        }
        let prior = Payload::parse(&self.xml)?;
        let mut xml = self.xml.clone();
        for (i, range) in prior.ranges.into_iter().enumerate().rev() {
            let channel = target.0[i];
            if channel == prior.curves.0[i] {
                continue;
            }
            let mut body = String::new();
            for &[x, y] in &channel.nodes[..usize::from(channel.count)] {
                body.push_str(&format!(
                    r#"<pointOfPoints x="{}" y="{}"/>"#,
                    f64::from(x),
                    f64::from(y)
                ));
            }
            xml.replace_range(range, &encode(&body));
        }
        if xml.len() as u64 > LIMIT
            || Payload::parse(&xml)?.curves != target
            || parse(&xml)? != self.fields
        {
            return Err("曲线写入校验失败".into());
        }
        Ok(xml)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nikon::exchange::tests::{sample, snapshot};

    const MASTER: &str = r#"<pointOfPoints x="0.49670332670211792" y="0.75000005960464478"/>"#;
    const RED: &str = r#"<pointOfPoints x="0.49670332670211792" y="0.30797111988067627"/>"#;

    fn example(rgb: &str, red: &str) -> String {
        let mut node = HEADER.to_owned();
        for (channel, points) in CHANNELS.iter().zip([rgb, red, "", ""]) {
            node.push_str(&prefix(channel));
            node.push_str(points);
            node.push_str(END);
            node.push_str("</points>");
        }
        node.push_str("</parameters></filter>");
        sample().replace("&lt;/userData", &format!("{}&lt;/userData", encode(&node)))
    }

    #[test]
    fn transfer_points_without_touching_other_channels_or_hidden_controls() {
        let src = example(MASTER, RED);
        let original = snapshot(src.clone());
        let curves = original.curves().unwrap();
        assert_eq!(curves.channels().map(|c| c.count), [1, 1, 0, 0]);
        assert_eq!(original.with_curves(curves).unwrap(), src);
        let edit = Edits {
            rating: 3,
            ev: 0.5,
            crop: [0.1; 4],
            ..Default::default()
        };
        let mut updated = curves.apply(edit).unwrap();
        assert_eq!(
            updated,
            Edits {
                free_curves: curves.0,
                smooth_curves: true,
                ..edit
            }
        );
        updated.free_curves[0].move_node(0, [0.25, 0.625]);
        let new = CurveSet::from_edits(&updated).unwrap();
        let xml = original.with_curves(new).unwrap();
        assert_eq!(xml, example(r#"<pointOfPoints x="0.25" y="0.625"/>"#, RED));
        assert_eq!(snapshot(xml).curves().unwrap(), new);
        let straight = original.with_curves(CurveSet::default()).unwrap();
        assert_eq!(straight, example("", ""));
        assert_eq!(CurveSet::default().apply(updated).unwrap(), edit);
        for incompatible in [
            Edits {
                bypass: true,
                ..edit
            },
            Edits {
                disabled_groups: 8,
                ..edit
            },
            Edits {
                levels: [0.1, 0.],
                ..edit
            },
            Edits {
                curves: [[0.1; 3]; 4],
                ..edit
            },
        ] {
            assert!(curves.apply(incompatible).is_err());
        }
        updated.free_curves[0].active = false;
        assert!(CurveSet::from_edits(&updated).is_err());
    }

    #[test]
    fn reject_unsupported_structures_without_disabling_exposure() {
        let points: String = (1..=9)
            .map(|i| format!(r#"<pointOfPoints x="{}" y="0.5"/>"#, f64::from(i) / 16.))
            .collect();
        let valid = example(MASTER, RED);
        for xml in [
            example(&points, RED),
            example(&MASTER.repeat(2), RED),
            example(r#"<pointOfPoints x="0.5" y="NaN"/>"#, RED),
            example(r#"<pointOfPoints x="0.75" y="1.5"/>"#, RED),
            valid.replace("1.11 W", "1.12 W"),
            valid.replace("gammaVal\"&gt;1", "gammaVal\"&gt;2"),
            valid.replace("Curves.blue", "Curves.green"),
            valid.replace(
                "LevelsCurves\"&gt;&lt;active&gt;true",
                "LevelsCurves\"&gt;&lt;active&gt;false",
            ),
            valid.replace("pointOfPoints x=", "pointOfPoints extra=\"1\" x="),
            valid.replace(
                "&lt;/userData",
                "&lt;filter id=\"nik::LevelsCurves\"/&gt;&lt;/userData",
            ),
        ] {
            let s = snapshot(xml);
            assert!(s.curves().is_err());
            assert_eq!(s.fields().exposure_ev, Some(1.));
        }
    }

    #[test]
    #[ignore = "requires the private Z30 CURVE-001 and batch sidecars in NEFKON_CURVE_SIDECARS"]
    fn observed_sidecars_round_trip_without_modifying_other_filters() -> Result<()> {
        let dir = std::path::PathBuf::from(
            std::env::var_os("NEFKON_CURVE_SIDECARS").ok_or("missing reference directory")?,
        );
        for id in [4333, 4335, 4345, 4405] {
            let original = Snapshot::open(&dir.join(format!("DSC_{id}.NEF.nksc")))?;
            let curves = original.curves()?;
            assert_eq!(curves.channels().map(|c| c.count), [1, 1, 0, 0]);
            assert_eq!(original.with_curves(curves)?, original.xml);
            let mut local = curves.apply(Edits::default())?;
            local.free_curves[0].move_node(0, [0.25, 0.625]);
            let changed = original.with_curves(CurveSet::from_edits(&local)?)?;
            assert_eq!(
                changed,
                original.xml.replace(
                    &encode(MASTER),
                    &encode(r#"<pointOfPoints x="0.25" y="0.625"/>"#)
                )
            );
            original.check_current()?;
        }
        Ok(())
    }
}
