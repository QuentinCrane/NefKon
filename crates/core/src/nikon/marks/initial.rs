//! The first rating on an untouched Nikon file. An unrecognized packet
//! never becomes eligible just because it happens to contain a zero rating.
use super::*;

const REJECT: &str = "无法核对原片与选片 XMP，保留原记录";
const START: &str = "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>";
const CRD: &str = "http://ns.adobe.com/camera-raw-defaults/1.0/";
const RATING: &str = "<xmp:Rating>0</xmp:Rating>";

// The camera's defaults and capture information are copied verbatim.
// NX writes just the standard selection packet when it edits the marks.
fn camera_fields(model: &str, raw: Option<&str>) -> Result<String> {
    let len = match model {
        "NIKON D90" | "NIKON D700" if raw.is_none() => return Ok(String::new()),
        "NIKON 1 J1" => 2048,
        "NIKON Z 6" | "NIKON Z 50" => 12288,
        "NIKON Z 5" | "NIKON Z 30" | "NIKON Z 8" => 32768,
        "NIKON Z50_2" => 34816,
        _ => return Err(REJECT.into()),
    };
    let raw = raw.filter(|s| s.len() == len).ok_or(REJECT)?;
    let prefix =
        format!("{START}<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"{RDF}\">");
    let (desc, rest) = raw
        .strip_prefix(&prefix)
        .and_then(|s| s.split_once("</rdf:RDF></x:xmpmeta>"))
        .ok_or(REJECT)?;
    let end = if len == 2048 {
        "<?xpacket end='w'?>"
    } else {
        "<?xpacket end=\"w\"?>"
    };
    if !rest
        .strip_suffix(end)
        .is_some_and(|pad| pad.bytes().all(|b| b == b' '))
    {
        return Err(REJECT.into());
    }
    if len == 2048 {
        if desc
            != format!(
                "<rdf:Description rdf:about=\"\" xmlns:xap=\"{XMP}\"><xap:Rating>0</xap:Rating> </rdf:Description>"
            )
        {
            return Err(REJECT.into());
        }
        return Ok(String::new());
    }

    let doc = Document::parse(raw)?;
    let rdf = doc.root_element().first_element_child().ok_or(REJECT)?;
    let mut children = rdf.children();
    let info = children.next().ok_or(REJECT)?;
    let defaults = children.next().ok_or(REJECT)?;
    if children.next().is_some()
        || !info.has_tag_name((RDF, "Description"))
        || !defaults.has_tag_name((RDF, "Description"))
    {
        return Err(REJECT.into());
    }
    let required = |tag: &str| -> Result<&str> {
        unique(info.children().filter(|v| v.has_tag_name((XMP, tag))))?
            .and_then(|v| v.text())
            .ok_or_else(|| REJECT.into())
    };
    let creator = required("CreatorTool")?;
    let date = required("CreateDate")?;
    if !creator.starts_with(&format!("{model} Ver."))
        || !desc.starts_with(&format!("<rdf:Description rdf:about=\"\" xmlns:xmp=\"{XMP}\"><xmp:CreatorTool>{creator}</xmp:CreatorTool><xmp:CreateDate>{date}</xmp:CreateDate>{RATING} </rdf:Description><rdf:Description rdf:about=\"\" xmlns:crd=\"{CRD}\">"))
        || desc.matches(RATING).count() != 1
    {
        return Err(REJECT.into());
    }
    // Only accept the observed ordered camera-raw defaults. Never copy
    // arbitrary vendor fields into the packet managed by the studio.
    let mut names = vec![
        "Exposure2012",
        "Highlights2012",
        "Shadows2012",
        "LuminanceSmoothing",
        "LuminanceNoiseReductionDetail",
        "LuminanceNoiseReductionContrast",
        "ColorNoiseReduction",
        "ColorNoiseReductionDetail",
        "ColorNoiseReductionSmoothness",
        "Sharpness",
        "SharpenRadius",
        "SharpenDetail",
        "SharpenEdgeMasking",
        "Contrast2012",
        "Saturation",
    ];
    if matches!(model, "NIKON Z 8" | "NIKON Z50_2") {
        names.extend(["Clarity2012", "Texture"]);
    }
    names.push("CameraProfile");
    if matches!(model, "NIKON Z 30" | "NIKON Z 8" | "NIKON Z50_2") {
        names.extend([
            "HueAdjustmentRed",
            "HueAdjustmentOrange",
            "HueAdjustmentYellow",
            "SaturationAdjustmentRed",
            "SaturationAdjustmentOrange",
            "SaturationAdjustmentYellow",
            "LuminanceAdjustmentRed",
            "LuminanceAdjustmentOrange",
            "LuminanceAdjustmentYellow",
        ]);
    }
    let mut fields = defaults.children();
    for name in names {
        let node = fields.next().ok_or(REJECT)?;
        let text = node.text().ok_or(REJECT)?;
        if !node.has_tag_name((CRD, name))
            || raw[node.range()] != format!("<crd:{name}>{text}</crd:{name}>")
        {
            return Err(REJECT.into());
        }
    }
    if fields.next().is_some() || !desc.ends_with("</rdf:Description>") {
        return Err(REJECT.into());
    }
    Ok(desc.replacen(RATING, "", 1))
}

fn block(inner: &str, newline: &str) -> String {
    format!(
        "<ast:XMLPackets rdf:parseType=\"Resource\">{newline}            <rdf:value>{}</rdf:value>{newline}            <astype:Type>Binary</astype:Type>{newline}         </ast:XMLPackets>",
        encoded_value(inner.as_bytes())
    )
}

fn selection_block(marks: Marks, extra: &str, newline: &str) -> Result<String> {
    let mut data = format!(
        "{START}\n<x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"XMP Core 5.5.0\">\n   <rdf:RDF xmlns:rdf=\"{RDF}\">\n      {}",
        marks.description()?
    );
    if !extra.is_empty() {
        data.push_str("\n      ");
        data.push_str(extra);
    }
    data.push_str("\n   </rdf:RDF>\n</x:xmpmeta>\n");
    data.push_str(&(" ".repeat(100) + "\n").repeat(20));
    data.push_str("                           \n<?xpacket end=\"w\"?>");
    Ok(block(&data, newline))
}

fn location(xml: &str) -> Result<(Range<usize>, super::super::exchange::SidecarVariant)> {
    let doc = Document::parse(xml)?;
    let (container, variant) = super::super::exchange::verified_container(&doc, xml)?;
    // These records carry XMP only as opaque bytes in ast:XMLPackets.
    // An outer property or attribute could be a second source of truth.
    if doc.descendants().filter(Node::is_element).any(|node| {
        matches!(node.tag_name().namespace(), Some(XMP | MS | PHOTOSHOP))
            || node.attributes().any(|a| {
                a.name() == "XMLPackets" || matches!(a.namespace(), Some(XMP | MS | PHOTOSHOP))
            })
    }) {
        return Err(REJECT.into());
    }
    for (prefix, uri) in [
        ("ast", AST),
        ("astype", "http://ns.nikon.com/asteroid/Types/1.0/"),
        ("rdf", RDF),
    ] {
        if container.lookup_namespace_uri(Some(prefix)) != Some(uri) {
            return Err(REJECT.into());
        }
    }
    let field = |ns: &str, name: &str, text: &str| -> Result<_> {
        unique(doc.descendants().filter(|n| n.has_tag_name((ns, name))))?
            .filter(|n| {
                n.parent_element() == Some(container)
                    && n.children().count() == 1
                    && n.text() == Some(text)
            })
            .ok_or_else(|| REJECT.into())
    };
    field(AST, "version", "11.0.0.3000")?;
    field(NINE, "Rating", "0")?;
    field(NINE, "Label", "0")?;
    let anchor = field(NINE, "about", "nine-tags")?;
    if let Some(packet) = unique(
        doc.descendants()
            .filter(|n| n.tag_name().name() == "XMLPackets"),
    )? {
        if !packet.has_tag_name((AST, "XMLPackets")) || packet.parent_element() != Some(container) {
            return Err(REJECT.into());
        }
        Ok((packet.range(), variant))
    } else {
        let offset = anchor.range().start;
        Ok((offset..offset, variant))
    }
}

#[derive(PartialEq)]
pub(in crate::nikon) struct CameraSelection {
    range: Range<usize>,
    extra: String,
    newline: &'static str,
    pub(in crate::nikon) initial: bool,
}

impl CameraSelection {
    pub(in crate::nikon) fn inspect(s: &Snapshot, photo: &Path) -> Result<(Marks, Self)> {
        if sidecar_for(photo).as_ref() != Some(&s.path)
            || !photo
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("nef"))
        {
            return Err(REJECT.into());
        }
        let (range, variant) = location(&s.xml)?;
        let newline = variant.newline();
        let (model, raw) = crate::photo::nef_camera_xmp(photo)?;
        let extra = camera_fields(&model, raw.as_deref())?;
        let current = &s.xml[range.clone()];
        let initial = current
            == raw
                .as_deref()
                .map(|r| block(r, newline))
                .unwrap_or_default();
        let marks = if initial {
            Marks::default()
        } else {
            let (rating, label) = s.fields.selection();
            let m = Marks {
                rating: rating.unwrap_or_default(),
                label,
            };
            if extra.is_empty() || current != selection_block(m, &extra, newline)? {
                return Err(REJECT.into());
            }
            m
        };
        Ok((
            marks,
            Self {
                range,
                extra,
                newline,
                initial,
            },
        ))
    }

    pub(in crate::nikon) fn write(&self, xml: &str, value: Marks) -> Result<String> {
        let mut packet = selection_block(value, &self.extra, self.newline)?;
        if self.range.is_empty() {
            packet.push_str(self.newline);
            packet.push_str("         ");
        }
        let mut out = xml.to_owned();
        out.replace_range(self.range.clone(), &packet);
        if out.len() as u64 > LIMIT
            || parse(&out)?.selection()
                != ((value.rating != 0).then_some(value.rating), value.label)
        {
            return Err("选片记录写入校验失败".into());
        }
        Ok(out)
    }

    // Only for verifying a prior digest. Rebuild a candidate from the
    // original NEF and the exact studio-generated selection-only shape.
    pub(in crate::nikon) fn restore_defaults(photo: &Path, neutral: &str) -> Result<String> {
        let (range, variant) = location(neutral)?;
        let newline = variant.newline();
        if neutral[range.clone()] != selection_block(Marks::default(), "", newline)? {
            return Err(REJECT.into());
        }
        let (model, raw) = crate::photo::nef_camera_xmp(photo)?;
        let extra = camera_fields(&model, raw.as_deref())?;
        if extra.is_empty() {
            return Err(REJECT.into());
        }
        Self {
            range,
            extra,
            newline,
            initial: false,
        }
        .write(neutral, Marks::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nikon::exchange::tests::{sample, sample_mac, snapshot};

    fn packet_from(base: String) -> String {
        base.replace("<rdf:Description ", &format!(
            "<rdf:Description xmlns:ast=\"{AST}\" xmlns:astype=\"http://ns.nikon.com/asteroid/Types/1.0/\" "
        )).replace("<e:version>", "<ast:version>11.0.0.3000</ast:version><e:about>nine-tags</e:about><e:Rating>0</e:Rating><e:Label>0</e:Label><e:version>")
    }
    fn packet() -> String {
        packet_from(sample())
    }

    // Little-endian root IFD with optional tag 700. No real image is needed.
    fn camera(model: &str, xmp: Option<&str>) -> Vec<u8> {
        let mut file = vec![0; 64];
        file[..8].copy_from_slice(b"II*\0\x08\0\0\0");
        file[8] = if xmp.is_some() { 3 } else { 2 };
        let mut add = |at: usize, tag: u16, kind: u16, bytes: &[u8]| {
            let offset = file.len() as u32;
            file[at..at + 2].copy_from_slice(&tag.to_le_bytes());
            file[at + 2..at + 4].copy_from_slice(&kind.to_le_bytes());
            file[at + 4..at + 8].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
            file[at + 8..at + 12].copy_from_slice(&offset.to_le_bytes());
            file.extend_from_slice(bytes);
        };
        add(10, 271, 2, b"NIKON CORPORATION\0");
        add(22, 272, 2, format!("{model}\0").as_bytes());
        if let Some(x) = xmp {
            add(34, 700, 1, x.as_bytes());
        }
        file
    }

    #[test]
    fn verified_empty_slot_can_create_all_selection_pairs_without_changing_other_fields()
    -> Result<()> {
        let temp = tempfile::tempdir()?;
        let photo = temp.path().join("pair.NEF");
        std::fs::write(&photo, camera("NIKON D90", None))?;
        for (base, newline) in [(packet(), "\r\n"), (packet_from(sample_mac()), "\n")] {
            let mut input = snapshot(base);
            input.path = sidecar_for(&photo).unwrap();
            let (_, source) = CameraSelection::inspect(&input, &photo)?;
            assert!(source.initial);
            for rating in 0..=5 {
                for label in 0..=9 {
                    let marks = Marks { rating, label };
                    let xml = source.write(&input.xml, marks)?;
                    assert_eq!(
                        xml.replace(
                            &(selection_block(marks, "", newline)? + newline + "         "),
                            ""
                        ),
                        input.xml
                    );
                    let after = snapshot(xml);
                    assert_eq!(after.marks()?, marks);
                    assert_eq!(after.fields.exposure_ev, Some(1.));
                }
            }
        }
        let mut input = snapshot(packet());
        input.path = sidecar_for(&photo).unwrap();
        for altered in [
            packet().replace("1.11 W", "1.12 W"),
            packet().replace("11.0.0.3000", "11.1.0.3001"),
            packet().replace("<e:Rating>0", "<e:Rating>4"),
            packet().replace("<e:Label>0", "<e:Label>3"),
            packet().replace(
                "<rdf:Description ",
                "<rdf:Description ast:XMLPackets=\"custom\" ",
            ),
            packet().replace(
                "<e:about>",
                &format!("<p:Label xmlns:p=\"{XMP}\">custom</p:Label><e:about>"),
            ),
            packet().replace("<e:about>", "<ast:XMLPackets/><e:about>"),
            packet().replace(
                "<e:about>",
                "<other:XMLPackets xmlns:other=\"foreign\"/><e:about>",
            ),
            packet().replace("<e:about>", "<e:about>nine-tags</e:about><e:about>"),
            packet().replace("end=\"w\"", "end=\"r\""),
        ] {
            input.xml = altered;
            assert!(CameraSelection::inspect(&input, &photo).is_err());
        }
        Ok(())
    }

    #[test]
    fn missing_or_modified_camera_data_is_not_a_blank_selection() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let photo = temp.path().join("pair.NEF");
        let raw = format!(
            "{START}<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"{RDF}\"><rdf:Description rdf:about=\"\" xmlns:xap=\"{XMP}\"><xap:Rating>0</xap:Rating> </rdf:Description></rdf:RDF></x:xmpmeta>"
        );
        let tail = "<?xpacket end='w'?>";
        let raw = format!("{raw}{}{tail}", " ".repeat(2048 - raw.len() - tail.len()));
        let original = camera("NIKON 1 J1", Some(&raw));
        std::fs::write(&photo, &original)?;
        let mut input = snapshot(packet());
        input.path = sidecar_for(&photo).unwrap();
        assert!(CameraSelection::inspect(&input, &photo).is_err());
        let with_packet =
            |x: &str| packet().replace("<e:about>", &(block(x, "\r\n") + "<e:about>"));
        input.xml = with_packet(&raw);
        assert!(CameraSelection::inspect(&input, &photo)?.1.initial);
        // Mac 1.10 M requires LF wrapper and rejects a CRLF wrapper.
        let mac_with = |nl: &str| {
            packet_from(sample_mac()).replace("<e:about>", &(block(&raw, nl) + "<e:about>"))
        };
        input.xml = mac_with("\n");
        assert!(CameraSelection::inspect(&input, &photo)?.1.initial);
        input.xml = mac_with("\r\n");
        assert!(CameraSelection::inspect(&input, &photo).is_err());
        input.xml = with_packet(&raw.replace(">0<", ">2<"));
        assert!(CameraSelection::inspect(&input, &photo).is_err());
        input.xml = with_packet(&raw);
        let mut bad_type = original.clone();
        bad_type[36] = 7;
        let mut duplicate = original.clone();
        duplicate[8] = 4;
        duplicate.copy_within(34..46, 46);
        for bad in [
            bad_type,
            duplicate,
            original[..42].to_vec(),
            original[..original.len() - 1].to_vec(),
            camera("NIKON 1 J1", Some(&raw.replace(">0<", ">5<"))),
            camera("NIKON D90", Some(&raw)),
            camera("NIKON Z 9", None),
        ] {
            std::fs::write(&photo, bad)?;
            assert!(CameraSelection::inspect(&input, &photo).is_err());
        }
        Ok(())
    }
}
