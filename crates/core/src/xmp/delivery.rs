//! Take a snapshot of explicitly supported fields only. Never copy an arbitrary
//! packet (which can include private namespaces, embedded thumbnails and GPS).
use super::{FIELDS, Packet, preset::Local};
use crate::Result;
use image::{ImageDecoder, ImageReader};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io::Write, path::Path};

const XAP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Fields(BTreeMap<String, String>);

impl Fields {
    pub fn snapshot(photo: &Path) -> Result<Option<Self>> {
        let (record, packet) = Local::load(photo)?;
        if !record.exists() {
            return Ok(None);
        }
        packet.check_editable(|i, _| !packet.values[i].is_empty())?;
        let values = FIELDS
            .iter()
            .zip(packet.values)
            .filter(|(_, v)| !v.is_empty())
            .map(|(f, v)| (f.id(), v))
            .collect::<BTreeMap<_, _>>();
        if values.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self(values)))
    }
    pub fn packet(&self, jpeg: bool) -> Result<Vec<u8>> {
        let values = FIELDS
            .iter()
            .map(|f| self.0.get(&f.id()).cloned().unwrap_or_default())
            .collect::<Vec<_>>();
        if self.0.is_empty() || values.iter().filter(|s| !s.is_empty()).count() != self.0.len() {
            return Err("无效或无法识别的导出 XMP 字段".into());
        }
        let body = Packet::empty().render(&values)?;
        let raw=format!("<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n{body}\n<?xpacket end=\"w\"?>").into_bytes();
        if jpeg && raw.len() + XAP.len() + 2 > u16::MAX as usize {
            return Err("XMP 超过单个 JPEG APP1 容量，请精简文字或改用 TIFF".into());
        }
        Ok(raw)
    }
}

pub fn read_embedded(photo: &Path) -> Result<Option<Packet>> {
    let reader = ImageReader::open(photo)?.with_guessed_format()?;
    let raw = match reader.format() {
        Some(image::ImageFormat::Tiff) => {
            let mut tags =
                tiff::decoder::Decoder::new(std::io::BufReader::new(std::fs::File::open(photo)?))?;
            crate::verify::tiff_bytes(
                tags.image_ifd(),
                tiff::tags::Tag::Unknown(700),
                4 * 1024 * 1024,
            )?
        }
        Some(image::ImageFormat::Jpeg) => reader.into_decoder()?.xmp_metadata()?,
        _ => return Err("仅读取 JPEG 或 TIFF 成片的内嵌 XMP".into()),
    };
    let Some(mut buffer) = raw else {
        return Ok(None);
    };
    if buffer.len() > 4 * 1024 * 1024 {
        return Err("嵌入 XMP 超过 4 MiB".into());
    }
    while buffer.last() == Some(&0) {
        buffer.pop();
    }
    Ok(Some(Packet::parse(String::from_utf8(buffer)?)?))
}

// This only sees the stream produced by our own encoder. Keep JFIF and EXIF
// ahead of XMP, preserve ICC and entropy-coded data byte-for-byte.
pub(crate) fn write_jpeg(mut out: impl Write, jpeg: &[u8], packet: &[u8]) -> Result<()> {
    let len = u16::try_from(2 + XAP.len() + packet.len()).map_err(|_| "XMP too large for JPEG")?;
    if !jpeg.starts_with(&[0xff, 0xd8]) {
        return Err("invalid JPEG header".into());
    }
    let mut pos = 2;
    while let Some(&[0xff, 0xe0 | 0xe1, hi, lo]) = jpeg.get(pos..pos + 4) {
        let size = u16::from_be_bytes([hi, lo]) as usize;
        if size < 2 || pos + 2 + size > jpeg.len() {
            return Err("invalid JPEG marker size".into());
        }
        pos += 2 + size;
    }
    out.write_all(&jpeg[..pos])?;
    out.write_all(&[0xff, 0xe1])?;
    out.write_all(&len.to_be_bytes())?;
    out.write_all(XAP)?;
    out.write_all(packet)?;
    out.write_all(&jpeg[pos..])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Rgb16,
        output::{Options, export_with_records},
        photo::Photo,
    };
    use std::fs;
    #[test]
    fn exported_xmp_is_bounded_and_excludes_arbitrary_xml_or_private_properties() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("a.NEF");
        fs::write(&src, b"original").unwrap();
        let mut values = Packet::empty().values;
        values[0] = "夏日 & 荷花".into();
        values[3] = "森林\n晴空".into();
        values[4] = "© Photographer".into();
        values[8] = "广州".into();
        let raw=Packet::empty().render(&values).unwrap().replace("</rdf:Description>",
            "<priv:secret xmlns:priv=\"urn:unknown\">private-source-raw</priv:secret></rdf:Description>");
        let (mut local, _) = Local::load(&src).unwrap();
        local.save(&Packet::parse(raw).unwrap(), &values).unwrap();
        let data = Fields::snapshot(&src).unwrap().unwrap();
        let photo = Photo {
            make: "NIKON".into(),
            iso: Some(640),
            ..Default::default()
        };
        let image = Rgb16::from_fn(101, 77, |x, y| {
            image::Rgb([(x * 602) as u16, (y * 807) as u16, 12345])
        });
        for (ext, tiff8) in [("jpg", false), ("tif", true), ("tif", false)] {
            let mut pixels = None;
            for embed in [false, true] {
                let path = tmp.path().join(format!("image-{embed}-{tiff8}.{ext}"));
                let options = Options {
                    tiff8,
                    ..Default::default()
                };
                let icc = vec![31u8; 8192];
                export_with_records(
                    &path,
                    image.clone(),
                    Some(icc.clone()),
                    options,
                    Some(&photo),
                    embed.then_some(&data),
                )
                .unwrap();
                let xmp = read_embedded(&path).unwrap();
                assert_eq!(xmp.is_some(), embed);
                if let Some(p) = xmp {
                    assert_eq!(p.values, values);
                    assert!(!p.raw.contains("private-source-raw"));
                }
                let profile = if ext == "jpg" {
                    ImageReader::open(&path)
                        .unwrap()
                        .into_decoder()
                        .unwrap()
                        .icc_profile()
                        .unwrap()
                } else {
                    let mut tags = tiff::decoder::Decoder::new(std::io::BufReader::new(
                        fs::File::open(&path).unwrap(),
                    ))
                    .unwrap();
                    let bytes = tags.get_tag_u8_vec(tiff::tags::Tag::IccProfile).unwrap();
                    if !tiff8 {
                        let reference = crate::verify::Reference::open(&path).unwrap();
                        assert!(reference.icc.as_ref() == Some(&bytes));
                    }
                    Some(bytes)
                };
                assert!(
                    profile.as_ref() == Some(&icc),
                    "ICC mismatch for {path:?} read {:?} bytes",
                    profile.map(|bytes| bytes.len())
                );
                let meta = crate::photo::read(&path).unwrap();
                assert_eq!((meta.make.as_str(), meta.iso), ("NIKON", Some(640)));
                let rendered = image::open(&path).unwrap().into_rgb16();
                if let Some(reference) = pixels.take() {
                    assert_eq!(rendered, reference);
                }
                pixels = Some(rendered);
            }
        }
    }
    #[test]
    fn no_truncation_when_xmp_exceeds_app1_and_no_unknown_keys() {
        let fields = Fields(BTreeMap::from([(
            "dc:description".into(),
            "&".repeat(20000),
        )]));
        assert!(fields.packet(true).is_err());
        assert!(fields.packet(false).unwrap().len() > 65535);
        assert!(
            Fields(BTreeMap::from([("x:unknown".into(), "value".into())]))
                .packet(false)
                .is_err()
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("name.jpg");
        assert!(
            export_with_records(
                &path,
                Rgb16::new(1, 1),
                None,
                Options::default(),
                None,
                Some(&fields)
            )
            .is_err()
        );
        assert!(!path.exists());
    }
}
