use crate::Result;
use image::{DynamicImage, ImageDecoder, ImageReader};
use rawler::{RawImage, RawImageData, rawsource::RawSource};
use std::path::Path;

// The orientation for a NEF can be in IFD0 even when the decoder
// returns Normal for the sensor IFD. Apply it after the sensor crop.
fn orientation(path: &Path) -> Result<Option<rawler::Orientation>> {
    use rawler::{
        formats::tiff::{GenericTiffReader, reader::TiffReader},
        tags::TiffCommonTag,
    };
    let mut input = std::io::BufReader::new(std::fs::File::open(path)?);
    let tiff = GenericTiffReader::new(&mut input, 0, 0, None, &[])?;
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

pub fn sensor_tags(path: &Path) -> Result<(u32, u32)> {
    use rawler::{
        formats::tiff::{GenericTiffReader, reader::TiffReader},
        tags::TiffCommonTag as Tag,
    };
    let mut input = std::io::BufReader::new(std::fs::File::open(path)?);
    let tiff = GenericTiffReader::new(&mut input, 0, 0, None, &[])?;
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

pub fn is_raw(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("nef") || e.eq_ignore_ascii_case("nrw"))
}

pub fn preview(path: &Path) -> Result<DynamicImage> {
    if is_raw(path) {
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
    let mut decoder = ImageReader::open(path)?
        .with_guessed_format()?
        .into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image)
}

/// The sensor path never falls back to an embedded or neighbouring JPEG.
pub fn sensor(path: &Path) -> Result<RawImage> {
    let mut raw = rawler::decode_file(path)?;
    if let Some(tag) = orientation(path)? {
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
    Ok(raw)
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
