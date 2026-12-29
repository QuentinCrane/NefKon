//! Use rawler's individual stages for three-channel Bayer files with a D65
//! matrix. Keep the reference developer for other sensors and illuminants.
use super::{LinearRgb, develop};
use crate::Result;
use rawler::{
    RawImage, RawImageData,
    imgop::{
        Point, Rect,
        matrix::{multiply, multiply_row1, normalize, pseudo_inverse},
        raw::clip_euclidean_norm_avg,
        sensor::{Demosaic, SensorType, bayer::ppg::PPGDemosaic},
        xyz::{Illuminant, SRGB_TO_XYZ_D65},
    },
    pixarray::PixF32,
    rawimage::RawPhotometricInterpretation,
};
use rayon::prelude::*;

fn camera_matrix(raw: &RawImage) -> Option<[[f32; 3]; 3]> {
    let RawPhotometricInterpretation::Cfa(cfa) = &raw.photometric else {
        return None;
    };
    if raw.cpp != 1
        || raw.fuji_rotation_width.is_some()
        || cfa.sensor != SensorType::Bayer
        || !cfa.cfa.is_rgb()
        || !raw.wb_coeffs[..3].iter().all(|v| v.is_finite())
    {
        return None;
    }
    let matrix = raw.color_matrix.get(&Illuminant::D65)?;
    let rows: &[[f32; 3]; 3] = matrix.as_chunks::<3>().0.try_into().ok()?;
    (matrix.len() == 9).then(|| pseudo_inverse(normalize(multiply(rows, &SRGB_TO_XYZ_D65))))
}

fn contains(outer: Rect, inner: Rect) -> bool {
    let fits = |start: usize, size: usize, offset: usize, len: usize| {
        len > 0 && len <= size && offset >= start && offset - start <= size - len
    };
    fits(outer.p.x, outer.d.w, inner.p.x, inner.d.w)
        && fits(outer.p.y, outer.d.h, inner.p.y, inner.d.h)
}

/// Also return the effective raster before preview downsampling and EXIF orientation.
pub(crate) fn develop_owned(mut raw: RawImage, edge: Option<u32>) -> Result<(LinearRgb, [u32; 2])> {
    let Some(matrix) = camera_matrix(&raw) else {
        let rgb = develop(&raw)?;
        let dimensions = [rgb.width, rgb.height];
        let output = match edge {
            Some(n) => rgb.preview(n),
            None => rgb,
        };
        return Ok((output, dimensions));
    };
    let sensor = Rect::new(Point::new(0, 0), raw.dim());
    let active = raw.active_area.unwrap_or(sensor);
    let crop = raw.crop_area.unwrap_or(active);
    if !contains(sensor, active) || !contains(active, crop) {
        return Err("invalid active area or RAW crop".into());
    }
    let crop = crop.adapt(&active);
    raw.apply_scaling()?;
    let RawImageData::Float(data) = raw.data else {
        return Err("expected scaled RAW".into());
    };
    let RawPhotometricInterpretation::Cfa(cfa) = &raw.photometric else {
        unreachable!()
    };
    // Transfer ownership of the scaled sensor. The PPG stencil still sees
    // the full active area, including the margins outside the final crop.
    let sensor = PixF32::new_with(data, raw.width, raw.height);
    let mut pixels = PPGDemosaic::new()
        .demosaic(&sensor, &cfa.cfa, &cfa.colors, active)
        .data;
    drop(sensor);
    let (w, h) = (crop.d.w, crop.d.h);
    let step = edge.map_or(1, |n| w.max(h).div_ceil(n.max(1) as usize));
    let width = w.div_ceil(step);
    let height = h.div_ceil(step);
    let row_start = |row: usize| (crop.p.y + row * step) * active.d.w + crop.p.x;
    let wb = raw.wb_coeffs;
    let calibrate = |p: [f32; 3]| {
        let balanced = std::array::from_fn(|i| p[i] * wb[i]);
        clip_euclidean_norm_avg(&multiply_row1(&matrix, &balanced))
    };
    if step == 1 {
        // Move rows towards the start, never over unread pixels. This saves
        // two full RGB32F allocations for calibration and the default crop.
        if crop.d != active.d {
            for y in 0..h {
                let start = row_start(y);
                pixels.copy_within(start..start + w, y * w);
            }
            pixels.truncate(w * h);
        }
        pixels.par_iter_mut().for_each(|p| *p = calibrate(*p));
    } else {
        // Pointwise calibration commutes with subsampling. Allocate only
        // the final preview so the viewer can release the large allocation.
        let mut small = vec![[0.; 3]; width * height];
        small
            .par_chunks_mut(width)
            .enumerate()
            .for_each(|(y, row)| {
                let start = row_start(y);
                for (dst, src) in row
                    .iter_mut()
                    .zip(pixels[start..start + w].iter().step_by(step))
                {
                    *dst = calibrate(*src);
                }
            });
        pixels = small;
    }
    let output = LinearRgb {
        orientation: image::metadata::Orientation::from_exif(raw.orientation.to_u16() as u8)
            .unwrap_or(image::metadata::Orientation::NoTransforms),
        width: width.try_into()?,
        height: height.try_into()?,
        pixels,
    };
    Ok((output, [w.try_into()?, h.try_into()?]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_area_guards_against_wrapping_and_empty_rectangles() {
        use rawler::imgop::Dim2;
        let rect = |x, w| Rect::new(Point::new(x, 7), Dim2::new(w, 20));
        let area = rect(4, 100);
        assert!(contains(area, area) && contains(area, rect(5, 99)));
        for invalid in [rect(3, 10), rect(5, 100), rect(4, 0), rect(usize::MAX, 4)] {
            assert!(!contains(area, invalid));
        }
    }

    #[test]
    #[ignore = "requires local Nikon RAW samples"]
    fn matches_reference_developer() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
        let mut count = 0;
        for file in std::fs::read_dir(root).unwrap() {
            let path = file.unwrap().path();
            if !crate::decode::is_raw(&path) {
                continue;
            }
            let raw = crate::decode::sensor(&path).unwrap();
            if camera_matrix(&raw).is_none() {
                continue;
            }
            count += 1;
            let original = develop(&raw).unwrap();
            for edge in [Some(2048), None] {
                let (got, dimensions) = develop_owned(raw.clone(), edge).unwrap();
                assert_eq!(dimensions, [original.width, original.height]);
                let small = edge.map(|n| original.preview(n));
                let want = small.as_ref().unwrap_or(&original);
                assert_eq!(
                    (got.width, got.height, got.orientation),
                    (want.width, want.height, want.orientation)
                );
                assert_eq!(got.pixels.len(), want.pixels.len());
                let diff = got
                    .pixels
                    .iter()
                    .zip(&want.pixels)
                    .position(|(a, b)| a != b);
                assert_eq!(diff, None, "{path:?} {edge:?}");
            }
        }
        println!("Compared full and preview pixels for {count} RAW files");
        assert!(count > 0);
    }
}
