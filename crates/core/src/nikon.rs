//! Inspect NX Studio sidecars. Exchange copies leave source records untouched.
mod curves;
pub use curves::{CurveInspection, CurveSet, CurveState};
mod exchange;
mod marks;
pub use marks::{Marks, SelectionSource};
pub mod sync;
use crate::{Result, catalog::Edits};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use roxmltree::{Document, Node};
use std::{fs::File, io::Read, path::Path};

const NINE: &str = "http://ns.nikon.com/nine/1.0/";
const AST: &str = "http://ns.nikon.com/asteroid/1.0/";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const XMP: &str = "http://ns.adobe.com/xap/1.0/";
const LIMIT: u64 = 16 * 1024 * 1024;

#[derive(Debug, Default, PartialEq)]
pub struct Fields {
    pub exposure_ev: Option<f32>,
    pub rating: Option<i8>,
    pub label: Option<u8>,
    pub filters: usize,
    pub xmp_rating: Option<i8>,
    pub xmp_label: Option<String>,
}

pub fn sidecar_for(photo: &Path) -> Option<std::path::PathBuf> {
    let mut name = photo.file_name()?.to_owned();
    name.push(".nksc");
    Some(photo.parent()?.join("NKSC_PARAM").join(name))
}

impl Fields {
    pub fn apply_selected(&self, mut local: Edits, selected: [bool; 3]) -> Result<Edits> {
        let (rating, label) = self.selection();
        if selected[0] {
            local.ev = self
                .exposure_ev
                .filter(|v| (-5.0..=5.0).contains(v))
                .ok_or("missing or invalid exposure")?;
        }
        if selected[1] {
            let value = rating.ok_or("missing or invalid rating")?;
            if local.protected && value < 0 {
                return Err("protected photo".into());
            }
            local.rating = value;
        }
        if selected[2] {
            if label == 0 {
                return Err("missing or unknown label".into());
            }
            local.label = label;
        }
        local.validate()?;
        Ok(local)
    }

    /// Observed on the 1.11.0 Z30 copies. Preserve both sets of original values.
    pub fn selection(&self) -> (Option<i8>, u8) {
        let rating = self.xmp_rating.filter(|v| (-1..=5).contains(v));
        let value = self.xmp_label.as_deref().unwrap_or_default().trim();
        let label = match value.to_ascii_lowercase().as_str() {
            "red" | "红色" => 1,
            "orange" | "橙色" => 2,
            "yellow" | "黄色" => 3,
            "green" | "绿色" => 4,
            "cyan" | "青色" => 5,
            "blue" | "蓝色" => 6,
            "purple" | "紫色" => 7,
            "magenta" | "品红色" | "洋红色" | "洋红" => 8,
            "pink" | "粉红色" | "粉色" | "粉红" => 9,
            _ => 0,
        };
        (rating, label)
    }
}

pub struct Snapshot {
    path: std::path::PathBuf,
    xml: String,
    fields: Fields,
}
impl Snapshot {
    pub fn open(path: &Path) -> Result<Self> {
        let xml = packet(path)?;
        let fields = parse(&xml)?;
        Ok(Self {
            path: path.to_path_buf(),
            xml,
            fields,
        })
    }
    pub fn fields(&self) -> &Fields {
        &self.fields
    }
    pub fn check_current(&self) -> Result<()> {
        if packet(&self.path)? != self.xml {
            return Err("sidecar changed".into());
        }
        Ok(())
    }
}
pub fn read(path: &Path) -> Result<Fields> {
    parse(&packet(path)?)
}

/// Structurally compare two `.nksc` sidecars across outer metadata, line endings,
/// embedded XMP, and every `<filter>` inside `NineEdits`. Used to inspect real
/// NX Studio before/after transitions (e.g. enabling or resetting LevelsCurves).
pub fn diff_sidecars(before_path: &Path, after_path: &Path) -> Result<Vec<String>> {
    let before = packet(before_path)?;
    let after = packet(after_path)?;
    let mut notes = Vec::new();
    if before == after {
        notes.push("identical: 0 bytes differ".to_owned());
        return Ok(notes);
    }
    notes.push(format!(
        "bytes: {} -> {} (before_crlf={}, after_crlf={})",
        before.len(),
        after.len(),
        before.contains('\r'),
        after.contains('\r')
    ));
    type SidecarFields = (String, Option<String>, Option<String>, Option<String>);
    let extract = |xml: &str| -> Result<SidecarFields> {
        let doc = Document::parse(xml)?;
        let desc = unique(
            doc.descendants()
                .filter(|n| n.has_tag_name((RDF, "Description"))),
        )?
        .ok_or("missing rdf:Description")?;
        let about = desc.attribute((RDF, "about")).unwrap_or("").to_owned();
        let appver = unique(
            doc.descendants()
                .filter(|n| n.has_tag_name(("http://ns.nikon.com/sdc/1.0/", "appversion"))),
        )?
        .and_then(|n| n.text())
        .map(str::to_owned);
        let xmp = unique(
            doc.descendants()
                .filter(|n| n.has_tag_name((AST, "XMLPackets"))),
        )?
        .and_then(|p| p.children().find(|n| n.has_tag_name((RDF, "value"))))
        .and_then(|n| n.text())
        .map(str::to_owned);
        let edits = unique(
            doc.descendants()
                .filter(|n| n.has_tag_name((NINE, "NineEdits"))),
        )?
        .and_then(|n| n.text())
        .map(str::to_owned);
        Ok((about, appver, xmp, edits))
    };
    let (a_about, a_ver, a_xmp, a_edits) = extract(&before)?;
    let (b_about, b_ver, b_xmp, b_edits) = extract(&after)?;
    if a_about != b_about {
        notes.push(format!("rdf:about: {a_about:?} -> {b_about:?}"));
    }
    if a_ver != b_ver {
        notes.push(format!("sdc:appversion: {a_ver:?} -> {b_ver:?}"));
    }
    if a_xmp != b_xmp {
        notes.push(format!(
            "ast:XMLPackets: changed (len {} -> {})",
            a_xmp.as_ref().map_or(0, String::len),
            b_xmp.as_ref().map_or(0, String::len)
        ));
    }
    if a_edits != b_edits {
        let parse_filters = |raw: Option<&str>| -> Result<Vec<(String, String)>> {
            let Some(text) = raw else {
                return Ok(Vec::new());
            };
            let doc = Document::parse(text)?;
            Ok(doc
                .root_element()
                .children()
                .filter(|n| n.has_tag_name("filter"))
                .map(|n| {
                    let id = n.attribute("id").unwrap_or("?").to_owned();
                    (id, text[n.range()].to_owned())
                })
                .collect())
        };
        let fa = parse_filters(a_edits.as_deref())?;
        let fb = parse_filters(b_edits.as_deref())?;
        if fa.len() != fb.len() {
            notes.push(format!(
                "NineEdits filters count: {} -> {}",
                fa.len(),
                fb.len()
            ));
        }
        let max_len = fa.len().max(fb.len());
        for i in 0..max_len {
            match (fa.get(i), fb.get(i)) {
                (Some((id_a, body_a)), Some((id_b, body_b))) if id_a == id_b => {
                    if body_a != body_b {
                        fn active_of(s: &str) -> &str {
                            s.split_once("<active>")
                                .and_then(|(_, t)| t.split_once("</active>"))
                                .map_or("?", |(v, _)| v)
                        }
                        notes.push(format!(
                            "filter {id_a}: active {} -> {} (len {} -> {})",
                            active_of(body_a),
                            active_of(body_b),
                            body_a.len(),
                            body_b.len()
                        ));
                    }
                }
                (a, b) => {
                    notes.push(format!(
                        "filter[{i}]: {:?} -> {:?}",
                        a.map(|x| &x.0),
                        b.map(|x| &x.0)
                    ));
                }
            }
        }
    }
    Ok(notes)
}
fn packet(path: &Path) -> Result<String> {
    let mut xml = String::new();
    File::open(path)?.take(LIMIT + 1).read_to_string(&mut xml)?;
    if xml.len() as u64 > LIMIT {
        return Err("oversize sidecar".into());
    }
    Ok(xml)
}

fn unique<'a, 'input>(
    mut nodes: impl Iterator<Item = Node<'a, 'input>>,
) -> Result<Option<Node<'a, 'input>>>
where
    'input: 'a,
{
    let first = nodes.next();
    if nodes.next().is_some() {
        return Err("ambiguous edit field".into());
    }
    Ok(first)
}

fn parse(xml: &str) -> Result<Fields> {
    let doc = Document::parse(xml)?;
    let field = |name: &str| -> Result<Option<&str>> {
        Ok(
            unique(doc.descendants().filter(|n| n.has_tag_name((NINE, name))))?
                .and_then(|n| n.text())
                .map(str::trim),
        )
    };
    let mut fields = Fields {
        rating: field("Rating")?.map(str::parse).transpose()?,
        label: field("Label")?.map(str::parse).transpose()?,
        ..Default::default()
    };
    if let Some(packet) = unique(
        doc.descendants()
            .filter(|n| n.has_tag_name((AST, "XMLPackets"))),
    )? && let Some(value) =
        unique(packet.children().filter(|n| n.has_tag_name((RDF, "value"))))?.and_then(|n| n.text())
    {
        let bytes = STANDARD.decode(value.split_ascii_whitespace().collect::<String>())?;
        let nested = Document::parse(std::str::from_utf8(&bytes)?)?;
        let xmp = |key: &str| -> Result<Option<String>> {
            let item = unique(nested.descendants().filter(|n| n.has_tag_name((XMP, key))))?;
            let attr = unique(
                nested
                    .descendants()
                    .filter(|n| n.attribute((XMP, key)).is_some()),
            )?;
            if item.is_some() && attr.is_some() {
                return Err("ambiguous XMP value".into());
            }
            Ok(item
                .and_then(|n| n.text())
                .or_else(|| attr.and_then(|n| n.attribute((XMP, key))))
                .map(|s| s.trim().to_owned()))
        };
        fields.xmp_rating = xmp("Rating")?.map(|s| s.parse()).transpose()?;
        fields.xmp_label = xmp("Label")?;
    }
    let Some(inner) = field("NineEdits")? else {
        if fields == Fields::default() {
            return Err("no Nikon fields".into());
        }
        return Ok(fields);
    };
    let edits = Document::parse(inner)?;
    let root = edits.root_element();
    if !root.has_tag_name("userData") {
        return Err("unknown edit document".into());
    }
    let filters = root.children().filter(|n| n.has_tag_name("filter"));
    fields.filters = filters.clone().count();
    if let Some(f) =
        unique(filters.filter(|n| n.attribute("id") == Some("nikon::ExposureSettings")))?
    {
        let child = |node: Node<'_, '_>, tag: &str| -> Result<Option<String>> {
            Ok(unique(node.children().filter(|n| n.has_tag_name(tag)))?
                .and_then(|n| n.text())
                .map(|t| t.trim().to_owned()))
        };
        if child(f, "active")?.as_deref() == Some("true")
            && let Some(p) = unique(f.children().filter(|n| n.has_tag_name("parameters")))?
            && child(p, "ApplyGain")?.as_deref() == Some("true")
        {
            let ev: f32 = child(p, "Gain")?.ok_or("missing gain")?.parse()?;
            if !ev.is_finite() {
                return Err("non-finite gain".into());
            }
            fields.exposure_ev = Some(ev);
        }
    }
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recognized_labels_and_rejection_are_separate_from_raw_fields() {
        for (name, id) in [
            ("Red", 1),
            ("橙色", 2),
            ("Yellow", 3),
            ("Green", 4),
            ("CYAN", 5),
            ("蓝色", 6),
            ("purple", 7),
            ("Magenta", 8),
            ("pink", 9),
            ("Custom", 0),
        ] {
            let f = Fields {
                xmp_rating: Some(-1),
                xmp_label: Some(name.into()),
                label: Some(1),
                ..Default::default()
            };
            assert_eq!(f.selection(), (Some(-1), id));
            assert_eq!(f.xmp_label.as_deref(), Some(name));
        }
    }
    #[test]
    fn explicit_fields_preserve_unknown_labels_and_protection() {
        let local = Edits {
            rating: 5,
            protected: true,
            label: 9,
            ev: 0.25,
            saturation: 0.5,
            ..Default::default()
        };
        let f = Fields {
            exposure_ev: Some(1.),
            xmp_rating: Some(-1),
            xmp_label: Some("Custom".into()),
            ..Default::default()
        };
        assert_eq!(
            f.apply_selected(local, [true, false, false]).unwrap(),
            Edits { ev: 1., ..local }
        );
        assert!(f.apply_selected(local, [false, true, false]).is_err());
        assert!(f.apply_selected(local, [false, false, true]).is_err());
        assert!(
            Fields::default()
                .apply_selected(local, [true, false, false])
                .is_err()
        );
    }
    #[test]
    fn review_detects_unrelated_change_or_missing_packet() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("review.nksc");
        let xml = format!(r#"<x xmlns:n="{NINE}"><n:Rating>0</n:Rating></x>"#);
        std::fs::write(&p, &xml).unwrap();
        let snapshot = Snapshot::open(&p).unwrap();
        assert!(snapshot.check_current().is_ok());
        std::fs::write(&p, format!("{xml}<!-- unrelated -->")).unwrap();
        assert!(snapshot.check_current().is_err());
        std::fs::remove_file(p).unwrap();
        assert!(snapshot.check_current().is_err());
    }
    #[test]
    fn nested_edits_and_namespace() {
        let s = format!(
            r#"<x xmlns:t="{NINE}"><t:Rating>3</t:Rating><t:Label>1</t:Label>
<t:NineEdits>&lt;userData&gt;&lt;filter id="nikon::ExposureSettings"&gt;&lt;active&gt;true&lt;/active&gt;&lt;parameters&gt;&lt;ApplyGain&gt;true&lt;/ApplyGain&gt;&lt;Gain&gt;0.5&lt;/Gain&gt;&lt;/parameters&gt;&lt;/filter&gt;&lt;/userData&gt;</t:NineEdits></x>"#
        );
        assert_eq!(
            parse(&s).unwrap(),
            Fields {
                exposure_ev: Some(0.5),
                rating: Some(3),
                label: Some(1),
                filters: 1,
                ..Default::default()
            }
        );
        assert_eq!(
            parse(&s.replace("true", "false")).unwrap().exposure_ev,
            None
        );
        assert!(parse(&s.replace("0.5", "NaN")).is_err());
        assert!(parse(&s.replace(NINE, "unknown")).is_err());
        assert!(parse(&s.replace("</x>", "<t:Rating>1</t:Rating></x>")).is_err());
    }

    #[test]
    fn reads_selection_without_discarding_nine_fields() {
        let payload = STANDARD.encode(format!(
            r#"<x xmlns:p="{XMP}" p:Rating="3"><p:Label>红色</p:Label></x>"#
        ));
        let text = format!(
            r#"<x xmlns:n="{NINE}" xmlns:a="{AST}" xmlns:r="{RDF}"><n:Rating>0</n:Rating><n:Label>0</n:Label><a:XMLPackets><r:value>
            {payload}
        </r:value></a:XMLPackets></x>"#
        );
        let info = parse(&text).unwrap();
        assert_eq!(info.selection(), (Some(3), 1));
        assert_eq!((info.rating, info.label), (Some(0), Some(0)));
        assert!(parse(&text.replace(&payload, "!")).is_err());
    }
}
