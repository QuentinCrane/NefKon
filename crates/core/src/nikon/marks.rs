//! Selection exchange for NX Studio 1.11.0 on Windows and 1.10.1 on macOS.
//! Initial camera packets require the original NEF. Arbitrary mixed XMP stays read-only.
mod initial;
use super::*;
pub(super) use initial::CameraSelection;
use serde::{Deserialize, Serialize};
use std::ops::Range;

const PHOTOSHOP: &str = "http://ns.adobe.com/photoshop/1.0/";
const MS: &str = "http://ns.microsoft.com/photo/1.0/";
const PERCENT: [u8; 6] = [0, 1, 25, 50, 75, 99];
const LABELS: [&str; 10] = [
    "", "红色", "橙色", "黄色", "绿色", "青色", "蓝色", "紫色", "洋红", "粉红",
];

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marks {
    pub rating: i8,
    pub label: u8,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum SelectionSource {
    Studio,
    Initial,
    WithCameraDefaults,
}

impl Marks {
    pub fn from_edits(edits: &Edits) -> Self {
        Self {
            rating: edits.rating,
            label: edits.label,
        }
    }
    pub(super) fn validate(self) -> Result<()> {
        if !(0..=5).contains(&self.rating) || self.label > 9 {
            return Err("仅支持 0 至 5 星及 0 至 9 号标签，待删除标记仅保留在本地".into());
        }
        Ok(())
    }

    fn description(self) -> Result<String> {
        self.validate()?;
        let mut attributes = String::new();
        let mut fields = String::new();
        let mut namespace = |name: &str, url: &str| {
            attributes.push_str(&format!("\n            xmlns:{name}=\"{url}\""))
        };
        let mut field = |name: &str, value: &str| {
            fields.push_str(&format!("\n         <{name}>{value}</{name}>"))
        };
        if self.label != 0 {
            namespace("photoshop", PHOTOSHOP);
            namespace("xmp", XMP);
            field("photoshop:Urgency", &self.label.to_string());
            field("xmp:Label", LABELS[usize::from(self.label)]);
            if self.rating != 0 {
                field("xmp:Rating", &self.rating.to_string());
            }
        }
        namespace("MicrosoftPhoto", MS);
        field(
            "MicrosoftPhoto:Rating",
            &PERCENT[self.rating as usize].to_string(),
        );
        if self.label == 0 && self.rating != 0 {
            namespace("xmp", XMP);
            field("xmp:Rating", &self.rating.to_string());
        }
        Ok(format!(
            "<rdf:Description rdf:about=\"\"{attributes}>{fields}\n      </rdf:Description>"
        ))
    }
}

fn encoded_value(bytes: &[u8]) -> String {
    let encoded = STANDARD.encode(bytes);
    encoded
        .as_bytes()
        .chunks(76)
        .map(|line| std::str::from_utf8(line).expect("ASCII base64"))
        .collect::<Vec<_>>()
        .join("&#xA;")
}

struct Payload {
    outer: Range<usize>,
    inner: String,
    description: Range<usize>,
    current: Marks,
}

impl Payload {
    fn parse(xml: &str) -> Result<Self> {
        let doc = Document::parse(xml)?;
        let (container, _) = super::exchange::verified_container(&doc, xml)?;
        let packet = unique(
            doc.descendants()
                .filter(|n| n.has_tag_name((AST, "XMLPackets"))),
        )?
        .ok_or("没有可核对的 XMP")?;
        if packet.parent_element() != Some(container)
            || packet.attribute((RDF, "parseType")) != Some("Resource")
        {
            return Err("不支持的 XMP 位置".into());
        }
        let node = unique(packet.children().filter(|n| n.has_tag_name((RDF, "value"))))?
            .ok_or("缺少 XMP 数据")?;
        if node.children().count() != 1 || !node.first_child().is_some_and(|v| v.is_text()) {
            return Err("未知 XMP 数据结构".into());
        }
        let outer = node.first_child().ok_or("XMP 数据为空")?.range();
        let bytes = STANDARD.decode(
            node.text()
                .ok_or("缺少 XMP 数据")?
                .split_ascii_whitespace()
                .collect::<String>(),
        )?;
        if encoded_value(&bytes) != xml[outer.clone()] {
            return Err("未知 XMP 编码方式".into());
        }
        let inner = String::from_utf8(bytes)?;
        let (description, current) = {
            let nested = Document::parse(&inner)?;
            let mixed = "含其他或自定义 XMP，只允许读取选片信息";
            let rdf = unique(
                nested
                    .descendants()
                    .filter(|n| n.has_tag_name((RDF, "RDF"))),
            )?
            .ok_or(mixed)?;
            let desc = unique(rdf.children().filter(|n| n.is_element()))
                .map_err(|_| mixed)?
                .ok_or(mixed)?;
            if !inner.trim_end().ends_with("<?xpacket end=\"w\"?>")
                || !desc.has_tag_name((RDF, "Description"))
                || rdf.parent_element() != Some(nested.root_element())
                || nested
                    .root_element()
                    .children()
                    .filter(|n| n.is_element())
                    .count()
                    != 1
            {
                return Err(mixed.into());
            }
            let number = |ns: &str, key: &str| -> Result<i8> {
                Ok(
                    unique(desc.children().filter(|n| n.has_tag_name((ns, key))))?
                        .map(|n| n.text().unwrap_or("").parse::<i8>())
                        .transpose()?
                        .unwrap_or_default(),
                )
            };
            let current = Marks {
                rating: number(XMP, "Rating")?,
                label: u8::try_from(number(PHOTOSHOP, "Urgency")?)?,
            };
            // Exact reconstruction verifies all four aliases, prefixes,
            // namespaces, omitted zero values, and absence of unknown data.
            if inner[desc.range()] != current.description()? {
                return Err(mixed.into());
            }
            (desc.range(), current)
        };
        Ok(Self {
            outer,
            inner,
            description,
            current,
        })
    }
}

impl Snapshot {
    pub fn marks(&self) -> Result<Marks> {
        Ok(Payload::parse(&self.xml)?.current)
    }
    pub(super) fn selection_packet(
        &self,
        photo: &Path,
    ) -> Result<(Marks, Option<CameraSelection>)> {
        if let Ok(m) = self.marks() {
            return Ok((m, None));
        }
        CameraSelection::inspect(self, photo).map(|(m, c)| (m, Some(c)))
    }
    pub fn selection_source(&self, photo: &Path) -> Result<SelectionSource> {
        Ok(match self.selection_packet(photo)?.1 {
            Some(c) if c.initial => SelectionSource::Initial,
            Some(_) => SelectionSource::WithCameraDefaults,
            None => SelectionSource::Studio,
        })
    }
    pub(super) fn with_marks(&self, value: Marks) -> Result<String> {
        let mut data = Payload::parse(&self.xml)?;
        data.inner
            .replace_range(data.description, &value.description()?);
        let mut result = self.xml.clone();
        result.replace_range(data.outer, &encoded_value(data.inner.as_bytes()));
        if result.len() as u64 > LIMIT
            || Payload::parse(&result)?.current != value
            || parse(&result)?.exposure_ev != self.fields.exposure_ev
        {
            return Err("评级标签校验失败".into());
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn raw_from(base: String, inner: &str) -> String {
        let payload = encoded_value(inner.as_bytes());
        base.replace("<e:NineEdits>",&format!(r#"<a:XMLPackets xmlns:a="{AST}" rdf:parseType="Resource"><rdf:value>{payload}</rdf:value></a:XMLPackets><e:NineEdits>"#))
    }
    fn raw(inner: &str) -> String {
        raw_from(super::super::exchange::tests::sample(), inner)
    }
    fn inner(m: Marks) -> String {
        format!(
            "<root><rdf:RDF xmlns:rdf=\"{RDF}\">{}</rdf:RDF></root>\n<?xpacket end=\"w\"?>",
            m.description().unwrap()
        )
    }
    #[test]
    fn all_sixty_selection_pairs_round_trip_and_leave_other_bytes_exact() {
        let first = Marks {
            rating: 3,
            label: 1,
        };
        for base in [
            super::super::exchange::tests::sample(),
            super::super::exchange::tests::sample_mac(),
        ] {
            let s = super::super::exchange::tests::snapshot(raw_from(base.clone(), &inner(first)));
            for rating in 0..=5 {
                for label in 0..=9 {
                    let value = Marks { rating, label };
                    let changed = s.with_marks(value).unwrap();
                    assert_eq!(changed, raw_from(base.clone(), &inner(value)));
                    let restored = super::super::exchange::tests::snapshot(changed);
                    assert_eq!(
                        restored.fields.selection(),
                        ((rating != 0).then_some(rating), label)
                    );
                    assert_eq!(restored.with_marks(first).unwrap(), s.xml);
                }
            }
        }
    }
    #[test]
    fn combined_writes_preserve_unchanged_gain_spelling() {
        use super::super::{
            exchange::tests::snapshot,
            sync::{Scope, Values, replacement},
        };
        let old = Marks {
            rating: 3,
            label: 1,
        };
        let new = Marks {
            rating: 5,
            label: 9,
        };
        for (raw_gain, units) in [("1", 100), ("0.75000059604644775", 75)] {
            let xml = |m, gain: &str| {
                raw(&inner(m)).replace("Gain&gt;1&lt;", &format!("Gain&gt;{gain}&lt;"))
            };
            let original = snapshot(xml(old, raw_gain));
            let prior = Values {
                hundredths: units,
                marks: Some(old),
                curves: None,
            };
            for (hundredths, expected) in [(units, raw_gain), (-25, "-0.25")] {
                let desired = Values {
                    hundredths,
                    marks: Some(new),
                    curves: None,
                };
                assert_eq!(
                    replacement(&original, Scope::Both, prior, desired, None).unwrap(),
                    xml(new, expected)
                );
            }
        }
    }
    #[test]
    fn refuses_noncanonical_xmp_and_unvalidated_marks() {
        let known = inner(Marks {
            rating: 3,
            label: 1,
        });
        for (a, b) in [
            ("红色", "自定义"),
            (">50<", ">99<"),
            ("end=\"w\"", "end=\"r\""),
            ("</rdf:Description>", "<extra>42</extra></rdf:Description>"),
            ("</rdf:RDF>", "<rdf:Description/></rdf:RDF>"),
        ] {
            assert!(Payload::parse(&raw(&known.replace(a, b))).is_err());
        }
        assert!(
            Marks {
                rating: -1,
                label: 2
            }
            .description()
            .is_err()
        );
        assert!(
            Marks {
                rating: 5,
                label: 10
            }
            .description()
            .is_err()
        );
    }
}
