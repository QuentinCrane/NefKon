//! Take a snapshot of explicitly supported fields only. Never copy an arbitrary
//! packet (which can include private namespaces, embedded thumbnails and GPS).
use super::{FIELDS, Packet, preset::Local};
use crate::Result;
use image::{ImageDecoder, ImageReader};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io::{self, Write}, path::Path};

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

/// Insert the bounded APP1 XMP packet after the encoder's leading JFIF/EXIF
/// markers. Only four marker header bytes are buffered, even when a marker
/// body, marker header, or SOI is split across arbitrary writes. Once XMP is
/// inserted, the rest of the JPEG is forwarded unchanged.
pub(crate) struct JpegXmpWriter<'a, W> {
    out: W,
    packet: &'a [u8],
    length: [u8; 2],
    header: [u8; 4],
    used: usize,
    remaining: usize,
    soi: bool,
    inserted: bool,
    failed: bool,
}
impl<'a, W: Write> JpegXmpWriter<'a, W> {
    pub(crate) fn new(out: W, packet: &'a [u8]) -> Result<Self> {
        let length = packet.len().checked_add(2 + XAP.len())
            .and_then(|n| u16::try_from(n).ok())
            .ok_or("XMP too large for JPEG")?.to_be_bytes();
        Ok(Self { out, packet, length, header: [0; 4], used: 0, remaining: 0,
            soi: false, inserted: false, failed: false })
    }
    fn invalid(message: &'static str) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, message)
    }
    fn emit_xmp(&mut self) -> io::Result<()> {
        self.out.write_all(&[0xff, 0xe1])?;
        self.out.write_all(&self.length)?;
        self.out.write_all(XAP)?;
        self.out.write_all(self.packet)?;
        self.out.write_all(&self.header[..self.used])?;
        self.used = 0;
        self.inserted = true;
        Ok(())
    }
    fn feed(&mut self, mut input: &[u8]) -> io::Result<()> {
        while !input.is_empty() {
            if self.inserted {
                return self.out.write_all(input);
            }
            if self.remaining != 0 {
                let n = self.remaining.min(input.len());
                self.out.write_all(&input[..n])?;
                self.remaining -= n;
                input = &input[n..];
                continue;
            }
            let need = if self.soi { 4 } else { 2 };
            let n = (need - self.used).min(input.len());
            self.header[self.used..self.used+n].copy_from_slice(&input[..n]);
            self.used += n;
            input = &input[n..];
            if self.used < need {
                continue;
            }
            if !self.soi {
                if self.header[..2] != [0xff, 0xd8] {
                    return Err(Self::invalid("invalid JPEG header"));
                }
                self.out.write_all(&self.header[..2])?;
                self.soi = true;
                self.used = 0;
            } else if let [0xff, 0xe0 | 0xe1, hi, lo] = self.header {
                let size = u16::from_be_bytes([hi, lo]) as usize;
                if size < 2 {
                    return Err(Self::invalid("invalid JPEG marker size"));
                }
                self.out.write_all(&self.header)?;
                self.remaining = size - 2;
                self.used = 0;
            } else {
                self.emit_xmp()?;
            }
        }
        Ok(())
    }
    /// Finish is mandatory: validate the leading marker sizes and handle a
    /// final short non-APP header exactly as the complete-buffer inserter.
    /// The caller publishes the private temporary output only on success.
    pub(crate) fn finish(mut self) -> io::Result<()> {
        if self.failed {
            return Err(Self::invalid("JPEG XMP stream previously failed"));
        }
        if !self.soi {
            return Err(Self::invalid("invalid JPEG header"));
        }
        if self.remaining != 0 {
            return Err(Self::invalid("invalid JPEG marker size"));
        }
        if !self.inserted {
            self.emit_xmp()?;
        }
        self.out.flush()
    }
}
impl<W: Write> Write for JpegXmpWriter<'_, W> {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        if self.failed {
            return Err(Self::invalid("JPEG XMP stream previously failed"));
        }
        let result = self.feed(input);
        if result.is_err() {
            // The inner writer might have accepted a prefix before failing.
            // Never attempt to replay that write or insert another packet.
            self.failed = true;
        }
        result.map(|()| input.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        if self.failed {
            return Err(Self::invalid("JPEG XMP stream previously failed"));
        }
        let result = self.out.flush();
        if result.is_err() {
            self.failed = true;
        }
        result
    }
}

#[cfg(test)]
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
    fn jpeg_stream_preserves_marker_order_and_every_possible_chunk_boundary() {
        let mut jpeg = vec![0xff,0xd8,0xff,0xe0,0,4,41,42,0xff,0xe1,0xff,0xff];
        jpeg.extend((0..65533).map(|n| (n%251) as u8));
        jpeg.extend_from_slice(&[0xff,0xe1,0,2,0xff,0xe2,0,4,61,62,0xff,0xda,0,5,71,72,73,0xff,0,0xff,0xd9]);
        let short = [0xff,0xd8,0xff,0xd9];
        let naked = [0xff,0xd8,0xff,0xdb,0,4,81,82,0xff,0xd9];
        let packet = b"<x:xmpmeta xmlns:x='adobe:ns:meta/'/>";
        for source in [jpeg.as_slice(),short.as_slice(),naked.as_slice()] {
            let mut expected=Vec::new();
            super::write_jpeg(&mut expected,source,packet).unwrap();
            for chunk in [1,2,3,4,5,7,64,4096,65536,100000] {
                let mut got=Vec::new();
                let mut out=JpegXmpWriter::new(&mut got,packet).unwrap();
                for bytes in source.chunks(chunk) {
                    out.write_all(bytes).unwrap();
                    // Even an early flush cannot misplace a partial marker.
                    if chunk > 1 {out.flush().unwrap();}
                }
                out.finish().unwrap();
                assert!(got==expected,"JPEG stream differs for chunk {chunk}");
            }
        }
    }
    #[test]
    fn jpeg_stream_rejects_malformed_prefix_oversized_packet_and_replay_after_failure() {
        for input in [&[0xff][..], &[1,2][..], &[0xff,0xd8,0xff,0xe1,0,1][..], &[0xff,0xd8,0xff,0xe0,0,5,9][..]] {
            let mut out=JpegXmpWriter::new(Vec::new(),b"packet").unwrap();
            if out.write_all(input).is_ok() {assert!(out.finish().is_err());}
        }
        assert!(JpegXmpWriter::new(Vec::new(),&vec![0;65536]).is_err());
        struct Limit(usize);
        impl Write for Limit {
            fn write(&mut self,buf:&[u8])->io::Result<usize>{
                if self.0==0 {return Err(io::Error::new(io::ErrorKind::StorageFull,"test full"));}
                let n=buf.len().min(self.0);self.0-=n;Ok(n)
            }
            fn flush(&mut self)->io::Result<()>{Ok(())}
        }
        for limit in [1,3,8,20] {
            let mut out=JpegXmpWriter::new(Limit(limit),b"ABCDE").unwrap();
            let jpeg=[0xff,0xd8,0xff,0xe0,0,2,0xff,0xdb,0,3,1,0xff,0xd9];
            assert!(out.write_all(&jpeg).is_err());
            assert!(out.write_all(b"retry").is_err());
            assert!(out.flush().is_err());
            assert!(out.finish().is_err());
        }
    }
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
