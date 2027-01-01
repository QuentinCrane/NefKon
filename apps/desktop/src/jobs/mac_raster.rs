//! Exact fitted previews for large sRGB rasters. The lookup runs before
//! averaging, so clipped highlights and shadow detail match a full render.
use super::*;
use eframe::egui::Color32;
use image::DynamicImage;
use rayon::prelude::*;

pub(super) const CACHE_BYTES: usize = 192 * 1024 * 1024;

pub(super) fn preview(source: &DynamicImage, edits: &Edits, edge: u32) -> Option<ColorImage> {
    let sw = source.width() as usize;
    let sh = source.height() as usize;
    if edge == 0
        || sw.min(sh) == 0
        || source.color_space() != image::metadata::Cicp::SRGB
    {
        return None;
    }
    edits.validate().ok()?;
    let authored = edits.effective().appearance();
    if authored.crop == [0.; 4] && authored.turns == 0 && sw.max(sh) <= edge as usize {
        return None;
    }
    let e = render::raster_preview_active_fields(authored);
    // Only operations that transform each channel independently are eligible.
    // A quarter-turn and final crop map back to exact original pixel boxes;
    // earlier spatial and cross-channel operations still use the normal path.
    let independent = Edits {
        ev: e.ev,
        warmth: e.warmth,
        tint: e.tint,
        wb_preset: e.wb_preset,
        wb_kelvin: e.wb_kelvin,
        mid: e.mid,
        levels: e.levels,
        tone_ends: e.tone_ends,
        curves: e.curves,
        free_curves: e.free_curves,
        smooth_curves: e.smooth_curves,
        crop: e.crop,
        turns: e.turns,
        ..Edits::default()
    };
    if independent != e {
        return None;
    }
    let rect = render::turned_crop_pixel_rect(source.width(), source.height(), e.turns, e.crop)?.map(|n| n as usize);
    let [_, _, w, h] = rect;
    let scale = (f64::from(edge) / w.max(h) as f64).min(1.);
    let dim = |n: usize| ((n as f64 * scale).round() as usize).max(1);
    let size = [dim(w), dim(h)];
    // Crop is applied with exact integer bounds in the sampler, not to the
    // 1-row transfer ramp used to generate the channel lookup table.
    let mut lookup_edit = authored;
    lookup_edit.crop = [0.; 4];
    lookup_edit.turns = 0;
    match source {
        DynamicImage::ImageRgb8(p) => downsample::<u8>(p.as_raw(), [sw, sh], e.turns, rect, size, &lookup_edit, 256),
        DynamicImage::ImageRgb16(p) => downsample::<u16>(p.as_raw(), [sw, sh], e.turns, rect, size, &lookup_edit, 65536),
        _ => None,
    }
}

fn downsample<T: Copy + Into<usize> + Sync>(
    src: &[T],
    source: [usize; 2],
    turns: u8,
    rect: [usize; 4],
    [dw, dh]: [usize; 2],
    edit: &Edits,
    levels: u32,
) -> Option<ColorImage> {
    // Evaluate the actual renderer on every possible sample, never interpolate.
    let ramp = nefkon_core::Rgb16::from_fn(levels, 1, |i, _| {
        image::Rgb([(i * (65535 / (levels - 1))) as u16; 3])
    });
    let table = render::adjust_rgb(DynamicImage::ImageRgb16(ramp), edit)
        .ok()?
        .into_rgb16();
    let lut = table.as_raw().as_chunks::<3>().0;
    box_sample_region(src, source, turns, rect, [dw, dh], |value, channel| {
        lut[value.into()][channel]
    })
}

/// Shared with the mask eyedropper. Identity sampling skips the lookup table
/// and writes display pixels directly, with the exact same two rounding steps.
pub(super) fn box_sample<T: Copy + Sync>(
    src: &[T],
    [w, h]: [usize; 2],
    size: [usize; 2],
    channel: impl Fn(T, usize) -> u16 + Sync,
) -> Option<ColorImage> {
    box_sample_region(src, [w, h], 0, [0, 0, w, h], size, channel)
}

fn box_sample_region<T: Copy + Sync>(
    src: &[T],
    [sw, sh]: [usize; 2],
    turns: u8,
    rect: [usize; 4],
    [dw, dh]: [usize; 2],
    channel: impl Fn(T, usize) -> u16 + Sync,
) -> Option<ColorImage> {
    if src.len() < sw.checked_mul(sh)?.checked_mul(3)? {
        return None;
    }
    let render::RasterBoxPlan { columns: xs, rows: ys, transpose } =
        render::RasterBoxPlan::new([sw, sh], turns, rect, [dw, dh])?;
    let mut out = ColorImage::filled([dw, dh], Color32::BLACK);
    out.pixels.par_chunks_mut(dw).zip(ys).for_each(|(row, y)| {
        for (dst, x) in row.iter_mut().zip(&xs) {
            let n = (x.len() * y.len()) as u32;
            let mut sum = [n / 2; 3];
            let (sx, sy) = if transpose { (&y, x) } else { (x, &y) };
            for row_y in sy.clone() {
                let start = 3 * (sw * row_y + sx.start);
                for p in src[start..start + 3 * sx.len()].as_chunks::<3>().0 {
                    for c in 0..3 {
                        sum[c] += u32::from(channel(p[c], c));
                    }
                }
            }
            let [r, g, b] = sum.map(|v| ((v / n + 128) / 257) as u8);
            *dst = Color32::from_rgb(r, g, b);
        }
    });
    Some(out)
}

#[test]
fn matches_full_adjustment_and_box_filter_in_both_precisions() {
    for (w, h, edge) in [
        (327, 173, 83),
        (449, 633, 256),
        (801, 16, 125),
        (305, 310, 300),
    ] {
        let rgb = nefkon_core::Rgb16::from_fn(w, h, |x, y| {
            image::Rgb([
                (x * 1181 + y * 331) as u16,
                (x * 511 + y * 565) as u16,
                (x * y * 333) as u16,
            ])
        });
        let source = DynamicImage::ImageRgb16(rgb);
        let eight = DynamicImage::ImageRgb8(source.to_rgb8());
        let mut edit = Edits {
            ev: 0.81,
            mid: -0.26,
            warmth: 0.22,
            tint: -0.5,
            ..Default::default()
        };
        edit.curves[1][2] = 0.08;
        for img in [&source, &eight] {
            for e in [
                Edits::default(),
                edit,
                Edits {
                    ev: -0.33,
                    ..Default::default()
                },
            ] {
                let want = render::adjust_rgb(img.clone(), &e)
                    .unwrap()
                    .thumbnail(edge, edge);
                let got = preview(img, &e, edge).unwrap();
                assert!(
                    got == to_color(&want),
                    "mismatch {w}x{h} {:?} ev={}",
                    img.color(),
                    e.ev
                );
            }
            assert!(
                preview(
                    img,
                    &Edits {
                        turns: 1,
                        straighten: 0.2,
                        ..Default::default()
                    },
                    edge
                )
                .is_none()
            );
            assert!(
                preview(
                    img,
                    &Edits {
                        saturation: 0.1,
                        ..Default::default()
                    },
                    edge
                )
                .is_none()
            );
        }
    }
}

#[test]
fn simple_crop_matches_full_render_in_rgb8_and_rgb16_without_upscaling() {
    for (w,h,edge) in [(1045,1027,512),(449,633,256),(801,16,125),(31,19,128)] {
        let source=DynamicImage::ImageRgb16(nefkon_core::Rgb16::from_fn(w,h,|x,y| image::Rgb([
            (x*1181+y*331) as u16,(x*511+y*565) as u16,(x*y*333) as u16,
        ])));
        let eight=DynamicImage::ImageRgb8(source.to_rgb8());
        for src in [&source,&eight] {
            for crop in [[0.13,0.27,0.09,0.06],[0.47,0.46,0.47,0.46],[0.91,0.01,0.04,0.29]] {
                for mut edit in [Edits::default(),Edits{ev:0.22,warmth:0.13,tone_ends:[-0.2,0.1],..Default::default()}] {
                    edit.crop=crop;
                    let output=render::adjust_rgb(src.clone(), &edit).unwrap();
                    let wanted=if output.width().max(output.height())>edge {output.thumbnail(edge,edge)} else {output};
                    assert!(preview(src,&edit,edge).unwrap()==to_color(&wanted),
                        "crop mismatch {w}x{h} crop {crop:?} {:?}",src.color());
                    assert!(preview(src,&Edits{turns:1,straighten:0.2,..edit},edge).is_none());
                }
            }
        }
    }
}

#[test]
fn simple_turned_crops_match_full_render_and_no_upscale() {
    for (w,h,edge) in [(1045,1027,512),(449,633,256),(801,16,125),(17,31,128)] {
        let source=DynamicImage::ImageRgb16(nefkon_core::Rgb16::from_fn(w,h,|x,y| image::Rgb([
            (x*1181+y*331) as u16,(x*511+y*565) as u16,(x*y*333) as u16,
        ])));
        let eight=DynamicImage::ImageRgb8(source.to_rgb8());
        for src in [&source,&eight] {
            for turns in 1..=3 {
                for crop in [[0.;4],[0.13,0.27,0.09,0.06],[0.47,0.46,0.47,0.46]] {
                    for edit in [Edits{turns,crop,..Default::default()},Edits{turns,crop,ev:0.22,warmth:0.13,tone_ends:[-0.2,0.1],..Default::default()}] {
                        let output=render::adjust_rgb(src.clone(),&edit).unwrap();
                        let wanted=if output.width().max(output.height())>edge {output.thumbnail(edge,edge)} else {output};
                        assert!(preview(src,&edit,edge).unwrap()==to_color(&wanted),
                            "turned crop mismatch {w}x{h} turn {turns} crop {crop:?} {:?}",src.color());
                    }
                }
            }
        }
    }
}

#[test]
fn dormant_recipe_fields_preserve_exact_simple_fitted_path() {
    let source=DynamicImage::ImageRgb16(nefkon_core::Rgb16::from_fn(449,633,|x,y|image::Rgb([(x*113+y*331) as u16,(x*51+y*65) as u16,(x*y*33) as u16])));
    let eight=DynamicImage::ImageRgb8(source.to_rgb8());
    let mut edit=Edits{ev:0.22,warmth:0.14,tint:-0.08,grain_seed:72,bw_mix:[0.2;8],ai_model:2,ai_detail:65,ai_last_amount:45,..Default::default()};
    edit.local[0]=nefkon_core::catalog::LocalPoint {active:false,position:[0.4,0.5],radius:0.1,ev:0.2,saturation:0.4};
    edit.local[1]=nefkon_core::catalog::LocalPoint {active:true,position:[0.2,0.1],radius:0.1,ev:0.,saturation:0.};
    edit.patches[0]=nefkon_core::catalog::ClonePatch {active:false,source:[0.1,0.1],target:[0.2,0.4],radius:0.1};
    let before=edit;
    for img in [&source,&eight] {
        let expected=to_color(&render::adjust_rgb(img.clone(),&edit).unwrap().thumbnail(256,256));
        let actual=preview(img,&edit,256).unwrap();
        assert_eq!(actual,expected);
        let mut active=edit;
        active.local[0].active=true;
        assert!(preview(img,&active,256).is_none());
        active=edit;
        active.patches[0].active=true;
        assert!(preview(img,&active,256).is_none());
        for active in [Edits{monochrome:true,..edit},Edits{grain:0.2,..edit},Edits{ai_denoise:10,..edit}] {
            assert!(preview(img,&active,256).is_none());
        }
    }
    assert_eq!(edit,before);
}

#[test]
fn fully_neutral_dormant_recipe_matches_original_transfer_rounding() {
    let source=DynamicImage::ImageRgb16(nefkon_core::Rgb16::from_fn(1049,1031,|x,y|image::Rgb([(x*113+y*331) as u16,(x*51+y*65) as u16,(x*y*33) as u16])));
    let eight=DynamicImage::ImageRgb8(source.to_rgb8());
    let mut edit=Edits{bw_mix:[0.2;8],grain_seed:22,ai_model:1,ai_detail:70,ai_last_amount:35,..Default::default()};
    edit.local[0]=nefkon_core::catalog::LocalPoint {active:false,position:[0.1,0.2],radius:0.2,ev:0.2,saturation:0.4};
    for img in [&source,&eight] {
        for edge in [512,73] {
            let expected=to_color(&render::adjust_rgb(img.clone(),&edit).unwrap().thumbnail(edge,edge));
            let actual=preview(img,&edit,edge).unwrap();
            assert_eq!(actual,expected);
        }
    }
}

#[test]
#[ignore = "actual local JPEG and dormant-state simple recipe"]
fn benchmark_dormant_simple_preview_real() {
    use std::{path::PathBuf,time::Instant};
    let path=PathBuf::from(std::env::var_os("NEFKON_FITTED_BENCH_PATH").expect("local copied JPEG"));
    let recipe=PathBuf::from(std::env::var_os("NEFKON_FITTED_BENCH_RECIPE").expect("local copied recipe"));
    let edit=nefkon_core::recipe::decode_toml(&std::fs::read(recipe).unwrap()).unwrap();
    let source=decode::raster(&path,None).unwrap().0;
    let mut times=[Vec::new(),Vec::new()];
    let mut expected=None;
    for n in 0..12 {
        for i in [n%2,1-n%2]{
            let now=Instant::now();
            let image=if i==0 {
                to_color(&render::adjust_rgb(editing_input(&source,&edit),&edit).unwrap().thumbnail(2048,2048))
            }else{preview(&source,&edit,2048).unwrap()};
            let hist=crate::image_histogram(&image);
            if n>=2{times[i].push(now.elapsed().as_secs_f64()*1000.);}
            let actual=(image,hist);
            if let Some(old)=&expected {assert_eq!(&actual,old);}
            else{expected=Some(actual);}
        }
    }
    for t in &mut times{t.sort_by(f64::total_cmp);}
    println!("dormant simple actual JPEG full={:.3}ms fitted={:.3}ms exact RGB8 and histogram",times[0][5],times[1][5]);
}

#[test]
fn replacement_with_same_size_and_timestamp_evicts_source_and_frame() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("原片.tif");
    let temp = folder.path().join("替换.tif");
    let ctx = Context::default();
    let engines = Registry::default();
    let mut cache = Cache::default();
    let (tx, rx) = mpsc::channel();
    for (n, red) in [10, 200].into_iter().enumerate() {
        image::RgbImage::from_pixel(2300, 200, image::Rgb([red, 3, 2]))
            .save(&temp)
            .unwrap();
        if n != 0 {
            let original = FileStamp::read(&path).unwrap();
            let file = std::fs::File::options().write(true).open(&temp).unwrap();
            file.set_modified(original.modified).unwrap();
            assert_eq!(FileStamp::read(&temp).unwrap().len, original.len);
        }
        std::fs::rename(&temp, &path).unwrap();
        let r = Request {
                preview_edge: 2048,
            mask_overlay: None,
            id: n as u64,
            path: path.clone(),
            edit: Edits::default(),
            embedded: false,
            full_pixels: false,
            mode: Mode::Independent,
        };
        cache
            .display(&r, &tx, &ctx, &AtomicU64::new(r.id), &engines)
            .unwrap();
        let Event::Preview(_, _, frame, _, PreviewState::Ready) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(frame.image.pixels[0].r(), red);
    }
}

#[test]
fn metal_limit_survives_frames_without_new_device_information() {
    let ctx = Context::default();
    for limit in [Some(16384), None, None] {
        let _ = ctx.run(
            eframe::egui::RawInput {
                max_texture_side: limit,
                ..Default::default()
            },
            |_| {},
        );
        assert_eq!(texture_limit(&ctx), 16384);
    }
}

#[cfg(target_os = "macos")]
pub(super) fn interim(path: &Path, limit: u32) -> Option<Frame> {
    let (bytes, orientation) = decode::embedded_jpeg(path)?;
    // ImageIO saves the large unrotated buffer on portrait files and
    // high-resolution bodies. For smaller landscapes the Rust path is faster.
    let reader =
        image::ImageReader::with_format(std::io::Cursor::new(&bytes), image::ImageFormat::Jpeg);
    let (w, h) = reader.into_dimensions().ok()?;
    if orientation == image::metadata::Orientation::NoTransforms
        && u64::from(w) * u64::from(h) <= 25_000_000
    {
        let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg).ok()?;
        return Some(frame(
            &image,
            format!("NEF 内嵌预览    {w} × {h}"),
            false,
            limit,
        ));
    }
    let ([w, h], rgba) = nefkon_desktop::embedded_preview(&bytes, limit.min(2048) as usize)?;
    use image::metadata::Orientation::{NoTransforms, Rotate90, Rotate270};
    let image = match orientation {
        Rotate90 | Rotate270 => {
            // Write directly into egui's aligned pixel allocation.
            let mut dst = ColorImage::filled([h as usize, w as usize], Color32::TRANSPARENT);
            if !nefkon_desktop::rotate_rgba(
                &rgba,
                bytemuck::cast_slice_mut(&mut dst.pixels),
                [w, h],
                orientation == Rotate90,
            ) {
                return None;
            }
            dst
        }
        NoTransforms => ColorImage::from_rgba_premultiplied([w as usize, h as usize], &rgba),
        _ => {
            let mut img = DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, rgba)?);
            img.apply_orientation(orientation);
            ColorImage::from_rgba_premultiplied(
                [img.width() as usize, img.height() as usize],
                img.as_bytes(),
            )
        }
    };
    let size = image.size;
    Some(Frame {
        histogram: Box::new(crate::image_histogram(&image)),
        image: Arc::new(image),
        label: format!("NEF 内嵌预览    {} × {}", size[0], size[1]),
        native: false,
        source_dimensions: None,
        resolved_edits: None,
        source: None,
        stamp: None,
        mask_preview: None,
    })
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a local Nikon RAW with an embedded JPEG"]
fn macos_interim_preview() {
    use std::time::Instant;
    let path = PathBuf::from(std::env::var_os("NEFKON_BENCH_NEF").unwrap());
    let mut rust = Vec::new();
    let mut mac = Vec::new();
    for _ in 0..5 {
        let start = Instant::now();
        let original = decode::preview(&path).unwrap();
        let expected = frame(&original, String::new(), false, 2048);
        rust.push(start.elapsed());
        let start = Instant::now();
        let got = interim(&path, 2048).unwrap();
        mac.push(start.elapsed());
        let [w, h] = got.image.size;
        let [ew, eh] = expected.image.size;
        assert!(w.abs_diff(ew) <= 1 && h.abs_diff(eh) <= 1);
        // Compare all overlapping pixels. JPEG subsampling may change fine detail.
        let mut sum = 0u64;
        for y in 0..h.min(eh) {
            for x in 0..w.min(ew) {
                let a = got.image.pixels[y * w + x].to_array();
                let b = expected.image.pixels[y * ew + x].to_array();
                for c in 0..3 {
                    sum += u64::from(a[c].abs_diff(b[c]));
                }
            }
        }
        let mae = sum as f64 / (w * h * 3) as f64;
        assert!(mae < 12., "mean absolute error {mae}");
    }
    rust.sort();
    mac.sort();
    println!("embedded n=5 original={:?} macOS={:?}", rust[2], mac[2]);
}


/// Prepare an owned edited input from a source retained by the preview cache.
/// The normal non-neutral raster renderer immediately converts RGB8 into RGB16.
/// Borrow that conversion directly instead of allocating and copying the entire
/// RGB8 camera image just to discard the copy after conversion. The neutral
/// path preserves the original precision (its thumbnail rounding differs);
/// uncommon formats and color spaces keep their existing clone behavior.
pub(super) fn editing_input(source: &DynamicImage, edits: &Edits) -> DynamicImage {
    if matches!(source, DynamicImage::ImageRgb8(_))
        && source.color_space() == image::metadata::Cicp::SRGB
        && edits.independent_effective().appearance() != Edits::default()
    {
        DynamicImage::ImageRgb16(source.to_rgb16())
    } else {
        source.clone()
    }
}

#[test]
fn retained_rgb8_input_preserves_exact_render_and_neutral_precision() {
    let source = DynamicImage::ImageRgb8(image::RgbImage::from_fn(257, 133, |x, y| {
        image::Rgb([
            (x * 11 + y * 17) as u8,
            (x * 3 + y * 5) as u8,
            (x * y) as u8,
        ])
    }));
    let before = source.clone();
    for edit in [
        Edits::default(),
        Edits {
            ev: 0.3,
            contrast: 0.24,
            shadows: 0.37,
            color_boost: 0.25,
            ..Edits::default()
        },
        Edits {
            monochrome: true,
            bw_mix: [0.2, -0.3, 0., 0., 0.7, 0., 0., 0.],
            ..Edits::default()
        },
        Edits {
            turns: 1,
            straighten: 0.6,
            ..Edits::default()
        },
        Edits {
            ev: 2.,
            bypass: true,
            ..Edits::default()
        },
    ] {
        let input = editing_input(&source, &edit);
        let neutral = edit.independent_effective().appearance() == Edits::default();
        if neutral {
            assert!(matches!(&input, DynamicImage::ImageRgb8(_)));
        } else {
            assert!(matches!(&input, DynamicImage::ImageRgb16(_)));
        }
        let old = render::adjust_rgb(source.clone(), &edit).unwrap();
        let new = render::adjust_rgb(input, &edit).unwrap();
        assert_eq!(old.color(), new.color());
        assert_eq!(old.color_space(), new.color_space());
        assert_eq!(old.as_bytes(), new.as_bytes());
        assert_eq!(old.thumbnail(127, 127), new.thumbnail(127, 127));
    }
    assert_eq!(source, before);
    let sixteen = DynamicImage::ImageRgb16(source.to_rgb16());
    assert_eq!(editing_input(&sixteen, &Edits::default()), sixteen);
}

#[test]
#[ignore = "local representative JPEG and release memory/timing diagnostic"]
fn benchmark_retained_raster_input() {
    use std::{path::PathBuf, time::Instant};
    let path = PathBuf::from(std::env::var_os("NEFKON_RASTER_BENCH_PATH").expect("copy path"));
    let source = decode::raster(&path, None).unwrap().0;
    assert!(matches!(&source, DynamicImage::ImageRgb8(_)));
    let edit = Edits {
        ev: 0.3,
        contrast: 0.23,
        shadows: 0.37,
        color_boost: 0.25,
        ..Edits::default()
    };
    let mode = std::env::var("NEFKON_RASTER_BENCH_MODE").unwrap_or_else(|_| "ab".into());
    let mut times = [Vec::new(), Vec::new()];
    let mut hashes = [None, None];
    for n in 0..12 {
        for which in [n % 2, 1 - n % 2] {
            if (mode == "old" && which == 1) || (mode == "new" && which == 0) {
                continue;
            }
            let t = Instant::now();
            let input = if which == 0 {
                source.clone()
            } else {
                editing_input(&source, &edit)
            };
            let actual = render::adjust_rgb(input, &edit).unwrap();
            times[which].push(t.elapsed().as_secs_f64() * 1000.);
            assert!(matches!(&actual, DynamicImage::ImageRgb16(_)));
            let hash = {
                use sha2::{Digest, Sha256};
                format!("{:x}", Sha256::digest(actual.as_bytes()))
            };
            if let Some(old) = hashes[which].as_ref() {
                assert_eq!(old, &hash);
            }
            hashes[which] = Some(hash);
        }
    }
    if let (Some(a), Some(b)) = (&hashes[0], &hashes[1]) {
        assert_eq!(a, b);
    }
    for i in 0..2 {
        let t = &mut times[i];
        if !t.is_empty() {
            t.sort_by(f64::total_cmp);
            println!(
                "retained-raster {} n={} p50_ms={:.3} source_bytes={} hash={:?}",
                if i == 0 { "old" } else { "direct" },
                t.len(),
                t[t.len() / 2],
                source.as_bytes().len(),
                hashes[i]
            );
        }
    }
}
