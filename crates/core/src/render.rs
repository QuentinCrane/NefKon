use crate::{Result, Rgb16};
use rawler::{
    RawImage,
    imgop::develop::{Intermediate, ProcessingStep, RawDevelop},
};

/// Floating point, after demosaicing and camera calibration, before display transfer.
pub struct LinearRgb {
    orientation: image::metadata::Orientation,
    width: u32,
    height: u32,
    pixels: Vec<[f32; 3]>,
}

pub fn develop(raw: &RawImage) -> Result<LinearRgb> {
    let mut pipeline = RawDevelop::default();
    pipeline.steps.retain(|s| *s != ProcessingStep::SRgb);
    let Intermediate::ThreeColor(rgb) = pipeline.develop_intermediate(raw)? else {
        return Err("expected a three-channel sensor conversion".into());
    };
    let size = rgb.dim();
    Ok(LinearRgb {
        orientation: image::metadata::Orientation::from_exif(raw.orientation.to_u16() as u8)
            .unwrap_or(image::metadata::Orientation::NoTransforms),
        width: size.w.try_into()?,
        height: size.h.try_into()?,
        pixels: rgb.data,
    })
}

fn srgb(linear: f32) -> u16 {
    let x = linear.clamp(0.0, 1.0);
    let encoded = if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 65535.0).round() as u16
}

impl LinearRgb {
    pub fn preview(&self, long_edge: u32) -> Self {
        let step = self
            .width
            .max(self.height)
            .div_ceil(long_edge.max(1))
            .max(1);
        let width = self.width.div_ceil(step);
        let height = self.height.div_ceil(step);
        let pixels = self
            .pixels
            .chunks(self.width as usize)
            .step_by(step as usize)
            .flat_map(|row| row.iter().step_by(step as usize).copied())
            .collect();
        Self {
            orientation: self.orientation,
            width,
            height,
            pixels,
        }
    }

    pub fn render(&self, ev: f32) -> Result<Rgb16> {
        if !ev.is_finite() || !(-5.0..=5.0).contains(&ev) {
            return Err("exposure outside experimental -5..5 EV range".into());
        }
        let gain = ev.exp2();
        let mut samples = Vec::with_capacity(self.pixels.len() * 3);
        for rgb in &self.pixels {
            if !rgb.iter().all(|v| v.is_finite()) {
                return Err("non-finite linear sample".into());
            }
            samples.extend(rgb.map(|c| srgb(c * gain)));
        }
        let pixels =
            Rgb16::from_raw(self.width, self.height, samples).ok_or("invalid RGB dimensions")?;
        let mut out = image::DynamicImage::ImageRgb16(pixels);
        out.apply_orientation(self.orientation);
        Ok(out.into_rgb16())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gain_precedes_transfer_and_does_not_accumulate() {
        let linear = LinearRgb {
            orientation: image::metadata::Orientation::NoTransforms,
            width: 1,
            height: 1,
            pixels: vec![[0.25, 0.5, 0.0]],
        };
        assert_eq!(linear.render(1.).unwrap().as_raw(), &[48192, 65535, 0]);
        assert_eq!(linear.render(0.).unwrap().as_raw(), &[35199, 48192, 0]);
        assert!(linear.render(f32::NAN).is_err());
    }

    #[test]
    fn portrait_matches_preview_and_export() {
        let linear = LinearRgb {
            orientation: image::metadata::Orientation::Rotate270,
            width: 2,
            height: 1,
            pixels: vec![[1., 0., 0.], [0., 1., 0.]],
        };
        let full = linear.render(0.).unwrap();
        assert_eq!(full.dimensions(), (1, 2));
        assert_eq!(full[(0, 0)].0, [0, 65535, 0]);
        assert_eq!(linear.preview(2048).render(0.).unwrap(), full);
    }
}
