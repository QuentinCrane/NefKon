use crate::{Result, Rgb16};
use image::{DynamicImage, ImageDecoder, ImageReader, metadata::Orientation};
use std::path::Path;

pub struct Reference {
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
        let mut decoder = reader.into_decoder()?;
        let orientation = decoder.orientation()?;
        let icc = decoder.icc_profile()?;
        if decoder.color_type() != image::ColorType::Rgb16 {
            return Err(format!("expected RGB16, found {:?}", decoder.color_type()).into());
        }
        let DynamicImage::ImageRgb16(pixels) = DynamicImage::from_decoder(decoder)? else {
            return Err("decoder changed precision".into());
        };
        Ok(Self {
            pixels,
            icc,
            orientation,
        })
    }

    pub fn summary(&self) -> String {
        format!(
            "RGB16 {}x{} orientation={:?} ICC={} bytes",
            self.pixels.width(),
            self.pixels.height(),
            self.orientation,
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

#[cfg(test)]
mod tests {
    use super::*;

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
