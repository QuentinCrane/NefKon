mod nef;
use crate::Result;
use image::{DynamicImage, ImageDecoder, ImageReader};
use rawler::{RawImage, RawImageData, rawsource::RawSource};
use std::path::Path;

/// A content key for operations that must also detect same-size replacements.
pub(crate) fn file_digest(path: &Path) -> Result<String> {
    file_digest_controlled(path, &|| false)
}
pub(crate) fn file_digest_controlled(path: &Path, cancelled: &dyn Fn() -> bool) -> Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut input = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0; 128 * 1024];
    loop {
        if cancelled() {
            return Err("file verification cancelled".into());
        }
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}

fn tiff_orientation(
    tiff: &rawler::formats::tiff::GenericTiffReader,
) -> Result<Option<rawler::Orientation>> {
    use rawler::{formats::tiff::reader::TiffReader, tags::TiffCommonTag};
    let Some(tag) = tiff.root_ifd().get_entry(TiffCommonTag::Orientation) else {
        return Ok(None);
    };
    let value = tag
        .get_u32(0)
        .map_err(|_| "invalid orientation")?
        .ok_or("empty orientation")?;
    if !(1..=8).contains(&value) {
        return Err("invalid orientation code".into());
    }
    Ok(Some(rawler::Orientation::from_u16(value as u16)))
}

fn tiff_sensor_tags(tiff: &rawler::formats::tiff::GenericTiffReader) -> Result<(u32, u32)> {
    use rawler::{formats::tiff::reader::TiffReader, tags::TiffCommonTag as Tag};
    let sensor = tiff
        .find_first_ifd_with_tag(Tag::CFAPattern)
        .or_else(|| tiff.find_ifd_with_new_subfile_type(0))
        .ok_or("no RAW IFD")?;
    let tag = |id: Tag| -> Result<u32> {
        sensor
            .get_entry(id)
            .ok_or("missing RAW tag")?
            .get_u32(0)
            .map_err(|_| "invalid tag type")?
            .ok_or_else(|| "empty RAW tag".into())
    };
    Ok((tag(Tag::BitsPerSample)?, tag(Tag::Compression)?))
}

// The orientation for a NEF can be in IFD0 even when the decoder
// returns Normal for the sensor IFD. Apply it after the sensor crop.
fn orientation(path: &Path) -> Result<Option<rawler::Orientation>> {
    use rawler::formats::tiff::GenericTiffReader;
    let mut input = std::io::BufReader::new(std::fs::File::open(path)?);
    let tiff = GenericTiffReader::new(&mut input, 0, 0, None, &[])?;
    tiff_orientation(&tiff)
}

pub fn exif_orientation(path: &Path) -> Result<image::metadata::Orientation> {
    Ok(orientation(path)?
        .and_then(|o| image::metadata::Orientation::from_exif(o.to_u16() as u8))
        .unwrap_or(image::metadata::Orientation::NoTransforms))
}

pub fn sensor_tags(path: &Path) -> Result<(u32, u32)> {
    use rawler::formats::tiff::GenericTiffReader;
    let mut input = std::io::BufReader::new(std::fs::File::open(path)?);
    let tiff = GenericTiffReader::new(&mut input, 0, 0, None, &[])?;
    tiff_sensor_tags(&tiff)
}

pub fn is_raw(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("nef") || e.eq_ignore_ascii_case("nrw"))
}

/// Gallery only: many NEFs have a tiny uncompressed RGB image in IFD0.
/// Never use this for editing, inspection at 100%, or export.
fn small_raw_thumbnail(path: &Path) -> Result<DynamicImage> {
    small_raw_thumbnail_from(std::io::BufReader::new(std::fs::File::open(path)?))
}

/// Decode IFD0 directly from a seekable card reader without mapping the original.
pub fn small_raw_thumbnail_from(input: impl std::io::Read + std::io::Seek) -> Result<DynamicImage> {
    use tiff::{
        ColorType,
        decoder::{Decoder, DecodingResult},
        tags::Tag,
    };
    let mut d = Decoder::new(input)?;
    let (w, h) = d.dimensions()?;
    if !(96..=512).contains(&w)
        || !(64..=512).contains(&h)
        || d.get_tag_unsigned::<u32>(Tag::NewSubfileType)? != 1
        || d.get_tag_unsigned::<u16>(Tag::Compression)? != 1
        || d.colortype()? != ColorType::RGB(8)
    {
        return Err("no small RGB thumbnail".into());
    }
    let orientation =
        image::metadata::Orientation::from_exif(d.get_tag_unsigned(Tag::Orientation)?)
            .ok_or("invalid thumbnail orientation")?;
    let DecodingResult::U8(data) = d.read_image()? else {
        return Err("unsupported thumbnail samples".into());
    };
    let mut rgb = image::RgbImage::from_raw(w, h, data).ok_or("invalid thumbnail length")?;
    // The common 160x120 Nikon container pads its 3:2 picture with black rows.
    if (w, h) == (160, 120) {
        let pad = 7 * 160 * 3;
        let bytes = rgb.as_raw();
        if bytes[..pad]
            .iter()
            .chain(&bytes[bytes.len() - pad..])
            .all(|&b| b == 0)
        {
            rgb = image::imageops::crop_imm(&rgb, 0, 7, 160, 106).to_image();
        }
    }
    let mut img = DynamicImage::ImageRgb8(rgb);
    img.apply_orientation(orientation);
    Ok(img)
}

// EXIF is a 1..=8 enum. A malformed Long tag such as 258 must not wrap
// to valid orientation 2 just because the image API accepts a u8.
fn embedded_orientation(value: u32) -> Option<image::metadata::Orientation> {
    image::metadata::Orientation::from_exif(u8::try_from(value).ok()?)
}

#[test]
fn embedded_orientation_never_truncates_invalid_long_tags() {
    for value in 1..=8 {
        assert!(embedded_orientation(value).is_some());
    }
    for value in [0, 9, 255, 256, 257, 258, 264, u32::MAX] {
        assert!(embedded_orientation(value).is_none());
    }
}

/// Select the small or large embedded JPEG without reading the sensor strip.
pub fn embedded_preview(
    mut input: impl std::io::Read + std::io::Seek,
    large: bool,
) -> Result<DynamicImage> {
    use rawler::{
        formats::tiff::{GenericTiffReader, reader::TiffReader},
        tags::{ExifTag, TiffCommonTag},
    };
    let tiff = GenericTiffReader::new(&mut input, 0, 0, None, &[])?;
    let orientation = tiff
        .root_ifd()
        .get_entry(TiffCommonTag::Orientation)
        .and_then(|v| v.get_u32(0).ok().flatten())
        .and_then(embedded_orientation);
    let mut streams = tiff
        .find_ifds_with_filter(|i| i.get_new_sub_file_type() == Some(1))
        .into_iter()
        .filter_map(|i| {
            let entry = |tag| i.get_entry(tag)?.get_u32(0).ok().flatten();
            Some((
                entry(ExifTag::JPEGInterchangeFormatLength)?,
                entry(ExifTag::JPEGInterchangeFormat)?,
            ))
        })
        .filter(|(len, _)| (1..=32 * 1024 * 1024).contains(len))
        .collect::<Vec<_>>();
    streams.sort_unstable();
    let &(len, offset) = if large {
        streams.last()
    } else {
        streams.first()
    }
    .ok_or("no JPEG preview")?;
    input.seek(std::io::SeekFrom::Start(offset.into()))?;
    let mut bytes = vec![0; len as usize];
    input.read_exact(&mut bytes)?;
    let mut reader =
        ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12000);
    limits.max_image_height = Some(12000);
    limits.max_alloc = Some(192 * 1024 * 1024);
    reader.limits(limits);
    let mut img = reader.decode()?;
    if let Some(transform) = orientation {
        img.apply_orientation(transform);
    }
    Ok(img)
}

pub fn thumbnail(path: &Path) -> Result<DynamicImage> {
    if is_raw(path)
        && let Ok(img) = small_raw_thumbnail(path)
    {
        if img.width() <= 200 && img.height() <= 140 {
            return Ok(img);
        }
        return Ok(img.thumbnail(200, 140));
    }
    Ok(preview(path)?.thumbnail(200, 140))
}

pub fn preview(path: &Path) -> Result<DynamicImage> {
    if is_raw(path) {
        // Surface NotFound / PermissionDenied / empty files cleanly before rawler wraps I/O errors.
        let file = std::fs::File::open(path)?;
        if file.metadata()?.len() == 0 {
            return Err("empty RAW file".into());
        }
        let source = RawSource::new(path)?;
        let decoder = rawler::get_decoder(&source)?;
        let mut img = decoder
            .preview_image(&source, &Default::default())?
            .ok_or("no embedded preview")?;
        if let Some(tag) = orientation(path)?
            && let Some(transform) = image::metadata::Orientation::from_exif(tag.to_u16() as u8)
        {
            img.apply_orientation(transform);
        }
        return Ok(img);
    }
    Ok(raster(path, None)?.0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RasterColor {
    Untagged,
    Converted,
    Unsupported,
    Original,
}

/// Read the ICC and pixels from the same open file. Only pass a destination
/// here for an unedited, unscaled export. Preview and editing use sRGB.
pub fn raster(path: &Path, unchanged_target: Option<&[u8]>) -> Result<(DynamicImage, RasterColor)> {
    use std::io::{BufReader, Seek};
    let mut file = BufReader::new(std::fs::File::open(path)?);
    let format = ImageReader::new(&mut file)
        .with_guessed_format()?
        .format()
        .ok_or("未知图片格式")?;
    // The image decoder may omit ICC on a tiny TIFF. Read that tag with a
    // separate size limit, without reopening the path.
    let tiff = if format == image::ImageFormat::Tiff {
        let mut tags = tiff::decoder::Decoder::new(&mut file)?;
        let icc = crate::verify::tiff_bytes(
            tags.image_ifd(),
            tiff::tags::Tag::IccProfile,
            crate::color::LIMIT,
        );
        file.rewind()?;
        Some(icc)
    } else {
        None
    };
    let mut decoder = ImageReader::with_format(file, format).into_decoder()?;
    // Unlike ImageReader::decode, DynamicImage::from_decoder does not reserve
    // its output allocation against image's default memory budget. Do the
    // same reservation explicitly before reading any full-frame pixel buffer.
    let mut limits = image::Limits::default();
    limits.reserve(decoder.total_bytes())?;
    decoder.set_limits(limits)?;
    let orientation = decoder.orientation()?;
    let embedded = tiff.unwrap_or_else(|| decoder.icc_profile().map_err(Into::into));
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    let profile = match embedded {
        Ok(Some(icc)) => icc,
        Ok(None) => return Ok((image, RasterColor::Untagged)),
        Err(_) => return Ok((image, RasterColor::Unsupported)),
    };
    if !profile.is_empty() && unchanged_target == Some(profile.as_slice()) {
        return Ok((image, RasterColor::Original));
    }
    let (image, converted) = crate::color::working_image(image, &profile)?;
    Ok((
        image,
        if converted {
            RasterColor::Converted
        } else {
            RasterColor::Unsupported
        },
    ))
}

/// The sensor path never falls back to an embedded or neighbouring JPEG.
pub fn sensor(path: &Path) -> Result<RawImage> {
    Ok(sensor_with_bits(path)?.0)
}

/// Decode sensor pixels and return sensor bit depth from a single open file.
pub(crate) fn sensor_with_bits(path: &Path) -> Result<(RawImage, Option<u32>)> {
    use rawler::formats::tiff::GenericTiffReader;
    // Surface OS-level offline/permission/empty errors directly instead of wrapping
    // them inside rawler's "possibly corrupt image" message or EINVAL mmap failures.
    let file = std::fs::File::open(path)?;
    if file.metadata()?.len() == 0 {
        return Err("empty RAW file".into());
    }
    let source = RawSource::new(path)?;
    let tiff = GenericTiffReader::new(&mut source.reader(), 0, 0, None, &[]).ok();
    let bits = tiff
        .as_ref()
        .and_then(|t| tiff_sensor_tags(t).ok())
        .map(|(b, _)| b);
    let mut raw = if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("nef"))
        && let Some(t) = tiff.as_ref()
        && let Some(decoded) = nef::try_decode(&source, t)?
    {
        decoded
    } else {
        rawler::decode(&source, &Default::default())?
    };
    if let Some(t) = tiff.as_ref()
        && let Some(tag) = tiff_orientation(t)?
    {
        raw.orientation = tag;
    } else if tiff.is_none()
        && let Some(tag) = orientation(path)?
    {
        raw.orientation = tag;
    }
    let expected = raw
        .width
        .checked_mul(raw.height)
        .and_then(|n| n.checked_mul(raw.cpp));
    let len = match &raw.data {
        RawImageData::Integer(v) => v.len(),
        RawImageData::Float(v) => v.len(),
    };
    if expected != Some(len) || len == 0 {
        return Err("invalid sensor dimensions".into());
    }
    Ok((raw, bits))
}

/// Pipelined decode + sparse-preview development for compressed NEFs without
/// allocating a full sensor buffer. Returns `Ok(None)` when fallback is needed.
pub(crate) fn prepare_preview(
    path: &Path,
    edge: u32,
) -> Result<Option<(crate::render::LinearRgb, String, [u32; 2])>> {
    use rawler::formats::tiff::GenericTiffReader;
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("nef"))
    {
        return Ok(None);
    }
    let file = std::fs::File::open(path)?;
    if file.metadata()?.len() == 0 {
        return Err("empty RAW file".into());
    }
    let source = RawSource::new(path)?;
    let Ok(tiff) = GenericTiffReader::new(&mut source.reader(), 0, 0, None, &[]) else {
        return Ok(None);
    };
    let orient = tiff_orientation(&tiff)?;
    nef::try_prepare_preview(&source, &tiff, orient, edge)
}

pub fn describe(raw: &RawImage) -> String {
    let samples = match &raw.data {
        RawImageData::Integer(v) => format!(
            "{} u16 [{},{}]",
            v.len(),
            v.iter().min().unwrap_or(&0),
            v.iter().max().unwrap_or(&0)
        ),
        RawImageData::Float(v) => format!("{} f32", v.len()),
    };
    format!(
        "sensor={} {}x{} cpp={} buffer_bits={} samples={} orientation={:?} black={:?} white={:?} wb={:?} active={:?} crop={:?}",
        raw.model,
        raw.width,
        raw.height,
        raw.cpp,
        raw.bps,
        samples,
        raw.orientation,
        raw.blacklevel.as_vec(),
        raw.whitelevel.0,
        raw.wb_coeffs,
        raw.active_area,
        raw.crop_area
    )
}

#[test]
#[ignore = "requires local Z30 samples"]
fn nikon_gallery_thumbnail_is_small_and_oriented() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
    for (name, expected) in [("DSC_4301.NEF", (160, 106)), ("DSC_4345.NEF", (106, 160))] {
        let path = root.join(name);
        let img = small_raw_thumbnail(&path).unwrap();
        assert_eq!((img.width(), img.height()), expected);
        let small = thumbnail(&path).unwrap();
        assert!(small.width() <= 200 && small.height() <= 140);
        assert_eq!(small.width() < small.height(), expected.0 < expected.1);
    }
}

/// Fetch the largest reduced-resolution JPEG without asking a system decoder
/// to interpret the RAW. Only used while the actual development is pending.
#[cfg(target_os = "macos")]
pub fn embedded_jpeg(path: &Path) -> Option<(Vec<u8>, image::metadata::Orientation)> {
    use rawler::{
        formats::tiff::{GenericTiffReader, reader::TiffReader},
        tags::{ExifTag, TiffCommonTag},
    };
    use std::io::{Read, Seek, SeekFrom};
    let mut input = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let tiff = GenericTiffReader::new(&mut input, 0, 0, None, &[]).ok()?;
    let tag = tiff
        .root_ifd()
        .get_entry(TiffCommonTag::Orientation)?
        .get_u32(0)
        .ok()??;
    let orientation = image::metadata::Orientation::from_exif(tag.try_into().ok()?)?;
    let (len, offset) = tiff
        .find_ifds_with_filter(|dir| dir.get_new_sub_file_type() == Some(1))
        .into_iter()
        .filter_map(|dir| {
            let read = |key| dir.get_entry(key)?.get_u32(0).ok().flatten();
            Some((
                read(ExifTag::JPEGInterchangeFormatLength)?,
                read(ExifTag::JPEGInterchangeFormat)?,
            ))
        })
        .max()?;
    if !(3..=64 * 1024 * 1024).contains(&len)
        || u64::from(offset) + u64::from(len) > input.get_ref().metadata().ok()?.len()
    {
        return None;
    }
    input.seek(SeekFrom::Start(offset.into())).ok()?;
    let mut bytes = vec![0; len as usize];
    input.read_exact(&mut bytes).ok()?;
    Some((bytes, orientation))
}

#[cfg(test)]
#[test]
fn raster_rejects_oversized_header_before_allocating_output() -> Result<()> {
    use image::ImageEncoder;
    let dir = tempfile::tempdir()?;
    let normal = dir.path().join("normal.png");
    let malformed = dir.path().join("oversized.png");
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes).write_image(
        &[13, 42, 199],
        1,
        1,
        image::ExtendedColorType::Rgb8,
    )?;
    std::fs::write(&normal, &bytes)?;
    let (ordinary, _) = raster(&normal, None)?;
    assert_eq!(ordinary.to_rgb8().as_raw(), &[13, 42, 199]);
    assert_eq!(&bytes[12..16], b"IHDR");
    bytes[16..20].copy_from_slice(&20000u32.to_be_bytes());
    bytes[20..24].copy_from_slice(&20000u32.to_be_bytes());
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = u32::MAX;
        for b in bytes {
            crc ^= u32::from(*b);
            for _ in 0..8 {
                crc = (crc >> 1) ^ if crc & 1 != 0 { 0xedb88320 } else { 0 };
            }
        }
        !crc
    }
    let crc = crc32(&bytes[12..29]);
    bytes[29..33].copy_from_slice(&crc.to_be_bytes());
    std::fs::write(&malformed, &bytes)?;
    // 20,000x20,000 RGB8 would allocate 1.2 GB; default reader budget is 512 MiB.
    // Read metadata-only here as an extra assurance the encoded header is valid.
    let decoder = ImageReader::open(&malformed)?
        .with_guessed_format()?
        .into_decoder()?;
    assert_eq!(decoder.dimensions(), (20000, 20000));
    assert_eq!(decoder.total_bytes(), 1_200_000_000);
    let error =
        raster(&malformed, None).expect_err("oversized raster must be rejected before allocation");
    assert!(
        matches!(
            error.downcast_ref::<image::ImageError>(),
            Some(image::ImageError::Limits(_))
        ),
        "{error}"
    );
    Ok(())
}
