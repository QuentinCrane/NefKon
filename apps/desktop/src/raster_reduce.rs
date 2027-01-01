//! Exact native-precision box reduction for large sRGB analysis and mask input photos.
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
    let ([sw, sh], [dw, dh], plan) = geometry(source, edge, cancelled)?;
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

fn geometry(
    source: &DynamicImage,
    edge: u32,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<([usize; 2], [usize; 2], RasterBoxPlan)> {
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
    Some(([sw, sh], [dw, dh], plan))
}

/// Preserve the source's native RGB precision for photographic Auto analysis.
/// It must see exactly the same working pixels as image::thumbnail, not the
/// RGB8 model-input conversion. Other metadata and channel layouts fall back.
pub(super) fn downsample_native(
    source: &DynamicImage,
    edge: u32,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<DynamicImage> {
    let (src_size, [dw, dh], plan) = geometry(source, edge, cancelled)?;
    let out = [dw, dh];
    Some(match source {
        DynamicImage::ImageRgb8(rgb) => DynamicImage::ImageRgb8(RgbImage::from_raw(
            dw as u32, dh as u32,
            sample(rgb.as_raw(), src_size, out, plan, |v| v as u8, cancelled)?,
        )?),
        DynamicImage::ImageRgb16(rgb) => DynamicImage::ImageRgb16(nefkon_core::Rgb16::from_raw(
            dw as u32, dh as u32,
            sample(rgb.as_raw(), src_size, out, plan, |v| v as u16, cancelled)?,
        )?),
        _ => return None,
    })
}

fn sample<T: Copy + Into<u32> + Sync, U: Copy + Default + Send>(
    src: &[T],
    [sw, sh]: [usize; 2],
    [dw, dh]: [usize; 2],
    plan: RasterBoxPlan,
    quantize: impl Fn(u32) -> U + Sync,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<Vec<U>> {
    if src.len() != sw.checked_mul(sh)?.checked_mul(3)? {
        return None;
    }
    let mut out = vec![U::default(); dw.checked_mul(dh)?.checked_mul(3)?];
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
                let thumb = src.thumbnail(edge, edge);
                let native = downsample_native(&src, edge, &|| false).unwrap();
                assert_eq!(thumb.color_space(), native.color_space());
                assert_eq!(thumb, native);
                let expected = thumb.into_rgb8();
                let got = downsample(&src, edge, &|| false).unwrap();
                assert_eq!(expected, got);
            }
        }
    }

    #[test]
    #[ignore = "local real JPEG and RGB16 TIFF; timing isolated native Auto analysis stage"]
    fn auto_analysis_real_native_ab() {
        use nefkon_core::{auto_tone, catalog::Edits, decode, mask_assets::MaskAssets, render};
        use std::time::Instant;
        for var in ["NEFKON_AUTO_BENCH_JPEG", "NEFKON_AUTO_BENCH_TIFF"] {
            let path=std::path::PathBuf::from(std::env::var_os(var).unwrap());
            let (image,_) = decode::raster(&path,None).unwrap();
            assert!(image.as_rgb8().is_some() || image.as_rgb16().is_some());
            assert_eq!(image.color_space(),image::metadata::Cicp::SRGB);
            let neutral=auto_tone::analysis_recipe(Edits::default());
            let assets=MaskAssets::default();
            for edge in [512, 1280] {
                assert_eq!(image.thumbnail(edge,edge),downsample_native(&image,edge,&||false).unwrap());
                assert_eq!(image.thumbnail(edge,edge).into_rgb8(),downsample(&image,edge,&||false).unwrap());
                let mut old_resize=Vec::new();let mut new_resize=Vec::new();
                let mut old_full=Vec::new();let mut new_full=Vec::new();
                for i in 0..17 {
                    // Alternating order; exclude warmup. Compare the exact
                    // native intermediate outside timing, and RGB16/recommendation per pair.
                    let mut reference=None;let mut candidate=None;
                    for is_new in if i%2==0 {[false,true]} else {[true,false]} {
                        let start=Instant::now();
                        let reduced=if is_new { downsample_native(&image,edge,&||false).unwrap() } else { image.thumbnail(edge,edge) };
                        let resize=start.elapsed().as_secs_f64()*1000.;
                        let rendered=render::adjust_rgb_with_assets(reduced,&neutral,&assets).unwrap().into_rgb16();
                        let tone=auto_tone::recommend(rendered.as_raw().as_chunks::<3>().0).unwrap();
                        let full=start.elapsed().as_secs_f64()*1000.;
                        if is_new {candidate=Some((rendered,tone));if i>=2 {new_resize.push(resize);new_full.push(full);}}
                        else {reference=Some((rendered,tone));if i>=2 {old_resize.push(resize);old_full.push(full);}}
                    }
                    assert_eq!(reference.unwrap(),candidate.unwrap());
                }
                for v in [&mut old_resize,&mut new_resize,&mut old_full,&mut new_full] {v.sort_by(f64::total_cmp);}
                println!("AUTO_NATIVE {var} {:?} {}x{} edge={edge} n=15 resize_p50={:.3}->{:.3} total_p50={:.3}->{:.3} p95={:.3}->{:.3}",image.color(),image.width(),image.height(),old_resize[7],new_resize[7],old_full[7],new_full[7],old_full[14],new_full[14]);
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
        assert!(downsample_native(&small, 100, &|| false).is_none());
        assert!(downsample_native(&rgba, 100, &|| false).is_none());
        assert!(downsample_native(&p3, 100, &|| false).is_none());
        assert!(downsample_native(&rgb, 100, &|| true).is_none());
    }
}
