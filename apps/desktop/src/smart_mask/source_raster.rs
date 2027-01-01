//! Exact native-precision box reduction for large sRGB mask input photos.
//! Keep the ordinary image crate path for upsampling, unusual metadata and
//! unsupported pixel layouts. These bytes are model input, not a display approximation.
//! RGB8 must round at its native precision; RGB16 rounds before quantizing.
use image::{DynamicImage, RgbImage};
use nefkon_core::render::RasterBoxPlan;
use rayon::prelude::*;

pub(super) fn downsample(
    source: &DynamicImage,
    edge: u32,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<RgbImage> {
    let [sw, sh] = [source.width() as usize, source.height() as usize];
    if edge == 0
        || sw.min(sh) == 0
        || sw.max(sh) <= edge as usize
        || source.color_space() != image::metadata::Cicp::SRGB
        || cancelled()
    {
        return None;
    }
    let scale = f64::from(edge) / sw.max(sh) as f64;
    let [dw, dh] = [sw, sh].map(|n| (n as f64 * scale).round().max(1.) as usize);
    let plan = RasterBoxPlan::new([sw, sh], 0, [0, 0, sw, sh], [dw, dh])?;
    let pixels = match source {
        DynamicImage::ImageRgb8(rgb) => sample(
            rgb.as_raw(),
            [sw, sh],
            [dw, dh],
            plan,
            |v| v as u8,
            cancelled,
        )?,
        DynamicImage::ImageRgb16(rgb) => sample(
            rgb.as_raw(),
            [sw, sh],
            [dw, dh],
            plan,
            |v| ((v + 128) / 257) as u8,
            cancelled,
        )?,
        _ => return None,
    };
    RgbImage::from_raw(dw as u32, dh as u32, pixels)
}

fn sample<T: Copy + Into<u32> + Sync>(
    src: &[T],
    [sw, sh]: [usize; 2],
    [dw, dh]: [usize; 2],
    plan: RasterBoxPlan,
    quantize: impl Fn(u32) -> u8 + Sync,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<Vec<u8>> {
    if src.len() != sw.checked_mul(sh)?.checked_mul(3)? {
        return None;
    }
    let mut out = vec![0u8; dw.checked_mul(dh)?.checked_mul(3)?];
    out.par_chunks_mut(dw * 3)
        .zip(plan.rows)
        .try_for_each(|(row, y)| {
            if cancelled() {
                return Err(());
            }
            for (px, x) in row.as_chunks_mut::<3>().0.iter_mut().zip(&plan.columns) {
                let n = (x.len() * y.len()) as u32;
                let mut sum = [n / 2; 3];
                for sy in y.clone() {
                    let start = 3 * (sw * sy + x.start);
                    for p in src[start..start + 3 * x.len()].as_chunks::<3>().0 {
                        sum[0] += p[0].into();
                        sum[1] += p[1].into();
                        sum[2] += p[2].into();
                    }
                }
                *px = sum.map(|v| quantize(v / n));
            }
            Ok(())
        })
        .ok()?;
    if cancelled() {
        return None;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn exact_model_frame_native_precision() {
        for (w, h, edge) in [
            (556, 371, 76),
            (371, 556, 76),
            (513, 511, 137),
            (12, 1025, 53),
            (1025, 1, 700),
            (202, 201, 200),
        ] {
            let rgb8 = image::RgbImage::from_fn(w, h, |x, y| {
                image::Rgb([
                    (x * 17 + y * 3) as u8,
                    (x * 11 + y * 29) as u8,
                    (x * 2 + y * 67) as u8,
                ])
            });
            let rgb16 = image::ImageBuffer::from_fn(w, h, |x, y| {
                let v = (x * 701 + y * 173) as u16;
                image::Rgb([v, !v, v.rotate_left(7)])
            });
            for src in [
                DynamicImage::ImageRgb8(rgb8),
                DynamicImage::ImageRgb16(rgb16),
            ] {
                let expected = src.thumbnail(edge, edge).into_rgb8();
                let got = downsample(&src, edge, &|| false).unwrap();
                assert_eq!(expected, got);
            }
        }
    }

    #[test]
    fn unsupported_input_falls_back_and_cancellation_stops() {
        let small = DynamicImage::new_rgb8(50, 50);
        let rgba = DynamicImage::new_rgba8(500, 500);
        assert!(downsample(&small, 100, &|| false).is_none());
        assert!(downsample(&rgba, 100, &|| false).is_none());
        let rgb = DynamicImage::new_rgb8(500, 500);
        assert!(downsample(&rgb, 100, &|| true).is_none());
        let called = AtomicUsize::new(0);
        assert!(downsample(&rgb, 100, &|| called.fetch_add(1, Ordering::Relaxed) > 7).is_none());
        assert!(called.load(Ordering::Relaxed) > 7);
        let mut p3 = DynamicImage::new_rgb8(500, 500);
        p3.set_color_space(image::metadata::Cicp::DISPLAY_P3)
            .unwrap();
        assert!(downsample(&p3, 100, &|| false).is_none());
    }
}
