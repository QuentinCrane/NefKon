//! Read-only NX Studio sidecar inspection. Never replace or serialize an XMP packet.
use crate::Result;
use roxmltree::{Document, Node};
use std::{fs::File, io::Read, path::Path};

const NINE: &str = "http://ns.nikon.com/nine/1.0/";
const LIMIT: u64 = 16 * 1024 * 1024;

#[derive(Debug, Default, PartialEq)]
pub struct Fields {
    pub exposure_ev: Option<f32>,
    pub rating: Option<i8>,
    pub label: Option<u8>,
    pub filters: usize,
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
                filters: 1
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
}
