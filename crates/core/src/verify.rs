use crate::{Result, Rgb16};
use image::{DynamicImage, ImageDecoder, ImageReader, metadata::Orientation};
use std::path::Path;

// Do not size the metadata budget from pixel dimensions. On small images the
// image decoder can silently return None for an ICC larger than that allowance.
pub(crate) fn tiff_bytes(
    mut ifd: tiff::decoder::IfdDecoder<'_>,
    tag: tiff::tags::Tag,
    limit: usize,
) -> Result<Option<Vec<u8>>> {
    use tiff::tags::Type;
    let Some(entry) = ifd.find_entry(tag) else {
        return Ok(None);
    };
    let size = usize::try_from(entry.count())?;
    if size == 0 || size > limit || !matches!(entry.field_type(), Type::BYTE | Type::UNDEFINED) {
        return Err(format!("invalid TIFF {tag:?} type or length: {size}").into());
    }
    let mut bytes = vec![0; size];
    if ifd.find_tag_bytes(tag, &mut bytes, 0)? != Some(size) {
        return Err("truncated TIFF metadata".into());
    }
    Ok(Some(bytes))
}

pub struct Reference {
    pub compression: u16,
    pub pixels: Rgb16,
    pub icc: Option<Vec<u8>>,
    pub orientation: Orientation,
}

impl Reference {
    pub fn open(path: &Path) -> Result<Self> {
        let reader = ImageReader::open(path)?.with_guessed_format()?;
        if reader.format() != Some(image::ImageFormat::Tiff) {
            return Err("reference must be TIFF".into());
        }
        use tiff::{decoder::Decoder, tags::Tag};
        let mut tags = Decoder::new(std::io::BufReader::new(std::fs::File::open(path)?))?;
        if tags.get_tag_u16_vec(Tag::BitsPerSample)? != [16, 16, 16]
            || tags.get_tag_u32(Tag::PhotometricInterpretation)? != 2
            || tags.get_tag_u32(Tag::SamplesPerPixel)? != 3
        {
            return Err("expected 3-channel 16-bit RGB TIFF tags".into());
        }
        let compression = tags
            .find_tag_unsigned::<u16>(Tag::Compression)?
            .unwrap_or(1);
        let mut decoder = reader.into_decoder()?;
        let orientation = decoder.orientation()?;
        let icc = tiff_bytes(tags.image_ifd(), Tag::IccProfile, 16 * 1024 * 1024)?;
        if decoder.color_type() != image::ColorType::Rgb16 {
            return Err(format!("expected RGB16, found {:?}", decoder.color_type()).into());
        }
        let DynamicImage::ImageRgb16(pixels) = DynamicImage::from_decoder(decoder)? else {
            return Err("decoder changed precision".into());
        };
        Ok(Self {
            compression,
            pixels,
            icc,
            orientation,
        })
    }

    pub fn summary(&self) -> String {
        format!(
            "RGB16 {}x{} orientation={:?} compression={} ICC={} bytes",
            self.pixels.width(),
            self.pixels.height(),
            self.orientation,
            self.compression,
            self.icc.as_ref().map_or(0, Vec::len)
        )
    }
}

#[derive(Debug, PartialEq)]
pub struct Mismatch {
    pub x: u32,
    pub y: u32,
    pub expected: [u16; 3],
    pub actual: [u16; 3],
}

#[derive(Default, Debug)]
pub struct Difference {
    pub changed_pixels: u64,
    pub max_delta: u16,
    pub first: Option<Mismatch>,
}

pub fn compare(expected: &Rgb16, actual: &Rgb16) -> Result<Difference> {
    if expected.dimensions() != actual.dimensions() || expected.is_empty() {
        return Err("dimensions differ or image is empty".into());
    }
    let mut diff = Difference::default();
    for ((x, y, a), b) in expected.enumerate_pixels().zip(actual.pixels()) {
        if a != b {
            diff.changed_pixels += 1;
            diff.first.get_or_insert(Mismatch {
                x,
                y,
                expected: a.0,
                actual: b.0,
            });
            for (u, v) in a.0.into_iter().zip(b.0) {
                diff.max_delta = diff.max_delta.max(u.abs_diff(v));
            }
        }
    }
    Ok(diff)
}

/// Encoded RGB sample diagnostics only (not colorimetric/perceptual uncertainty).
#[derive(Debug)]
pub struct Statistics {
    pub pixels: u64,
    pub channels: [ChannelError; 3],
    pub pixel_max_p50: u16,
    pub pixel_max_p95: u16,
    pub pixel_max_p99: u16,
}
#[derive(Debug, Default, Copy, Clone)]
pub struct ChannelError {
    pub mean_signed: f64,
    pub mae: f64,
    pub rmse: f64,
    pub equal_samples: u64,
}
pub fn statistics(expected: &Rgb16, actual: &Rgb16) -> Result<Statistics> {
    if expected.dimensions() != actual.dimensions() || expected.is_empty() {
        return Err("dimensions differ or image is empty".into());
    }
    let mut sums = [0i64; 3];
    let mut abs = [0u64; 3];
    let mut sq = [0f64; 3];
    let mut equal = [0u64; 3];
    let mut bins = vec![0u64; 65536];
    let n = u64::from(expected.width()) * u64::from(expected.height());
    for (a, b) in expected.pixels().zip(actual.pixels()) {
        let mut max = 0usize;
        for c in 0..3 {
            let d = i64::from(b[c]) - i64::from(a[c]);
            let dabs = d.unsigned_abs();
            sums[c] += d;
            abs[c] += dabs;
            sq[c] += (d as f64) * (d as f64);
            equal[c] += u64::from(d == 0);
            max = max.max(dabs as usize);
        }
        bins[max] += 1;
    }
    let pct = |q: f64| {
        let target = (n as f64 * q).ceil() as u64;
        let mut sum = 0;
        for (i, v) in bins.iter().enumerate() {
            sum += v;
            if sum >= target {
                return i as u16;
            }
        }
        u16::MAX
    };
    Ok(Statistics {
        pixels: n,
        channels: std::array::from_fn(|c| ChannelError {
            mean_signed: sums[c] as f64 / n as f64,
            mae: abs[c] as f64 / n as f64,
            rmse: (sq[c] / n as f64).sqrt(),
            equal_samples: equal[c],
        }),
        pixel_max_p50: pct(0.5),
        pixel_max_p95: pct(0.95),
        pixel_max_p99: pct(0.99),
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statistics_sign_and_quantiles() {
        let a = Rgb16::from_pixel(2, 1, image::Rgb([10, 20, 30]));
        let mut b = a.clone();
        b[(1, 0)] = image::Rgb([6, 22, 30]);
        let s = statistics(&a, &b).unwrap();
        assert_eq!(s.channels[0].mean_signed, -2.);
        assert_eq!(s.channels[0].mae, 2.);
        assert_eq!(s.channels[0].rmse, 8f64.sqrt());
        assert_eq!(s.channels[2].equal_samples, 2);
        assert_eq!(s.pixel_max_p50, 0);
        assert_eq!(s.pixel_max_p95, 4);
    }
    #[test]
    fn detects_low_bit_in_final_channel() {
        let a = Rgb16::from_pixel(3, 2, image::Rgb([0, 1, 65535]));
        let mut b = a.clone();
        assert_eq!(compare(&a, &b).unwrap().changed_pixels, 0);
        b[(2, 1)].0[2] -= 1;
        let d = compare(&a, &b).unwrap();
        assert_eq!((d.changed_pixels, d.max_delta), (1, 1));
        assert_eq!(
            d.first,
            Some(Mismatch {
                x: 2,
                y: 1,
                expected: [0, 1, 65535],
                actual: [0, 1, 65534]
            })
        );
        assert!(compare(&a, &Rgb16::new(2, 3)).is_err());
    }

    #[test]
    fn counts_pixels_not_channels() {
        let d = compare(
            &Rgb16::new(1, 1),
            &Rgb16::from_pixel(1, 1, image::Rgb([1, 65535, 3])),
        )
        .unwrap();
        assert_eq!((d.changed_pixels, d.max_delta), (1, 65535));
    }
}
