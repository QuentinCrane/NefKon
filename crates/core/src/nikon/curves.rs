//! Exchange the four point lists of an NX Studio LevelsCurves filter.
//! Distinguish active curves, inactive default curves (`active=false`), and
//! inactive filters with stored nodes. Accept only observed neutral level
//! settings and fixed endpoints. Never reserialize surrounding XML, never forge
//! `sdc:appversion`, and never flip `active=false` without verified NX Studio
//! before/after transition evidence.
use super::*;
use crate::catalog::FreeCurve;
use serde::{Deserialize, Serialize};
use std::ops::Range;

const CHANNELS: [&str; 4] = ["luminance", "red", "green", "blue"];
const UNSUPPORTED: &str = "不支持的尼康曲线结构";
const NON_DEFAULT_LEVELS: &str = "曲线色阶参数非默认值，仅支持色阶为默认值的四通道自由曲线";
const INACTIVE_DEFAULT_ERR: &str = "尼康旁文件中的「色阶和色调曲线」未启用（active=false），当前不会擅自改写 active 标记；请先在 NX Studio 中启用曲线并保存后再同步";
const INACTIVE_WITH_NODES_ERR: &str = "尼康旁文件中的「色阶和色调曲线」处于停用状态（active=false）但保留了历史节点，为避免破坏未启用记录已拒绝同步";
const HEADER_ACTIVE: &str = r#"<filter id="nik::LevelsCurves"><active>true</active><parameters>"#;
const HEADER_INACTIVE: &str =
    r#"<filter id="nik::LevelsCurves"><active>false</active><parameters>"#;
const START: &str = r#"<pointOfPoints x="0" y="0"/>"#;
const END: &str = r#"<pointOfPoints x="1" y="1"/>"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveState {
    /// `<active>true</active>` with neutral levels and fixed `(0,0)-(1,1)` endpoints.
    /// Writable for modifying RGB/R/G/B points and resetting to straight line.
    Active,
    /// `<active>false</active>` with neutral levels, fixed endpoints, and no internal nodes
    /// (observed on macOS NX Studio 1.10.1 Z30 sidecars before enabling Levels & Tone Curve).
    /// Only the observed Mac packet layout permits first-time activation.
    InactiveStraight,
    /// `<active>false</active>` with stored internal nodes; read-only to avoid clobbering disabled edits.
    InactiveWithNodes,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurveInspection {
    pub state: CurveState,
    pub curves: CurveSet,
    pub app_version: &'static str,
    can_activate: bool,
}

impl CurveInspection {
    pub fn writable(&self) -> bool {
        self.state == CurveState::Active
            || (self.state == CurveState::InactiveStraight && self.can_activate)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CurveSet([FreeCurve; 4]);

impl CurveSet {
    pub fn is_straight(&self) -> bool {
        self.0.iter().all(|c| c.count == 0)
    }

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

fn level_prefix(channel: &str) -> String {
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
    text
}

fn points_prefix(channel: &str) -> String {
    format!(r#"<points name="Curves.{channel}.pointsOut">{START}"#)
}

struct Payload {
    state: CurveState,
    variant: exchange::SidecarVariant,
    curves: CurveSet,
    filter_range: Range<usize>,
    mac_subject: Option<Range<usize>>,
    ranges: [Range<usize>; 4],
}

impl Payload {
    fn parse(xml: &str) -> Result<Self> {
        let doc = Document::parse(xml)?;
        let (container, variant) = exchange::verified_container(&doc, xml)?;
        // NX Studio 1.10.1 clears this exact outer subject on first activation.
        // Only accept the observed literal prefix, never a nested XMP description.
        const PREFIX: &str = "<rdf:Description rdf:about=\"";
        let mac_subject = if variant == exchange::SidecarVariant::Mac110
            && xml[container.range()].starts_with(PREFIX)
        {
            let start = container.range().start + PREFIX.len();
            container
                .attribute((RDF, "about"))
                .filter(|s| matches!(*s, "" | "core-sidear-tags/1.0"))
                .filter(|s| {
                    xml[start..]
                        .strip_prefix(*s)
                        .is_some_and(|tail| tail.starts_with('"'))
                })
                .map(|s| start..start + s.len())
        } else {
            None
        };
        let edits = unique(
            container
                .children()
                .filter(|n| n.has_tag_name((NINE, "NineEdits"))),
        )?
        .ok_or("旁文件缺少 NineEdits 调整节点")?;
        let inner = edits.text().ok_or("NineEdits 内容为空")?;
        let nested = Document::parse(inner)?;
        let root = nested.root_element();
        let node = unique(
            nested
                .descendants()
                .filter(|n| n.attribute("id") == Some("nik::LevelsCurves")),
        )?
        .ok_or("旁文件未包含 nik::LevelsCurves 滤镜")?;
        if !root.has_tag_name("userData") || node.parent_element() != Some(root) {
            return Err(UNSUPPORTED.into());
        }
        let raw = &inner[node.range()];
        let (active, header, mut rest) = if let Some(tail) = raw.strip_prefix(HEADER_ACTIVE) {
            (true, HEADER_ACTIVE, tail)
        } else if let Some(tail) = raw.strip_prefix(HEADER_INACTIVE) {
            (false, HEADER_INACTIVE, tail)
        } else {
            return Err(UNSUPPORTED.into());
        };
        let outer = edits.first_child().ok_or(UNSUPPORTED)?.range();
        let encoded = encode(raw);
        let mut hits = xml[outer.clone()].match_indices(&encoded);
        let start = outer.start + hits.next().ok_or(UNSUPPORTED)?.0;
        if hits.next().is_some() {
            return Err("旁文件中存在重复的曲线滤镜片段".into());
        }
        let filter_range = start..start + encoded.len();
        let mut offset = start + encode(header).len();
        let mut curves = CurveSet::default();
        let mut ranges = [const { 0..0 }; 4];
        for (i, name) in CHANNELS.iter().enumerate() {
            let levels = level_prefix(name);
            rest = rest.strip_prefix(&levels).ok_or_else(|| {
                if rest.starts_with(&format!(r#"<double name="Curves.{name}."#)) {
                    NON_DEFAULT_LEVELS
                } else {
                    UNSUPPORTED
                }
            })?;
            offset += encode(&levels).len();
            let points_head = points_prefix(name);
            rest = rest.strip_prefix(&points_head).ok_or_else(|| {
                if rest.starts_with(&format!(r#"<points name="Curves.{name}.pointsOut">"#)) {
                    "曲线首尾端点非默认 (0,0)-(1,1)，暂不支持同步"
                } else {
                    UNSUPPORTED
                }
            })?;
            offset += encode(&points_head).len();
            let before = rest;
            let curve = &mut curves.0[i];
            while !rest.starts_with(END) {
                rest = rest
                    .strip_prefix(r#"<pointOfPoints x=""#)
                    .ok_or("曲线节点或端点结构不受支持")?;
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
        let state = if active {
            CurveState::Active
        } else if curves.is_straight() {
            CurveState::InactiveStraight
        } else {
            CurveState::InactiveWithNodes
        };
        Ok(Self {
            state,
            variant,
            curves,
            filter_range,
            mac_subject,
            ranges,
        })
    }
}

impl Snapshot {
    /// Inspect `nik::LevelsCurves` across both active and inactive (`active=false`) sidecars.
    pub fn inspect_curves(&self) -> Result<CurveInspection> {
        let payload = Payload::parse(&self.xml)?;
        Ok(CurveInspection {
            state: payload.state,
            curves: payload.curves,
            app_version: payload.variant.app_version(),
            can_activate: payload.mac_subject.is_some(),
        })
    }

    pub fn curves(&self) -> Result<CurveSet> {
        let info = self.inspect_curves()?;
        if info.writable() {
            return Ok(info.curves);
        }
        Err(if info.state == CurveState::InactiveWithNodes {
            INACTIVE_WITH_NODES_ERR
        } else {
            INACTIVE_DEFAULT_ERR
        }
        .into())
    }

    // For a curve-scoped agreement only, neutralize the known Mac subject
    // transition too. The real packet stays untouched on a straight-line no-op.
    pub(super) fn neutral_curves(&self) -> Result<String> {
        let mut xml = self.with_curves(CurveSet::default())?;
        if let Some(range) = Payload::parse(&xml)?.mac_subject {
            xml.replace_range(range, "");
        }
        Ok(xml)
    }

    pub(super) fn with_curves(&self, target: CurveSet) -> Result<String> {
        if !target.valid() {
            return Err("无效曲线节点".into());
        }
        let prior = Payload::parse(&self.xml)?;
        match prior.state {
            CurveState::InactiveWithNodes => return Err(INACTIVE_WITH_NODES_ERR.into()),
            CurveState::InactiveStraight => {
                if target.is_straight() {
                    // Resetting an already-inactive straight curve is an exact byte-for-byte no-op.
                    return Ok(self.xml.clone());
                }
                if prior.mac_subject.is_none() {
                    return Err(INACTIVE_DEFAULT_ERR.into());
                }
            }
            CurveState::Active => {}
        }
        let mut xml = self.xml.clone();
        for (i, range) in prior.ranges.into_iter().enumerate().rev() {
            let channel = target.0[i];
            if channel == prior.curves.0[i] {
                continue;
            }
            let mut body = String::new();
            for &[x, y] in &channel.nodes[..usize::from(channel.count)] {
                // Match NX's 17 significant digits for Mac control points.
                let coord = |v: f32| {
                    let n = f64::from(v);
                    if prior.mac_subject.is_none() || n == 0. {
                        return n.to_string();
                    }
                    let places = (16. - n.log10().floor()) as usize;
                    format!("{n:.places$}")
                        .trim_end_matches('0')
                        .trim_end_matches('.')
                        .to_owned()
                };
                body.push_str(&format!(
                    r#"<pointOfPoints x="{}" y="{}"/>"#,
                    coord(x),
                    coord(y)
                ));
            }
            xml.replace_range(range, &encode(&body));
        }
        let mut expected_state = prior.state;
        let mut expected_prefix = self.xml[..prior.filter_range.start].to_owned();
        if let Some(subject) = prior.mac_subject {
            let start = prior.filter_range.start;
            if prior.state == CurveState::InactiveStraight {
                xml.replace_range(
                    start..start + encode(HEADER_INACTIVE).len(),
                    &encode(HEADER_ACTIVE),
                );
                xml.replace_range(subject.clone(), "");
                expected_prefix.replace_range(subject, "");
                expected_state = CurveState::Active;
            } else if target.is_straight() && !prior.curves.is_straight() {
                xml.replace_range(
                    start..start + encode(HEADER_ACTIVE).len(),
                    &encode(HEADER_INACTIVE),
                );
                expected_state = CurveState::InactiveStraight;
            }
        }
        let verified = Payload::parse(&xml)?;
        let outer_prefix_same = expected_prefix == xml[..verified.filter_range.start];
        let outer_suffix_same =
            self.xml[prior.filter_range.end..] == xml[verified.filter_range.end..];
        let lf_preserved = prior.variant != exchange::SidecarVariant::Mac110 || !xml.contains('\r');
        if xml.len() as u64 > LIMIT
            || verified.state != expected_state
            || verified.variant != prior.variant
            || verified.curves != target
            || parse(&xml)? != self.fields
            || !outer_prefix_same
            || !outer_suffix_same
            || !lf_preserved
        {
            return Err("曲线写入校验失败".into());
        }
        Ok(xml)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nikon::exchange::tests::{sample, sample_mac, snapshot};

    const MASTER: &str = r#"<pointOfPoints x="0.49670332670211792" y="0.75000005960464478"/>"#;
    const RED: &str = r#"<pointOfPoints x="0.49670332670211792" y="0.30797111988067627"/>"#;
    const GREEN: &str = r#"<pointOfPoints x="0.3125" y="0.375"/>"#;
    const BLUE: &str = r#"<pointOfPoints x="0.6875" y="0.625"/>"#;

    fn example_four(base: String, active: bool, channels: [&str; 4]) -> String {
        let mut node = if active {
            HEADER_ACTIVE
        } else {
            HEADER_INACTIVE
        }
        .to_owned();
        for (channel, points) in CHANNELS.iter().zip(channels) {
            node.push_str(&level_prefix(channel));
            node.push_str(&points_prefix(channel));
            node.push_str(points);
            node.push_str(END);
            node.push_str("</points>");
        }
        node.push_str("</parameters></filter>");
        base.replace("&lt;/userData", &format!("{}&lt;/userData", encode(&node)))
    }
    fn example_from(base: String, rgb: &str, red: &str) -> String {
        example_four(base, true, [rgb, red, "", ""])
    }
    fn example(rgb: &str, red: &str) -> String {
        example_from(sample(), rgb, red)
    }

    #[test]
    fn transfer_points_without_touching_other_channels_or_hidden_controls() {
        for base in [sample(), sample_mac()] {
            let src = example_from(base.clone(), MASTER, RED);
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
            assert_eq!(
                xml,
                example_from(base.clone(), r#"<pointOfPoints x="0.25" y="0.625"/>"#, RED)
            );
            assert_eq!(snapshot(xml).curves().unwrap(), new);
            let straight = original.with_curves(CurveSet::default()).unwrap();
            assert_eq!(straight, example_from(base, "", ""));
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
    }

    #[test]
    fn four_channel_combinations_modify_and_reset_on_windows_and_mac() {
        for (base, expected_ver) in [(sample(), "1.11 W"), (sample_mac(), "1.10 M")] {
            // Start with all 4 channels populated (RGB + R + G + B).
            let src = example_four(base.clone(), true, [MASTER, RED, GREEN, BLUE]);
            let snap = snapshot(src.clone());
            let info = snap.inspect_curves().unwrap();
            assert_eq!(info.state, CurveState::Active);
            assert_eq!(info.app_version, expected_ver);
            assert!(info.writable());
            assert_eq!(info.curves.channels().map(|c| c.count), [1, 1, 1, 1]);

            // Modify ONLY green and blue, leaving RGB and Red exact float spellings untouched.
            let mut local = info.curves.apply(Edits::default()).unwrap();
            local.free_curves[2].insert([0.75, 0.875]).unwrap();
            local.free_curves[3].count = 0;
            local.free_curves[3].active = false;
            local.free_curves[3].nodes = [[0.; 2]; 8];
            let target = CurveSet::from_edits(&local).unwrap();
            let written = snap.with_curves(target).unwrap();
            assert_eq!(
                written,
                example_four(
                    base.clone(),
                    true,
                    [
                        MASTER,
                        RED,
                        &format!("{GREEN}<pointOfPoints x=\"0.75\" y=\"0.875\"/>"),
                        "",
                    ]
                )
            );
            assert_eq!(snapshot(written.clone()).curves().unwrap(), target);
            // Reset all 4 channels to straight while preserving <active>true</active> and version.
            let reset = snapshot(written).with_curves(CurveSet::default()).unwrap();
            assert_eq!(reset, example_four(base.clone(), true, ["", "", "", ""]));
            assert!(reset.contains(&format!("<s:appversion>{expected_ver}</s:appversion>")));
            if expected_ver == "1.10 M" {
                assert!(!reset.contains('\r'));
            }
        }
    }

    #[test]
    fn mac_activation_and_reset_match_observed_subject_and_filter() {
        let base = sample_mac().replace("<rdf:Description ", "<rdf:Description rdf:about=\"\" ");
        let first = base.replace("rdf:about=\"\"", "rdf:about=\"core-sidear-tags/1.0\"");
        let a = example_four(first, false, [""; 4]);
        let b = example_four(base.clone(), true, [MASTER, "", "", ""]);
        let d = example_four(base, false, [""; 4]);
        let active = snapshot(b.clone()).curves().unwrap();
        for input in [&a, &d] {
            let snap = snapshot(input.clone());
            assert!(snap.inspect_curves().unwrap().writable());
            assert_eq!(snap.with_curves(active).unwrap(), b);
            assert_eq!(snap.neutral_curves().unwrap(), d);
        }
        assert_eq!(snapshot(b).with_curves(CurveSet::default()).unwrap(), d);
        let unknown = a.replace("core-sidear-tags/1.0", "custom");
        assert!(snapshot(unknown).with_curves(active).is_err());
    }

    #[test]
    fn inactive_curves_are_distinguished_and_never_forged_active() {
        let mut active_edit = Edits::default();
        active_edit.free_curves[0].active = true;
        active_edit.free_curves[0].insert([0.5, 0.625]).unwrap();
        let non_straight = CurveSet::from_edits(&active_edit).unwrap();

        for (base, expected_ver) in [(sample(), "1.11 W"), (sample_mac(), "1.10 M")] {
            // Inactive straight (real Mac 1.10 M Z30 default state before enabling curves).
            let inactive_src = example_four(base.clone(), false, ["", "", "", ""]);
            let snap = snapshot(inactive_src.clone());
            let info = snap.inspect_curves().unwrap();
            assert_eq!(info.state, CurveState::InactiveStraight);
            assert_eq!(info.app_version, expected_ver);
            assert!(!info.writable());
            assert!(info.curves.is_straight());
            // Writing straight to an inactive straight curve is an exact no-op (keeps active=false).
            assert_eq!(snap.with_curves(CurveSet::default()).unwrap(), inactive_src);
            // First-time activation must be refused explicitly without flipping active=false -> true.
            let err = snap.with_curves(non_straight).unwrap_err().to_string();
            assert!(err.contains("active=false"), "unexpected error: {err}");
            assert!(
                snap.curves()
                    .unwrap_err()
                    .to_string()
                    .contains("active=false")
            );
            // Exposure remains unaffected.
            assert_eq!(snap.fields().exposure_ev, Some(1.));

            // Inactive filter that still holds stored nodes is classified separately and refused even for straight.
            let hidden_nodes = snapshot(example_four(base, false, [MASTER, "", "", ""]));
            let hidden_info = hidden_nodes.inspect_curves().unwrap();
            assert_eq!(hidden_info.state, CurveState::InactiveWithNodes);
            assert!(!hidden_info.writable());
            assert!(hidden_nodes.with_curves(CurveSet::default()).is_err());
            assert!(hidden_nodes.with_curves(non_straight).is_err());
        }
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
            valid.replace("1.11 W", "1.11 M"),
            valid.replace("1.11 W", "1.10 M"), // CRLF with 1.10 M must be rejected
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
