use crate::{Result, Rgb16, photo::Photo};
use image::{GenericImageView, ImageEncoder, codecs::jpeg::JpegEncoder};
#[cfg(test)]
use image::DynamicImage;
use std::{
    io::{BufWriter, Cursor, Seek, Write},
    path::Path,
};
use tiff::{
    encoder::{
        Compression, DirectoryEncoder, Rational, TiffEncoder, TiffKindStandard, colortype::RGB16,
    },
    tags::Tag,
};

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub jpeg_quality: u8,
    pub tiff8: bool,
    pub lzw: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            jpeg_quality: 95,
            tiff8: false,
            lzw: true,
        }
    }
}
/// Encode to a new file via a private temporary file and no-clobber publication.
pub fn export(path: &Path, rgb: Rgb16, profile: Option<Vec<u8>>) -> Result<()> {
    export_with(path, rgb, profile, Options::default())
}
pub fn export_with(path: &Path, rgb: Rgb16, profile: Option<Vec<u8>>, opts: Options) -> Result<()> {
    export_with_metadata(path, rgb, profile, opts, None)
}
/// Preserve only an explicit whitelist of ordinary photography EXIF; never copy MakerNote/GPS or serials.
pub fn export_with_metadata(
    path: &Path,
    rgb: Rgb16,
    profile: Option<Vec<u8>>,
    opts: Options,
    metadata: Option<&Photo>,
) -> Result<()> {
    export_with_records(path, rgb, profile, opts, metadata, None)
}

pub fn export_with_records(
    path: &Path,
    rgb: Rgb16,
    profile: Option<Vec<u8>>,
    opts: Options,
    metadata: Option<&Photo>,
    xmp: Option<&crate::xmp::delivery::Fields>,
) -> Result<()> {
    export_with_progress(path, rgb, profile, opts, metadata, xmp, &|_| {})
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Bytes produced by the encoder, including any TIFF directory rewrites.
    Encoded(u64),
    Saving,
}

pub fn export_with_progress(
    path: &Path,
    rgb: Rgb16,
    profile: Option<Vec<u8>>,
    opts: Options,
    metadata: Option<&Photo>,
    xmp: Option<&crate::xmp::delivery::Fields>,
    report: &dyn Fn(Progress),
) -> Result<()> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "tiff" | "tif" | "jpg" | "jpeg") {
        return Err("use .tif or .jpg".into());
    }
    if !(1..=100).contains(&opts.jpeg_quality) {
        return Err("JPEG quality must be 1..100".into());
    }
    let bytes = xmp
        .map(|x| x.packet(matches!(ext.as_str(), "jpeg" | "jpg")))
        .transpose()?;
    publish(path, |file| {
        encode(
            file,
            &ext,
            rgb,
            profile,
            opts,
            (metadata, bytes.as_deref()),
            report,
        )
    })
}

// Publish only after the encoder, buffered writes and final sync all succeed.
fn publish(path: &Path, write: impl FnOnce(&mut std::fs::File) -> Result<()>) -> Result<()> {
    if std::fs::symlink_metadata(path).is_ok() {
        return Err("target already exists".into());
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    write(temp.as_file_mut())?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}

// Count downstream of buffering. JPEG writes many small chunks; the XMP
// inserter preserves these encoder-byte counts while streaming its packet.
struct Meter<'a, W> {
    inner: W,
    bytes: u64,
    reported: u64,
    report: &'a dyn Fn(Progress),
}

impl<W: Write> Write for Meter<'_, W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(buf)?;
        let old = self.bytes;
        self.bytes += n as u64;
        if self.bytes / 65536 != old / 65536 {
            self.report_progress();
        }
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

impl<W> Meter<'_, W> {
    fn report_progress(&mut self) {
        if self.bytes > self.reported {
            self.reported = self.bytes;
            (self.report)(Progress::Encoded(self.bytes));
        }
    }
}

impl<W: Seek> Seek for Meter<'_, W> {
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(pos)
    }
}

pub fn encode_to(
    sink: impl Write + Seek,
    ext: &str,
    rgb: Rgb16,
    profile: Option<Vec<u8>>,
    opts: Options,
    metadata: Option<&Photo>,
    xmp_values: Option<&[String]>,
) -> Result<()> {
    let ext = ext.to_ascii_lowercase();
    if !matches!(ext.as_str(), "tiff" | "tif" | "jpg" | "jpeg") {
        return Err("use .tif or .jpg".into());
    }
    if !(1..=100).contains(&opts.jpeg_quality) {
        return Err("JPEG quality must be 1..100".into());
    }
    let packet = if let Some(values) = xmp_values {
        // Some means the caller supplied metadata; a mismatched field schema
        // must fail before writing, never silently produce a metadata-less file.
        if values.len() != crate::xmp::FIELDS.len() {
            return Err("XMP field count mismatch".into());
        }
        if values.iter().any(|v| !v.is_empty()) {
            let body = crate::xmp::Packet::empty().render(values)?;
            let raw = format!(
                "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n{body}\n<?xpacket end=\"w\"?>"
            )
            .into_bytes();
            if matches!(ext.as_str(), "jpg" | "jpeg") && raw.len() + 31 > u16::MAX as usize {
                return Err("XMP 超过单个 JPEG APP1 容量，请精简文字或改用 TIFF".into());
            }
            Some(raw)
        } else {
            None
        }
    } else {
        None
    };
    encode(
        sink,
        &ext,
        rgb,
        profile,
        opts,
        (metadata, packet.as_deref()),
        &|_| {},
    )
}

/// An 8-bit export can consume the existing 16-bit allocation. Pack pairs of
/// quantized channels into the prefix of the same Vec; every write is behind
/// the next unread sample. Native-endian storage makes the resulting byte
/// slice portable. No extra full-image allocation or unchecked cast is needed.
struct PackedRgb8 {
    width: u32,
    height: u32,
    samples: usize,
    data: Vec<u16>,
}

impl PackedRgb8 {
    fn from_rgb16(rgb: Rgb16) -> Result<Self> {
        let (width, height) = rgb.dimensions();
        let samples = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(3))
            .ok_or("RGB sample count overflow")?;
        let mut data = rgb.into_raw();
        if data.len() < samples {
            return Err("RGB input is undersized".into());
        }
        // ImageBuffer can own a longer allocation; only the image is exported.
        data.truncate(samples);
        #[inline]
        fn quantize(value: u16) -> u8 {
            // Exact image 0.25 u16 -> u8 rounding.
            ((u32::from(value) + 128) / 257) as u8
        }
        for i in 0..samples / 2 {
            data[i] = u16::from_ne_bytes([
                quantize(data[2 * i]),
                quantize(data[2 * i + 1]),
            ]);
        }
        if samples % 2 != 0 {
            data[samples / 2] = u16::from_ne_bytes([quantize(data[samples - 1]), 0]);
        }
        data.truncate(samples.div_ceil(2));
        Ok(Self {
            width,
            height,
            samples,
            data,
        })
    }

    fn bytes(&self) -> &[u8] {
        &bytemuck::cast_slice::<u16, u8>(&self.data)[..self.samples]
    }
}

/// Actual JPEG encoding shared by the ordinary and XMP-stream branches.
/// Keeping the meter before insertion preserves encoder-byte progress counts.
fn encode_jpeg_pixels(
    target: &mut dyn Write,
    img: &impl GenericImageView<Pixel = image::Rgb<u8>>,
    profile: Option<Vec<u8>>,
    quality: u8,
    metadata: Option<&Photo>,
    report: &dyn Fn(Progress),
) -> Result<()> {
    let mut file = BufWriter::new(Meter {
        inner: target,
        bytes: 0,
        reported: 0,
        report,
    });
    let mut enc = JpegEncoder::new_with_quality(&mut file, quality);
    if let Some(icc) = profile {
        enc.set_icc_profile(icc)?;
    }
    if let Some(meta) = metadata {
        enc.set_exif_metadata(exif_packet(meta, img.width(), img.height())?)?;
    }
    enc.encode_image(img)?;
    file.flush()?;
    file.get_mut().report_progress();
    Ok(())
}

fn encode(
    sink: impl Write + Seek,
    ext: &str,
    rgb: Rgb16,
    profile: Option<Vec<u8>>,
    opts: Options,
    (metadata, xmp): (Option<&Photo>, Option<&[u8]>),
    report: &dyn Fn(Progress),
) -> Result<()> {
    if matches!(ext, "jpg" | "jpeg") {
        let packed = PackedRgb8::from_rgb16(rgb)?;
        let img = image::ImageBuffer::<image::Rgb<u8>, _>::from_raw(
            packed.width, packed.height, packed.bytes()
        ).ok_or("packed RGB image size mismatch")?;
        let jpeg = |target: &mut dyn Write| {
            encode_jpeg_pixels(target, &img, profile, opts.jpeg_quality, metadata, report)
        };
        let mut file = sink;
        if let Some(packet) = xmp {
            let mut writer = crate::xmp::delivery::JpegXmpWriter::new(&mut file, packet)?;
            jpeg(&mut writer)?;
            report(Progress::Saving);
            writer.finish()?;
        } else {
            jpeg(&mut file)?;
            report(Progress::Saving);
        }
    } else {
        let mut file = BufWriter::new(Meter {
            inner: sink,
            bytes: 0,
            reported: 0,
            report,
        });
        let mut enc = TiffEncoder::new(&mut file)?
            .with_compression(if opts.lzw {
                Compression::Lzw
            } else {
                Compression::Uncompressed
            })
            .with_predictor(if opts.lzw {
                // Integer horizontal prediction is lossless and makes photographic
                // gradients much more compressible with LZW (TIFF tag 317 == 2).
                tiff::encoder::Predictor::Horizontal
            } else {
                tiff::encoder::Predictor::None
            });
        let exif = metadata
            .map(|meta| exif_directory(&mut enc, meta, rgb.width(), rgb.height()))
            .transpose()?;
        if opts.tiff8 {
            let pixels = PackedRgb8::from_rgb16(rgb)?;
            let mut page =
                enc.new_image::<tiff::encoder::colortype::RGB8>(pixels.width, pixels.height)?;
            page.encoder().write_tag(Tag::Orientation, 1u16)?;
            if let Some(packet) = xmp {
                page.encoder().write_tag(Tag::Unknown(700), packet)?;
            }
            if let (Some(meta), Some(offset)) = (metadata, exif) {
                root_tags(page.encoder(), meta, offset)?;
            }
            if let Some(icc) = profile {
                page.encoder().write_tag(Tag::IccProfile, icc.as_slice())?;
            }
            page.write_data(pixels.bytes())?;
        } else {
            let mut page = enc.new_image::<RGB16>(rgb.width(), rgb.height())?;
            page.encoder().write_tag(Tag::Orientation, 1u16)?;
            if let Some(packet) = xmp {
                page.encoder().write_tag(Tag::Unknown(700), packet)?;
            }
            if let (Some(meta), Some(offset)) = (metadata, exif) {
                root_tags(page.encoder(), meta, offset)?;
            }
            if let Some(icc) = profile {
                page.encoder().write_tag(Tag::IccProfile, icc.as_slice())?;
            }
            page.write_data(rgb.as_raw())?;
        }
        file.flush()?;
        file.get_mut().report_progress();
        report(Progress::Saving);
    }
    Ok(())
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.max(1)
}
fn rational(x: f64) -> Option<Rational> {
    if !x.is_finite() || !(0.0..=1_000_000.).contains(&x) {
        return None;
    }
    if x == 0.0 {
        return Some(Rational { n: 0, d: 1 });
    }
    // Represent common photography unit shutter speeds (e.g. 1/125, 1/8000, 1/32000, 1/3)
    // as exact 1/N rationals rather than truncating at 1e-6 precision.
    if x < 1.0 {
        let inv = (1.0 / x).round();
        if inv >= 1.0 && inv <= f64::from(u32::MAX) && (x - 1.0 / inv).abs() <= 1e-9 * x {
            return Some(Rational {
                n: 1,
                d: inv as u32,
            });
        }
    }
    let d = (1_000_000u32)
        .min((f64::from(u32::MAX) / x.max(1.)).floor() as u32)
        .max(1);
    let n = (x * f64::from(d)).round() as u32;
    let g = gcd(n, d);
    Some(Rational { n: n / g, d: d / g })
}
fn ascii_text(s: &str) -> bool {
    !s.is_empty() && s.is_ascii() && !s.contains('\0')
}
fn exif_directory<W: Write + Seek>(
    enc: &mut TiffEncoder<W>,
    m: &Photo,
    w: u32,
    h: u32,
) -> Result<u32> {
    let mut d = enc.extra_directory()?;
    for (tag, v) in [(0x829a, m.shutter), (0x829d, m.aperture), (0x920a, m.focal)] {
        if let Some(r) = v.and_then(rational) {
            d.write_tag(Tag::Unknown(tag), r)?;
        }
    }
    if let Some(iso) = m.iso
        && let Ok(v) = u16::try_from(iso)
    {
        d.write_tag(Tag::Unknown(0x8827), v)?;
    }
    if ascii_text(&m.time) {
        d.write_tag(Tag::Unknown(0x9003), m.time.as_str())?;
    }
    if ascii_text(&m.lens) {
        d.write_tag(Tag::Unknown(0xa434), m.lens.as_str())?;
    }
    d.write_tag(Tag::Unknown(0xa002), w)?;
    d.write_tag(Tag::Unknown(0xa003), h)?;
    Ok(d.finish_with_offsets()?.offset)
}
fn root_tags<W: Write + Seek>(
    d: &mut DirectoryEncoder<'_, W, TiffKindStandard>,
    m: &Photo,
    exif: u32,
) -> Result<()> {
    d.write_tag(Tag::ExifDirectory, exif)?;
    if ascii_text(&m.make) {
        d.write_tag(Tag::Make, m.make.as_str())?;
    }
    if ascii_text(&m.model) {
        d.write_tag(Tag::Model, m.model.as_str())?;
    }
    d.write_tag(Tag::Software, "NefKon")?;
    Ok(())
}
fn exif_packet(meta: &Photo, w: u32, h: u32) -> Result<Vec<u8>> {
    let mut data = Cursor::new(Vec::new());
    let mut enc = TiffEncoder::new(&mut data)?;
    let offset = exif_directory(&mut enc, meta, w, h)?;
    let mut root = enc.image_directory()?;
    root.write_tag(Tag::Orientation, 1u16)?;
    root_tags(&mut root, meta, offset)?;
    root.finish()?;
    Ok(data.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_tracks_real_output_before_publication() {
        let tmp = tempfile::tempdir().unwrap();
        let image = Rgb16::from_fn(512, 384, |x, y| {
            let a = (x + y * 512).wrapping_mul(2654435761);
            image::Rgb([a as u16, (a >> 16) as u16, (a >> 8) as u16])
        });
        for (ext, tiff8) in [("jpg", false), ("tif", false), ("tif", true)] {
            let target = tmp.path().join(format!("progress-{tiff8}.{ext}"));
            let events = std::cell::RefCell::new(Vec::new());
            let opts = Options {
                tiff8,
                ..Options::default()
            };
            export_with_progress(&target, image.clone(), None, opts, None, None, &|event| {
                assert!(!target.exists());
                events.borrow_mut().push(event);
            })
            .unwrap();
            let mut events = events.into_inner();
            assert_eq!(events.pop(), Some(Progress::Saving));
            assert!(!events.is_empty());
            let mut previous = 0;
            for event in events {
                let Progress::Encoded(n) = event else {
                    panic!("premature save")
                };
                assert!(n > previous);
                previous = n;
            }
            assert!(target.exists());
            assert!(
                export_with_progress(&target, image.clone(), None, opts, None, None, &|_| panic!(
                    "target already exists"
                ))
                .is_err()
            );
        }
    }

    struct Limited<'a> {
        file: &'a mut std::fs::File,
        remaining: usize,
        kind: std::io::ErrorKind,
        failed: &'a mut bool,
    }

    impl Seek for Limited<'_> {
        fn seek(&mut self, position: std::io::SeekFrom) -> std::io::Result<u64> {
            self.file.seek(position)
        }
    }

    impl Write for Limited<'_> {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if self.remaining == 0 && !bytes.is_empty() {
                *self.failed = true;
                return Err(self.kind.into());
            }
            let n = self.file.write(&bytes[..bytes.len().min(self.remaining)])?;
            self.remaining -= n;
            Ok(n)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.file.flush()
        }
    }

    #[test]
    fn partial_writes_and_permission_failures_never_publish_truncated_photos() {
        use std::io::ErrorKind;
        let image = Rgb16::from_fn(90, 61, |x, y| {
            image::Rgb([
                (x * 619 + y * 79) as u16,
                (x * 367 + y * 367) as u16,
                (x * y * 211) as u16,
            ])
        });
        for (ext, tiff8, lzw) in [
            ("jpg", false, false),
            ("tif", true, false),
            ("tif", true, true),
            ("tif", false, false),
            ("tif", false, true),
        ] {
            let opts = Options {
                tiff8,
                lzw,
                ..Default::default()
            };
            for (remaining, kind) in [
                (0, ErrorKind::PermissionDenied),
                (47, ErrorKind::StorageFull),
                (511, ErrorKind::StorageFull),
            ] {
                let dir = tempfile::tempdir().unwrap();
                let target = dir.path().join(format!("交付.{ext}"));
                let mut failed = false;
                let result = publish(&target, |file| {
                    let sink = Limited {
                        file,
                        remaining,
                        kind,
                        failed: &mut failed,
                    };
                    encode(sink, ext, image.clone(), None, opts, (None, None), &|_| {})
                });
                assert!(failed && result.is_err(), "{ext} {opts:?} {remaining}");
                assert!(!target.exists());
                assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
                export_with(&target, image.clone(), None, opts).unwrap();
                assert_eq!(
                    image::open(target).unwrap().into_rgb16().dimensions(),
                    image.dimensions()
                );
            }
        }
    }

    #[test]
    fn whitelisted_exif_survives_jpeg_and_tiff_and_can_be_omitted() {
        let dir = tempfile::tempdir().unwrap();
        let meta = Photo {
            make: "NIKON CORPORATION".into(),
            model: "NIKON Z 30".into(),
            lens: "NIKKOR Z DX 16-50mm f/3.5-6.3 VR".into(),
            time: "2026:12:24 09:00:01".into(),
            subsecond: "34".into(),
            iso: Some(200),
            shutter: Some(1. / 125.),
            aperture: Some(5.6),
            focal: Some(35.),
            orientation: 6,
            focus: Some(crate::photo::Focus {
                frame: [100, 100],
                center: [50, 50],
                size: [20, 20],
            }),
            exposure_bias: Some(-0.5),
            nikon: crate::photo::NikonShooting {
                auto_kelvin: Some(4900),
                ..Default::default()
            },
            ..Default::default()
        };
        let pixels = Rgb16::from_fn(800, 600, |x, y| {
            image::Rgb([(x * 97) as u16, (y * 117) as u16, ((x + y) * 57) as u16])
        });
        for ext in ["jpg", "tif"] {
            let path = dir.path().join(format!("metadata.{ext}"));
            export_with_metadata(
                &path,
                pixels.clone(),
                None,
                Options {
                    lzw: false,
                    ..Default::default()
                },
                Some(&meta),
            )
            .unwrap();
            let p = crate::photo::read(&path).unwrap();
            assert_eq!(p.make, meta.make);
            assert_eq!(p.model, meta.model);
            assert_eq!(p.lens, meta.lens);
            assert_eq!(p.time, meta.time);
            assert!(
                p.subsecond.is_empty(),
                "preview-only field must not extend the export whitelist"
            );
            assert_eq!(p.iso, meta.iso);
            assert_eq!(p.shutter, meta.shutter);
            assert_eq!(p.aperture, meta.aperture);
            assert_eq!(p.focal, meta.focal);
            assert_eq!(p.orientation, 1);
            assert!(p.focus.is_none());
            assert!(p.exposure_bias.is_none());
            assert!(p.nikon.auto_kelvin.is_none());
            let no = dir.path().join(format!("no-metadata.{ext}"));
            export(&no, pixels.clone(), None).unwrap();
            assert!(crate::photo::read(&no).map_or(true, |p| p.model.is_empty()));
        }
    }
    #[test]
    fn tiff8_uncompressed_and_quality() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("rgb8.tif");
        let pixels = Rgb16::from_pixel(8, 5, image::Rgb([0, 32768, 65535]));
        export_with(
            &p,
            pixels.clone(),
            None,
            Options {
                tiff8: true,
                lzw: false,
                jpeg_quality: 80,
            },
        )
        .unwrap();
        let mut dec = tiff::decoder::Decoder::new(std::fs::File::open(&p).unwrap()).unwrap();
        assert_eq!(dec.colortype().unwrap(), tiff::ColorType::RGB(8));
        assert_eq!(dec.get_tag_u32(Tag::Compression).unwrap(), 1);
        assert!(matches!(
            dec.read_image().unwrap(),
            tiff::decoder::DecodingResult::U8(_)
        ));
        let jpg = d.path().join("jpg.jpg");
        export_with(
            &jpg,
            pixels,
            None,
            Options {
                jpeg_quality: 10,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(jpg.is_file());
    }
    #[test]
    fn retains_low_bits_and_never_replaces_an_export() {
        let path = std::env::temp_dir().join(format!(
            "nefkon-tiff-{}-{:?}.tif",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let pixels = Rgb16::from_pixel(5, 7, image::Rgb([1, 32769, 65534]));
        export(&path, pixels.clone(), None).unwrap();
        assert!(export(&path, Rgb16::new(1, 1), None).is_err());
        let check = crate::verify::Reference::open(&path).unwrap();
        assert_eq!(check.compression, 5);
        assert_eq!(check.pixels, pixels);
        assert!(check.icc.is_none());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn packed_rgb8_quantization_covers_all_u16_values_odd_tail_and_padding() {
        let all = (0u16..=u16::MAX).chain([0, u16::MAX]).collect::<Vec<_>>();
        let mut images = vec![Rgb16::from_raw(21846, 1, all).unwrap()];
        images.push(Rgb16::from_raw(1, 1, vec![127, 128, 65535, 12345]).unwrap());
        images.push(Rgb16::from_fn(5, 3, |x, y| {
            image::Rgb([(x * 271 + y * 23) as u16, 32896, 65535])
        }));
        for rgb in images {
            let expected = DynamicImage::ImageRgb16(rgb.clone()).into_rgb8();
            let ptr = rgb.as_raw().as_ptr();
            let packed = PackedRgb8::from_rgb16(rgb).unwrap();
            assert_eq!(packed.data.as_ptr(), ptr, "reused original allocation");
            assert_eq!(packed.bytes(), expected.as_raw());
            assert_eq!((packed.width, packed.height), expected.dimensions());
            assert_eq!(packed.data.len(), packed.samples.div_ceil(2));
        }
    }

    #[test]
    fn packed_tiff8_is_byte_exact_with_previous_full_conversion() {
        let rgb = Rgb16::from_fn(129, 127, |x, y| {
            image::Rgb([
                ((x * 317 + y * 197) & 65535) as u16,
                ((x * 103 + y * 511) & 65535) as u16,
                ((x * 233 + y * 173) & 65535) as u16,
            ])
        });
        let packet = b"<x:xmpmeta xmlns:x='adobe:ns:meta/'/>";
        let profile = vec![1, 2, 3, 4, 5, 6, 7];
        for lzw in [false, true] {
            let old_pixels = DynamicImage::ImageRgb16(rgb.clone()).into_rgb8();
            let mut expected = Cursor::new(Vec::new());
            let mut enc = TiffEncoder::new(&mut expected).unwrap()
                .with_compression(if lzw { Compression::Lzw } else { Compression::Uncompressed })
                .with_predictor(if lzw { tiff::encoder::Predictor::Horizontal }
                                else { tiff::encoder::Predictor::None });
            let mut page = enc.new_image::<tiff::encoder::colortype::RGB8>(
                old_pixels.width(), old_pixels.height()
            ).unwrap();
            page.encoder().write_tag(Tag::Orientation, 1u16).unwrap();
            page.encoder().write_tag(Tag::Unknown(700), &packet[..]).unwrap();
            page.encoder().write_tag(Tag::IccProfile, profile.as_slice()).unwrap();
            page.write_data(old_pixels.as_raw()).unwrap();
            let mut actual = Cursor::new(Vec::new());
            encode(
                &mut actual, "tif", rgb.clone(), Some(profile.clone()),
                Options { tiff8: true, lzw, ..Options::default() },
                (None, Some(packet)), &|_| {}
            ).unwrap();
            assert_eq!(actual.into_inner(), expected.into_inner(), "LZW={lzw}");
        }
    }

    #[test]
    fn exif_xmp_and_multichunk_icc_survive_jpeg_tiff16_and_tiff8_with_fast_shutter() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("DSC_9000.NEF");
        std::fs::write(&src, b"raw").unwrap();
        let mut xmp_values = crate::xmp::Packet::empty().values;
        for (i, slot) in xmp_values.iter_mut().enumerate() {
            *slot = match i {
                2 => "Alice & Bob\n摄影师".into(),
                3 => "飞鸟\nZ 8 <测试>".into(),
                _ => format!("字段-{i} & \"值\""),
            };
        }
        let (mut local, blank) = crate::xmp::preset::Local::load(&src).unwrap();
        local.save(&blank, &xmp_values).unwrap();
        let fields = crate::xmp::delivery::Fields::snapshot(&src)
            .unwrap()
            .unwrap();
        let meta = Photo {
            make: "NIKON CORPORATION".into(),
            model: "NIKON Z 8".into(),
            lens: "NIKKOR Z 180-600mm f/5.6-6.3 VR".into(),
            time: "2026:12:30 10:15:30".into(),
            subsecond: "99".into(),
            iso: Some(6400),
            shutter: Some(1. / 32000.),
            aperture: Some(5.6),
            focal: Some(600.),
            orientation: 6,
            exposure_bias: Some(0.33),
            ..Default::default()
        };
        let pixels = Rgb16::from_fn(96, 64, |x, y| {
            image::Rgb([(x * 650) as u16, (y * 900) as u16, ((x ^ y) * 513) as u16])
        });
        // Exceeds a single JPEG APP2 64 KiB segment to exercise multi-chunk ICC alongside EXIF + XMP.
        let large_icc: Vec<u8> = (0..72_000).map(|i| ((i * 37) % 251) as u8).collect();

        for (name, ext, opts) in [
            (
                "jpeg",
                "jpg",
                Options {
                    jpeg_quality: 92,
                    tiff8: false,
                    lzw: false,
                },
            ),
            (
                "tiff16-lzw",
                "tif",
                Options {
                    jpeg_quality: 95,
                    tiff8: false,
                    lzw: true,
                },
            ),
            (
                "tiff8-lzw",
                "tif",
                Options {
                    jpeg_quality: 95,
                    tiff8: true,
                    lzw: true,
                },
            ),
        ] {
            let target = dir.path().join(format!("{name}.{ext}"));
            export_with_records(
                &target,
                pixels.clone(),
                Some(large_icc.clone()),
                opts,
                Some(&meta),
                Some(&fields),
            )
            .unwrap();
            let got_meta = crate::photo::read(&target).unwrap();
            assert_eq!(got_meta.make, meta.make, "{name}");
            assert_eq!(got_meta.model, meta.model, "{name}");
            assert_eq!(got_meta.lens, meta.lens, "{name}");
            assert_eq!(got_meta.time, meta.time, "{name}");
            assert_eq!(got_meta.iso, meta.iso, "{name}");
            assert_eq!(got_meta.shutter, meta.shutter, "{name}");
            assert_eq!(got_meta.aperture, meta.aperture, "{name}");
            assert_eq!(got_meta.focal, meta.focal, "{name}");
            assert_eq!(got_meta.orientation, 1, "{name}");
            assert!(got_meta.subsecond.is_empty(), "{name}");
            assert!(got_meta.exposure_bias.is_none(), "{name}");

            let got_xmp = crate::xmp::delivery::read_embedded(&target)
                .unwrap()
                .unwrap();
            assert_eq!(got_xmp.values, xmp_values, "{name}");

            let got_icc = if ext == "jpg" {
                use image::ImageDecoder;
                image::ImageReader::open(&target)
                    .unwrap()
                    .into_decoder()
                    .unwrap()
                    .icc_profile()
                    .unwrap()
            } else {
                let mut dec =
                    tiff::decoder::Decoder::new(std::fs::File::open(&target).unwrap()).unwrap();
                Some(dec.get_tag_u8_vec(Tag::IccProfile).unwrap())
            };
            assert_eq!(got_icc.as_ref(), Some(&large_icc), "{name}");
        }
    }

    #[test]
    fn streamed_jpeg_encoder_is_byte_identical_to_full_buffer_oracle() {
        let pixels=Rgb16::from_fn(149,197,|x,y|image::Rgb([(x*650+y*12) as u16,(y*900+x*27) as u16,((x^y)*513) as u16]));

        let image=DynamicImage::ImageRgb16(pixels.clone()).into_rgb8();
        let meta=Photo {make:"NIKON".into(), model:"Z 30".into(), iso:Some(640), aperture:Some(2.8), ..Default::default()};
        let profile:Vec<u8>=(0..72000).map(|i|((i*37)%251) as u8).collect();
        let packet=b"<x:xmpmeta xmlns:x='adobe:ns:meta/'/>";
        for quality in [1,92,100] {
            let mut encoded=Vec::new();
            encode_jpeg_pixels(&mut encoded,&image,Some(profile.clone()),quality,Some(&meta),&|_|{}).unwrap();
            let mut expected=Vec::new();
            crate::xmp::delivery::write_jpeg(&mut expected,&encoded,packet).unwrap();
            let mut actual=Cursor::new(Vec::new());
            encode(&mut actual,"jpg",pixels.clone(),Some(profile.clone()),Options{jpeg_quality:quality,..Default::default()},(Some(&meta),Some(packet)),&|_|{}).unwrap();
            assert!(actual.into_inner()==expected,"JPEG bytes differ at quality {quality}");
        }
    }

    #[test]
    #[ignore = "real local JPEG, isolated output, actual XMP encoder memory/timing diagnostic"]
    fn benchmark_jpeg_xmp_stream_real() -> Result<()> {
        use std::{path::PathBuf,time::Instant};
        let path=PathBuf::from(std::env::var_os("NEFKON_JPEG_XMP_BENCH_INPUT").ok_or("missing JPEG sample")?);
        let output=PathBuf::from(std::env::var_os("NEFKON_JPEG_XMP_BENCH_OUT").ok_or("missing isolated output")?);
        let mode=std::env::var("NEFKON_JPEG_XMP_BENCH_MODE")?;
        let img=crate::decode::raster(&path,None)?.0.into_rgb8();
        let profile=crate::color::srgb_icc()?;
        let meta=Photo{make:"NIKON CORPORATION".into(),model:"NIKON Z 30".into(),iso:Some(640),shutter:Some(1./125.),aperture:Some(5.6),..Default::default()};
        let mut values=crate::xmp::Packet::empty().values;
        values[0]="NefKon exact XMP stream".into();values[3]="Real export & unicode metadata".into();
        let body=crate::xmp::Packet::empty().render(&values)?;
        let packet=format!("<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n{body}\n<?xpacket end=\"w\"?>").into_bytes();
        let mut file=std::fs::OpenOptions::new().write(true).create_new(true).open(&output)?;
        let start=Instant::now();
        let staged=if mode=="old"{
            let mut encoded=Vec::new();
            encode_jpeg_pixels(&mut encoded,&img,Some(profile),100,Some(&meta),&|_|{})?;
            crate::xmp::delivery::write_jpeg(&mut file,&encoded,&packet)?;
            encoded.capacity()
        }else if mode=="new"{
            let mut out=crate::xmp::delivery::JpegXmpWriter::new(&mut file,&packet)?;
            encode_jpeg_pixels(&mut out,&img,Some(profile),100,Some(&meta),&|_|{})?;
            out.finish()?;
            4
        }else{return Err("invalid benchmark mode".into())};
        file.sync_all()?;
        let elapsed=start.elapsed().as_secs_f64()*1000.;
        let len=file.metadata()?.len();drop(file);
        let sha=crate::mask_assets::sha256_file(&output)?;
        println!("JPEG_XMP mode={mode} size={}x{} ms={elapsed:.3} bytes={len} staging_capacity={staged} sha={:02x?}",img.width(),img.height(),sha);
        Ok(())
    }

    #[test]
    fn failed_jpeg_with_xmp_cleans_up_temp_files_immediately() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("a.NEF");
        std::fs::write(&src, b"raw").unwrap();
        let mut vals = crate::xmp::Packet::empty().values;
        vals[0] = "Title".into();
        let (mut local, blank) = crate::xmp::preset::Local::load(&src).unwrap();
        local.save(&blank, &vals).unwrap();
        let fields = crate::xmp::delivery::Fields::snapshot(&src)
            .unwrap()
            .unwrap();
        let packet = fields.packet(true).unwrap();
        let image = Rgb16::from_pixel(64, 48, image::Rgb([12000, 24000, 36000]));

        let out_dir = tempfile::tempdir().unwrap();
        let target = out_dir.path().join("cancel.jpg");
        let mut failed = false;
        let err = publish(&target, |file| {
            let sink = Limited {
                file,
                remaining: 64,
                kind: std::io::ErrorKind::StorageFull,
                failed: &mut failed,
            };
            encode(
                sink,
                "jpg",
                image.clone(),
                None,
                Options::default(),
                (None, Some(packet.as_slice())),
                &|_| {},
            )
        })
        .unwrap_err();
        assert!(failed);
        assert!(!target.exists());
        // Temp file must already be cleaned up even while the error value is still held.
        assert_eq!(std::fs::read_dir(out_dir.path()).unwrap().count(), 0);
        drop(err);
    }
}

#[cfg(test)]
#[test]
fn audit_tiff_predictor_is_lossless_for_eight_and_sixteen_bits() {
    let rgb = Rgb16::from_fn(513, 257, |x, y| {
        image::Rgb([
            (x * 67 + y * 31) as u16,
            (x * 79 + y * 47) as u16,
            (x * 17 + y * 173) as u16,
        ])
    });
    for tiff8 in [false, true] {
        let mut encoded = Cursor::new(Vec::new());
        encode(
            &mut encoded,
            "tif",
            rgb.clone(),
            None,
            Options {
                tiff8,
                lzw: true,
                ..Default::default()
            },
            (None, None),
            &|_| {},
        )
        .unwrap();
        let mut tag = tiff::decoder::Decoder::new(Cursor::new(encoded.get_ref())).unwrap();
        assert_eq!(tag.get_tag_unsigned::<u16>(Tag::Predictor).unwrap(), 2);
        let decoded =
            image::load_from_memory_with_format(encoded.get_ref(), image::ImageFormat::Tiff)
                .unwrap();
        let mut legacy = Cursor::new(Vec::new());
        let mut enc = TiffEncoder::new(&mut legacy)
            .unwrap()
            .with_compression(Compression::Lzw);
        if tiff8 {
            let expected = DynamicImage::ImageRgb16(rgb.clone()).into_rgb8();
            assert_eq!(decoded.into_rgb8(), expected);
            enc.write_image::<tiff::encoder::colortype::RGB8>(513, 257, expected.as_raw())
                .unwrap();
        } else {
            assert_eq!(decoded.into_rgb16(), rgb);
            enc.write_image::<RGB16>(513, 257, rgb.as_raw()).unwrap();
        }
        assert!(encoded.get_ref().len() < legacy.get_ref().len());
        println!(
            "TIFF {}-bit gradient: old={} bytes predictor={} bytes",
            if tiff8 { 8 } else { 16 },
            legacy.get_ref().len(),
            encoded.get_ref().len()
        );
    }
}

#[cfg(test)]
#[test]
fn malformed_explicit_xmp_field_list_fails_before_stream_write() {
    let rgb = Rgb16::from_pixel(2, 2, image::Rgb([1234, 2345, 3456]));
    for ext in ["jpg", "tif"] {
        for fields in [
            Vec::new(),
            vec![String::from("metadata")],
            vec![String::new(); crate::xmp::FIELDS.len() + 1],
        ] {
            let mut sink = Cursor::new(Vec::new());
            assert!(
                encode_to(
                    &mut sink,
                    ext,
                    rgb.clone(),
                    None,
                    Options::default(),
                    None,
                    Some(&fields)
                )
                .is_err()
            );
            assert!(sink.get_ref().is_empty());
        }
        let mut sink = Cursor::new(Vec::new());
        let blank = vec![String::new(); crate::xmp::FIELDS.len()];
        encode_to(
            &mut sink,
            ext,
            rgb.clone(),
            None,
            Options::default(),
            None,
            Some(&blank),
        )
        .unwrap();
        assert!(!sink.get_ref().is_empty());
    }
}
