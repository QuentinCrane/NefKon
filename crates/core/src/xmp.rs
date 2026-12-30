//! Independent XMP/IPTC packet editor. Uses byte-range edits; never mutates source paths.
pub mod delivery;
pub mod preset;
use crate::Result;
use roxmltree::{Document, Node};
use std::{
    io::{Read, Write},
    ops::Range,
    path::Path,
};
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const PS: &str = "http://ns.adobe.com/photoshop/1.0/";
const IPTC: &str = "http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/";
const XML: &str = "http://www.w3.org/XML/1998/namespace";
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Scalar,
    Alt,
    Bag,
    Seq,
}
#[derive(Clone, Copy)]
pub struct Field {
    pub label: &'static str,
    prefix: &'static str,
    uri: &'static str,
    key: &'static str,
    kind: Kind,
}
macro_rules! f {
    ($label:literal,$prefix:literal,$uri:expr,$key:literal,$kind:ident) => {
        Field {
            label: $label,
            prefix: $prefix,
            uri: $uri,
            key: $key,
            kind: Kind::$kind,
        }
    };
}
pub const FIELDS: &[Field] = &[
    f!("标题", "dc", DC, "title", Alt),
    f!("说明", "dc", DC, "description", Alt),
    f!("作者（每行一个）", "dc", DC, "creator", Seq),
    f!("关键词（每行一个）", "dc", DC, "subject", Bag),
    f!("版权", "dc", DC, "rights", Alt),
    f!("新闻标题", "photoshop", PS, "Headline", Scalar),
    f!("提供者", "photoshop", PS, "Credit", Scalar),
    f!("来源", "photoshop", PS, "Source", Scalar),
    f!("城市", "photoshop", PS, "City", Scalar),
    f!("省/州", "photoshop", PS, "State", Scalar),
    f!("国家", "photoshop", PS, "Country", Scalar),
    f!("具体地点", "Iptc4xmpCore", IPTC, "Location", Scalar),
    f!("国家代码", "Iptc4xmpCore", IPTC, "CountryCode", Scalar),
    f!("工作编号", "photoshop", PS, "TransmissionReference", Scalar),
    f!("指示", "photoshop", PS, "Instructions", Scalar),
    f!("创建日期", "photoshop", PS, "DateCreated", Scalar),
    f!(
        "知识类别",
        "Iptc4xmpCore",
        IPTC,
        "IntellectualGenre",
        Scalar
    ),
];
const EMPTY: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about=""></rdf:Description></rdf:RDF></x:xmpmeta>"#;
fn is(n: Node, uri: &str, name: &str) -> bool {
    n.is_element() && n.tag_name().namespace() == Some(uri) && n.tag_name().name() == name
}
fn descriptions<'a, 'i>(d: &'a Document<'i>) -> Vec<Node<'a, 'i>> {
    d.descendants()
        .filter(|n| is(*n, RDF, "Description") && n.parent().is_some_and(|p| is(p, RDF, "RDF")))
        .collect()
}
fn plain(n: Node) -> bool {
    n.children().all(|c| c.is_text())
}
fn text_of(n: Node) -> String {
    if plain(n) {
        n.children()
            .filter(|c| c.is_text())
            .map(|c| c.text().unwrap_or(""))
            .collect()
    } else {
        n.text().unwrap_or("").into()
    }
}
fn container(k: Kind) -> &'static str {
    match k {
        Kind::Alt => "Alt",
        Kind::Bag => "Bag",
        Kind::Seq => "Seq",
        Kind::Scalar => "",
    }
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
fn expr(f: Field, v: &str) -> String {
    let q = format!("{}:{}", f.prefix, f.key);
    let value = field_body(f, v);
    format!("<{q} xmlns:{}=\"{}\">{value}</{q}>", f.prefix, f.uri)
}
fn field_body(f: Field, v: &str) -> String {
    match f.kind {
        Kind::Scalar => escape(v),
        Kind::Alt => format!(
            "<rdf:Alt xmlns:rdf=\"{RDF}\"><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt>",
            escape(v)
        ),
        Kind::Bag | Kind::Seq => {
            let c = container(f.kind);
            format!(
                "<rdf:{c} xmlns:rdf=\"{RDF}\">{}</rdf:{c}>",
                v.lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| format!("<rdf:li>{}</rdf:li>", escape(s)))
                    .collect::<String>()
            )
        }
    }
}
fn lookup<'a, 'i>(nodes: &[Node<'a, 'i>], f: Field) -> Result<Option<(Node<'a, 'i>, bool)>> {
    let mut hits = Vec::new();
    for n in nodes {
        if n.attribute_node((f.uri, f.key)).is_some() {
            hits.push((*n, true));
        }
        for c in n.children().filter(|c| is(*c, f.uri, f.key)) {
            hits.push((c, false));
        }
    }
    if hits.len() > 1 {
        return Err(format!("ambiguous XMP field {}", f.label).into());
    }
    Ok(hits.pop())
}
fn read_field(nodes: &[Node], f: Field) -> Result<String> {
    let Some((n, attr)) = lookup(nodes, f)? else {
        return Ok(String::new());
    };
    if attr {
        return Ok(n.attribute((f.uri, f.key)).unwrap_or("").into());
    }
    if f.kind == Kind::Scalar || plain(n) {
        return Ok(text_of(n));
    }
    let c = n
        .children()
        .find(|n| is(*n, RDF, container(f.kind)))
        .ok_or(format!("unsupported {} structure", f.label))?;
    if f.kind == Kind::Alt {
        return Ok(c
            .children()
            .find(|n| is(*n, RDF, "li") && n.attribute((XML, "lang")) == Some("x-default"))
            .map(text_of)
            .unwrap_or_default());
    }
    Ok(c.children()
        .filter(|n| is(*n, RDF, "li"))
        .map(text_of)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n"))
}
fn content_range(raw: &str, n: Node) -> Result<Range<usize>> {
    let r = n.range();
    let s = &raw[r.clone()];
    let end = s
        .rfind("</")
        .ok_or("self-closing or unusual XMP element cannot be in-place edited")?;
    let mut quote = None;
    let mut pos = None;
    for (i, c) in s.char_indices() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
        } else if c == '\'' || c == '"' {
            quote = Some(c)
        } else if c == '>' {
            pos = Some(i + 1);
            break;
        }
    }
    let start = pos.ok_or("invalid element")?;
    if start > end {
        return Err("invalid element contents".into());
    }
    Ok((r.start + start)..(r.start + end))
}
fn append_child(raw: &str, n: Node, xml: &str) -> Result<(Range<usize>, String)> {
    if let Ok(r) = content_range(raw, n) {
        return Ok((r.end..r.end, xml.to_owned()));
    }
    let r = n.range();
    let t = &raw[r.clone()];
    if !t.ends_with("/>") {
        return Err("cannot append child".into());
    }
    let q = t[1..]
        .split(|c: char| c.is_whitespace() || c == '/' || c == '>')
        .next()
        .ok_or("missing QName")?;
    Ok(((r.end - 2)..r.end, format!(">{xml}</{q}>")))
}
fn validate_text(v: &str) -> Result<()> {
    if v.len() > 32768
        || v.chars()
            .any(|c| c.is_control() && !['\n', '\r', '\t'].contains(&c))
    {
        return Err("invalid XMP text".into());
    }
    Ok(())
}
fn replace_content(raw: &str, n: Node, body: String) -> Result<(Range<usize>, String)> {
    if raw[n.range()].ends_with("/>") {
        append_child(raw, n, &body)
    } else {
        Ok((content_range(raw, n)?, body))
    }
}

pub struct Packet {
    raw: String,
    pub values: Vec<String>,
}
impl Packet {
    pub fn empty() -> Self {
        Self {
            raw: EMPTY.into(),
            values: vec![String::new(); FIELDS.len()],
        }
    }
    pub fn parse(raw: String) -> Result<Self> {
        let d = Document::parse(&raw)?;
        let n = descriptions(&d);
        if n.is_empty() {
            return Err("no RDF Description in XMP".into());
        }
        let values = FIELDS
            .iter()
            .map(|f| read_field(&n, *f))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self { raw, values })
    }
    pub fn read(path: &Path) -> Result<Self> {
        let mut raw = String::new();
        std::fs::File::open(path)?
            .take(4 * 1024 * 1024 + 1)
            .read_to_string(&mut raw)?;
        if raw.len() > 4 * 1024 * 1024 {
            return Err("XMP exceeds 4 MiB".into());
        }
        Self::parse(raw)
    }
    fn check_editable(&self, selected: impl Fn(usize, Field) -> bool) -> Result<()> {
        let d = Document::parse(&self.raw)?;
        let nodes = descriptions(&d);
        for f in FIELDS
            .iter()
            .copied()
            .enumerate()
            .filter(|(i, f)| selected(*i, *f))
            .map(|(_, f)| f)
        {
            let Some((n, attr)) = lookup(&nodes, f)? else {
                continue;
            };
            if attr {
                if f.kind != Kind::Scalar {
                    return Err(format!("{} 为非标准属性，未改动", f.label).into());
                }
                continue;
            }
            if n.attributes().any(|a| a.namespace() == Some(RDF)) {
                return Err(format!("{} 含限定属性，未改动", f.label).into());
            }
            if plain(n) {
                continue;
            }
            let mut elements = n.children().filter(|c| c.is_element());
            let Some(group) = elements.next() else {
                return Err(format!("{} 包含不支持的节点", f.label).into());
            };
            if f.kind == Kind::Scalar
                || elements.next().is_some()
                || !is(group, RDF, container(f.kind))
            {
                return Err(format!("{} 含复合内容，未改动", f.label).into());
            }
            if f.kind == Kind::Alt {
                let mut defaults = group.children().filter(|c| {
                    is(*c, RDF, "li") && c.attribute((XML, "lang")) == Some("x-default")
                });
                if defaults
                    .next()
                    .is_some_and(|entry| !plain(entry) || entry.attributes().len() != 1)
                    || defaults.next().is_some()
                {
                    return Err(format!("{} 的默认语言不唯一或含限定内容", f.label).into());
                }
            } else if group.children().any(|n| {
                !(n.is_text() && n.text().unwrap_or("").trim().is_empty())
                    && !(is(n, RDF, "li") && plain(n) && n.attributes().len() == 0)
            }) {
                return Err(format!("{} 列表含附加内容，未改动", f.label).into());
            }
        }
        Ok(())
    }
    pub fn render(&self, values: &[String]) -> Result<String> {
        if values.len() != FIELDS.len() {
            return Err("XMP field count mismatch".into());
        }
        self.check_editable(|i, _| values[i] != self.values[i])?;
        let d = Document::parse(&self.raw)?;
        let nodes = descriptions(&d);
        let mut changes: Vec<(Range<usize>, String)> = Vec::new();
        let mut append = String::new();
        for (i, f) in FIELDS.iter().copied().enumerate() {
            let v = &values[i];
            if v == &self.values[i] {
                continue;
            }
            validate_text(v)?;
            let Some((n, attr)) = lookup(&nodes, f)? else {
                append.push_str(&expr(f, v));
                continue;
            };
            if attr {
                if f.kind != Kind::Scalar {
                    return Err(format!("unsupported attribute form: {}", f.label).into());
                }
                let a = n.attribute_node((f.uri, f.key)).unwrap();
                changes.push((
                    a.range_value(),
                    escape(v)
                        .replace('\n', "&#10;")
                        .replace('\r', "&#13;")
                        .replace('\t', "&#9;"),
                ));
                continue;
            }
            if f.kind == Kind::Scalar || plain(n) {
                if !plain(n) {
                    return Err(format!("complex property {}; preserve original", f.label).into());
                }
                changes.push(replace_content(&self.raw, n, field_body(f, v))?);
                continue;
            }
            let c = n
                .children()
                .find(|n| is(*n, RDF, container(f.kind)))
                .ok_or("unsupported collection")?;
            if f.kind == Kind::Alt {
                if let Some(li) = c
                    .children()
                    .find(|n| is(*n, RDF, "li") && n.attribute((XML, "lang")) == Some("x-default"))
                {
                    if !plain(li) {
                        return Err("qualified multilingual text not editable".into());
                    }
                    changes.push(replace_content(&self.raw, li, escape(v))?);
                } else {
                    changes.push(append_child(
                        &self.raw,
                        c,
                        &format!(
                            "<rdf:li xmlns:rdf=\"{RDF}\" xml:lang=\"x-default\">{}</rdf:li>",
                            escape(v)
                        ),
                    )?);
                }
            } else {
                let body = v
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| format!("<rdf:li xmlns:rdf=\"{RDF}\">{}</rdf:li>", escape(s)))
                    .collect::<String>();
                changes.push(replace_content(&self.raw, c, body)?);
            }
        }
        if !append.is_empty() {
            changes.push(append_child(
                &self.raw,
                *nodes.first().ok_or("missing XMP description")?,
                &append,
            )?);
        }
        changes.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        let mut rendered = self.raw.clone();
        let mut boundary = rendered.len();
        for (r, v) in changes {
            if r.end > boundary {
                return Err("overlapping XML edits".into());
            }
            boundary = r.start;
            rendered.replace_range(r, &v);
        }
        if rendered.len() > 4 * 1024 * 1024 {
            return Err("XMP exceeds 4 MiB".into());
        }
        Document::parse(&rendered)?;
        Ok(rendered)
    }
    pub fn save_copy(&self, values: &[String], destination: &Path) -> Result<()> {
        if !destination
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("xmp"))
        {
            return Err("choose an independent .xmp destination".into());
        }
        if std::fs::symlink_metadata(destination).is_ok() {
            return Err("destination .xmp already exists".into());
        }
        let result = self.render(values)?;
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent)?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        temp.write_all(result.as_bytes())?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(destination).map_err(|e| e.error)?;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packet_copy_preserves_unknown_and_languages() {
        let xml = format!(
            r#"<rdf:RDF xmlns:rdf="{RDF}" xmlns:d="{DC}" xmlns:p="{PS}" xmlns:extra="urn:other"><rdf:Description p:City="Old" extra:a="unchanged"><d:title><rdf:Alt><rdf:li xml:lang="x-default">Before</rdf:li><rdf:li xml:lang="zh">原值</rdf:li></rdf:Alt></d:title><extra:opaque e="42"><extra:data>raw &amp; value</extra:data></extra:opaque></rdf:Description></rdf:RDF>"#
        );
        let p = Packet::parse(xml.clone()).unwrap();
        let mut v = p.values.clone();
        v[0] = "new < title".into();
        v[3] = "one\ntwo".into();
        v[8] = "New & city".into();
        let r = p.render(&v).unwrap();
        assert!(r.contains("extra:a=\"unchanged\""));
        assert!(r.contains(
            "<extra:opaque e=\"42\"><extra:data>raw &amp; value</extra:data></extra:opaque>"
        ));
        assert!(r.contains("xml:lang=\"zh\">原值"));
        assert_eq!(Packet::parse(r).unwrap().values, v);
        let d = tempfile::tempdir().unwrap();
        let original = d.path().join("original.xmp");
        let copy = d.path().join("copy.xmp");
        std::fs::write(&original, &xml).unwrap();
        p.save_copy(&v, &copy).unwrap();
        assert!(p.save_copy(&v, &original).is_err());
        assert_eq!(std::fs::read_to_string(original).unwrap(), xml);
    }
    #[test]
    fn empty_packet_can_write_unicode_and_metadata() {
        let p = Packet::empty();
        let mut v = p.values.clone();
        v[0] = "测试标题".into();
        v[2] = "Alice\nBob".into();
        v[4] = "©2026".into();
        assert_eq!(Packet::parse(p.render(&v).unwrap()).unwrap().values, v);
    }

    #[test]
    fn cdata_and_split_text_nodes_are_read_completely_without_truncation() {
        let xml = format!(
            r#"<rdf:RDF xmlns:rdf="{RDF}" xmlns:dc="{DC}" xmlns:ps="{PS}"><rdf:Description><ps:Headline>Hello <![CDATA[&]]> World</ps:Headline><dc:title><rdf:Alt><rdf:li xml:lang="x-default">A<![CDATA[<]]>B</rdf:li></rdf:Alt></dc:title></rdf:Description></rdf:RDF>"#
        );
        let p = Packet::parse(xml).unwrap();
        assert_eq!(p.values[5], "Hello & World");
        assert_eq!(p.values[0], "A<B");
        let mut next = p.values.clone();
        next[5] = "Updated & Clean".into();
        let rendered = p.render(&next).unwrap();
        let reparsed = Packet::parse(rendered).unwrap();
        assert_eq!(reparsed.values[5], "Updated & Clean");
        assert_eq!(reparsed.values[0], "A<B");
    }
}
