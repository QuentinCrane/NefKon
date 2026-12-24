//! Read-only NX Studio sidecar inspection. Never replace or serialize an XMP packet.
use crate::Result;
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
    /// Observed on the 1.11.0 Z30 copies. Preserve both sets of original values.
    pub fn selection(&self) -> (Option<u8>, bool) {
        let stars = self
            .xmp_rating
            .and_then(|r| u8::try_from(r).ok())
            .filter(|v| *v <= 5);
        let red = self
            .xmp_label
            .as_deref()
            .is_some_and(|s| s == "红色" || s.eq_ignore_ascii_case("red"));
        (stars, red)
    }
}

pub fn read(path: &Path) -> Result<Fields> {
    let mut xml = String::new();
    File::open(path)?.take(LIMIT + 1).read_to_string(&mut xml)?;
    if xml.len() as u64 > LIMIT {
        return Err("oversize sidecar".into());
    }
    parse(&xml)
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
        assert_eq!(info.selection(), (Some(3), true));
        assert_eq!((info.rating, info.label), (Some(0), Some(0)));
        assert!(parse(&text.replace(&payload, "!")).is_err());
    }
}
