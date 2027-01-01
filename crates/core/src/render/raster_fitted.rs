//! Exact fitted display for complex, non-spatial independent raster edits.
//! Transform each source sample with the production color math, average its
//! encoded RGB16 box, then quantize once to display RGB8. No full edited image
//! is allocated, and native/full/export still use the established renderer.
use super::*;
use image::DynamicImage;
use rayon::prelude::*;

fn spans(input: usize, output: usize) -> Option<Vec<std::ops::Range<usize>>> {
    let ratio = input as f32 / output as f32;
    (0..output)
        .map(|i| {
            let base = i as f32 * ratio;
            let start = (base.ceil() as usize).min(input - 1);
            let end = ((base + ratio).ceil() as usize).min(input);
            (start < end).then_some(start..end)
        })
        .collect()
}

/// The crop is authored in the image after its quarter-turn orientation.
pub fn turned_crop_pixel_rect(w: u32, h: u32, turns: u8, crop: [f32; 4]) -> Option<[u32; 4]> {
    match turns {
        0 | 2 => crop_pixel_rect(w, h, crop),
        1 | 3 => crop_pixel_rect(h, w, crop),
        _ => None,
    }
}

/// Shared exact image::thumbnail box boundaries mapped back to contiguous
/// physical rows in the original source. Reversing the source traversal or
/// exchanging axes changes neither the per-pixel transfer nor the integer sum.
pub struct RasterBoxPlan {
    pub columns: Vec<std::ops::Range<usize>>,
    pub rows: Vec<std::ops::Range<usize>>,
    pub transpose: bool,
}
impl RasterBoxPlan {
    pub fn new(
        [sw, sh]: [usize; 2],
        turns: u8,
        [x0, y0, w, h]: [usize; 4],
        [dw, dh]: [usize; 2],
    ) -> Option<Self> {
        if turns > 3 || sw.min(sh) == 0 || w.min(h) == 0 || dw.min(dh) == 0 {
            return None;
        }
        let transpose = !turns.is_multiple_of(2);
        let [ow, oh] = if transpose { [sh, sw] } else { [sw, sh] };
        if x0.checked_add(w)? > ow || y0.checked_add(h)? > oh {
            return None;
        }
        let mut columns = spans(w, dw)?;
        let mut rows = spans(h, dh)?;
        if columns.iter().map(|r| r.len()).max()?.checked_mul(rows.iter().map(|r| r.len()).max()?)? > 65535 {
            return None;
        }
        for r in &mut columns {
            let (a, b) = (r.start + x0, r.end + x0);
            *r = if matches!(turns, 1 | 2) { ow-b..ow-a } else { a..b };
        }
        for r in &mut rows {
            let (a, b) = (r.start + y0, r.end + y0);
            *r = if matches!(turns, 2 | 3) { oh-b..oh-a } else { a..b };
        }
        Some(Self { columns, rows, transpose })
    }
}

/// Project away authored values that the raster renderer demonstrably does
/// not use while their corresponding tool is inactive. This is only a
/// transient eligibility view: never mutate the recipe or undo history.
pub fn raster_preview_active_fields(mut e: Edits) -> Edits {
    if !e.monochrome {
        e.bw_mix = [0.; 8];
    }
    if e.grain == 0. {
        e.grain_seed = 0;
    }
    // AI model, detail and prior strength are retained UI preferences when
    // enhancement is off. An enabled AI request still fails the fast gate.
    if e.ai_denoise == 0 {
        e.ai_model = 0;
        e.ai_detail = 0;
        e.ai_last_amount = 0;
    }
    for p in &mut e.local {
        if !p.active || (p.ev == 0. && p.saturation == 0.) {
            *p = crate::catalog::LocalPoint::default();
        }
    }
    for p in &mut e.patches {
        if !p.active {
            *p = crate::catalog::ClonePatch::default();
        }
    }
    e
}

/// Return None for unsupported operations, unusual color metadata, native
/// dimensions, cancellation or allocation problems; callers keep the ordinary
/// full-frame pipeline in those cases. This path never performs export.
pub fn fitted_raster_display(
    source: &DynamicImage,
    edit: &Edits,
    max_edge: u32,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<DisplayPreview> {
    edit.validate().ok()?;
    let authored = edit.independent_effective().appearance();
    let e = raster_preview_active_fields(authored);
    let allowed = Edits {
        ev: e.ev,
        warmth: e.warmth,
        tint: e.tint,
        wb_preset: e.wb_preset,
        wb_kelvin: e.wb_kelvin,
        mid: e.mid,
        shadows: e.shadows,
        highlights: e.highlights,
        contrast: e.contrast,
        saturation: e.saturation,
        brightness: e.brightness,
        dehaze: e.dehaze,
        hue: e.hue,
        color_boost: e.color_boost,
        lch: e.lch,
        dynamic_tone: e.dynamic_tone,
        negative: e.negative,
        levels: e.levels,
        tone_ends: e.tone_ends,
        curves: e.curves,
        free_curves: e.free_curves,
        smooth_curves: e.smooth_curves,
        crop: e.crop,
        turns: e.turns,
        ..Edits::default()
    };
    if e != allowed || (neutral_tone(&e) && e.lch == [0.; 3]) || cancelled() {
        return None;
    }
    // Eligibility uses the dormant-field projection; color math still sees
    // the same effective authored values as the ordinary renderer.
    let e = authored;
    let sw = source.width() as usize;
    let sh = source.height() as usize;
    if sw.min(sh) == 0
        || (e.crop == [0.; 4] && e.turns == 0 && sw.max(sh) <= max_edge as usize)
        || max_edge == 0
        || source.color_space() != image::metadata::Cicp::SRGB
    {
        return None;
    }
    let rect = turned_crop_pixel_rect(source.width(), source.height(), e.turns, e.crop)?.map(|n| n as usize);
    let [_, _, w, h] = rect;
    // The ordinary renderer chooses its exact transfer lookup using the
    // entire source size, even when only a small rectangle is retained.
    let len = sw.checked_mul(sh)?;
    let scale = (f64::from(max_edge) / w.max(h) as f64).min(1.);
    let dim = |v: usize| ((v as f64 * scale).round() as usize).max(1);
    let dimensions = [dim(w), dim(h)];
    let linear = linear_table();
    let gains = linear_gains(&e);
    let middle = 0.5 + e.mid * 0.4;
    let tone = ToneConstants::new(&e);
    let lookup = tone.channel_lookup(&e, len);
    let tables = curve_tables(&e);
    let amount = (-e.highlights).max(0.).max(e.dynamic_tone);
    let transfer = (len >= 1024 * 1024).then(transfer::table);
    let encode = |x| {
        if let Some(table) = transfer {
            transfer::encode(table, x)
        } else {
            srgb(x)
        }
    };
    let transform = |pixel: [u16; 3]| {
        let rgb = pixel.map(|v| linear[usize::from(v)]);
        // The same arithmetic and stage order as render_into with no radial
        // calibration. Every source channel is transformed before averaging.
        let scaled = recover_highlights(std::array::from_fn(|i| rgb[i] * gains[i] * 1.), amount);
        finish_global_tone(
            scaled.map(encode),
            &e,
            middle,
            tone,
            lookup.as_deref(),
            tables.as_deref(),
            encode,
        )
    };
    match source {
        DynamicImage::ImageRgb8(source) => sample_boxes(
            source.as_raw().as_chunks::<3>().0,
            [sw, sh],
            e.turns,
            rect,
            dimensions,
            cancelled,
            |p| transform(p.map(|v| u16::from(v) * 257)),
        ),
        DynamicImage::ImageRgb16(source) => sample_boxes(
            source.as_raw().as_chunks::<3>().0,
            [sw, sh],
            e.turns,
            rect,
            dimensions,
            cancelled,
            transform,
        ),
        _ => None,
    }
}

fn sample_boxes<T: Copy + Sync>(
    source: &[[T; 3]],
    [sw, sh]: [usize; 2],
    turns: u8,
    rect: [usize; 4],
    [dw, dh]: [usize; 2],
    cancelled: &(dyn Fn() -> bool + Sync),
    transform: impl Fn([T; 3]) -> [u16; 3] + Sync,
) -> Option<DisplayPreview> {
    let len = dw.checked_mul(dh)?;
    if len > u32::MAX as usize || source.len() != sw.checked_mul(sh)? {
        return None;
    }
    let RasterBoxPlan { columns: xs, rows: ys, transpose } =
        RasterBoxPlan::new([sw, sh], turns, rect, [dw, dh])?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(len).ok()?;
    pixels.resize(len, [0u8; 3]);
    let histogram = pixels
        .par_chunks_mut(dw)
        .zip(ys)
        .try_fold(
            || [[0u32; 256]; 3],
            |mut hist, (row, y)| {
                if cancelled() {
                    return None;
                }
                for (dst, x) in row.iter_mut().zip(&xs) {
                    let n = (x.len() * y.len()) as u32;
                    let mut sum = [n / 2; 3];
                    let (sx, sy) = if transpose { (&y, x) } else { (x, &y) };
                    for row_y in sy.clone() {
                        let offset = row_y * sw + sx.start;
                        for &pixel in &source[offset..offset + sx.len()] {
                            let p = transform(pixel);
                            for i in 0..3 {
                                sum[i] += u32::from(p[i]);
                            }
                        }
                    }
                    let code = sum.map(|v| ((v / n + 128) / 257) as u8);
                    *dst = code;
                    for i in 0..3 {
                        hist[i][usize::from(code[i])] += 1;
                    }
                }
                Some(hist)
            },
        )
        .try_reduce(
            || [[0; 256]; 3],
            |mut a, b| {
                for (dst, src) in a.iter_mut().zip(b) {
                    for (d, s) in dst.iter_mut().zip(src) {
                        *d += s;
                    }
                }
                Some(a)
            },
        )?;
    (!cancelled()).then_some((dw as u32, dh as u32, pixels, histogram))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn reference(source: &DynamicImage, edit: &Edits, edge: u32) -> DisplayPreview {
        // Simulate the R62 retained-cache path: convert borrowed RGB8 directly.
        let input = match source {
            DynamicImage::ImageRgb8(_) => DynamicImage::ImageRgb16(source.to_rgb16()),
            _ => source.clone(),
        };
        let adjusted = adjust_rgb(input, edit).unwrap();
        let result = if adjusted.width().max(adjusted.height()) > edge {
            adjusted.thumbnail(edge, edge)
        } else {
            adjusted
        }.into_rgb16();
        let (w, h) = result.dimensions();
        let raw = result.into_raw();
        let mut hist = [[0; 256]; 3];
        let pixels = raw
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| p.map(|v| ((u32::from(v) + 128) / 257) as u8))
            .collect::<Vec<_>>();
        for p in &pixels {
            for i in 0..3 {
                hist[i][usize::from(p[i])] += 1;
            }
        }
        (w, h, pixels, hist)
    }

    fn edits() -> [Edits; 4] {
        [
            Edits {
                ev: 0.2,
                contrast: 0.19,
                shadows: 0.44,
                highlights: -0.35,
                dynamic_tone: 0.32,
                color_boost: 0.18,
                ..Edits::default()
            },
            Edits {
                negative: true,
                brightness: 0.28,
                warmth: 0.25,
                tint: -0.1,
                dehaze: 0.22,
                hue: 18.,
                saturation: -0.2,
                ..Edits::default()
            },
            Edits {
                ev: -0.42,
                lch: [0.16, -0.09, 0.17],
                mid: 0.13,
                tone_ends: [-0.04, 0.17],
                ..Edits::default()
            },
            Edits {
                contrast: 0.13,
                shadows: -0.26,
                highlights: 0.24,
                levels: [0.02, 0.03],
                curves: [
                    [0.02, 0.03, 0.04],
                    [0.01, 0.04, 0.03],
                    [0., 0.01, 0.02],
                    [0.03, -0.01, -0.02],
                ],
                ..Edits::default()
            },
        ]
    }

    #[test]
    fn fitted_complex_raster_matches_full_pixels_and_histogram() {
        for (w, h, edge) in [
            (327, 173, 83),
            (449, 633, 256),
            (801, 16, 125),
            (305, 310, 300),
            (1040, 1024, 512),
        ] {
            let source = DynamicImage::ImageRgb16(Rgb16::from_fn(w, h, |x, y| {
                image::Rgb([
                    (x * 1181 + y * 331) as u16,
                    (x * 511 + y * 565) as u16,
                    (x * y * 333) as u16,
                ])
            }));
            let eight = DynamicImage::ImageRgb8(source.to_rgb8());
            for image in [&source, &eight] {
                for edit in edits() {
                    let a = reference(image, &edit, edge);
                    let b = fitted_raster_display(image, &edit, edge, &|| false).unwrap();
                    assert_eq!((a.0, a.1), (b.0, b.1));
                    assert_eq!(
                        a.2,
                        b.2,
                        "source {w}x{h} {:?} edit {:?}",
                        image.color(),
                        edit.appearance()
                    );
                    assert_eq!(a.3, b.3);
                }
            }
        }
    }

    #[test]
    fn dormant_recipe_fields_do_not_block_exact_complex_preview() {
        let mut edit = edits()[0];
        edit.bw_mix = [0.25; 8];
        edit.grain_seed = 812;
        edit.ai_model = 2;
        edit.ai_detail = 60;
        edit.ai_last_amount = 41;
        edit.local[0] = crate::catalog::LocalPoint {
            active: false,
            position: [0.35, 0.65],
            radius: 0.12,
            ev: 0.2,
            saturation: 0.35,
        };
        edit.local[1] = crate::catalog::LocalPoint {
            active: true,
            position: [0.2, 0.1],
            radius: 0.1,
            ev: 0.,
            saturation: 0.,
        };
        edit.patches[0] = crate::catalog::ClonePatch {
            active: false,
            source: [0.2, 0.3],
            target: [0.8, 0.7],
            radius: 0.09,
        };
        assert!(edit.validate().is_ok());
        let before = edit;
        for source in [
            DynamicImage::ImageRgb8(image::RgbImage::from_fn(1045, 1027, |x, y| {
                image::Rgb([
                    (x * 17 + y * 31) as u8,
                    (x * 7 + y * 5) as u8,
                    (x * 11 + y * 19) as u8,
                ])
            })),
            DynamicImage::ImageRgb16(image::ImageBuffer::from_fn(449, 633, |x, y| {
                image::Rgb([
                    (x * 131 + y * 179) as u16,
                    (x * 67 + y * 103) as u16,
                    (x * 199 + y * 41) as u16,
                ])
            })),
        ] {
            let actual = fitted_raster_display(&source, &edit, 256, &|| false).unwrap();
            assert_eq!(actual, reference(&source, &edit, 256));
            let mut active_local = edit;
            active_local.local[0].active = true;
            let mut active_patch = edit;
            active_patch.patches[0].active = true;
            for active in [
                active_local,
                active_patch,
                Edits {
                    monochrome: true,
                    ..edit
                },
                Edits { grain: 0.2, ..edit },
                Edits {
                    ai_denoise: 10,
                    ..edit
                },
            ] {
                assert!(fitted_raster_display(&source, &active, 256, &|| false).is_none());
            }
        }
        assert_eq!(edit, before);
    }

    #[test]
    fn crop_fitted_matches_full_render_without_upscaling() {
        for (w, h, edge) in [(1045, 1027, 512), (449, 633, 256), (801, 16, 125), (31, 19, 128)] {
            let source = DynamicImage::ImageRgb16(Rgb16::from_fn(w, h, |x, y| {
                image::Rgb([(x * 1181 + y * 331) as u16, (x * 511 + y * 565) as u16, (x * y * 333) as u16])
            }));
            let eight = DynamicImage::ImageRgb8(source.to_rgb8());
            for img in [&source, &eight] {
                for crop in [[0.13, 0.27, 0.09, 0.06], [0.47, 0.46, 0.47, 0.46], [0.91, 0.01, 0.04, 0.29]] {
                    for mut edit in edits() {
                        edit.crop = crop;
                        let original_edit = edit;
                        let a = reference(img, &edit, edge);
                        let b = fitted_raster_display(img, &edit, edge, &|| false).unwrap();
                        assert!((a.0,a.1)==(b.0,b.1) && a.2==b.2 && a.3==b.3,
                            "crop mismatch {w}x{h} crop {crop:?} {:?}", img.color());
                        assert_eq!(edit, original_edit);
                    }
                }
            }
        }
    }

    #[test]
    fn turned_and_cropped_fitted_boxes_match_full_render_and_histogram() {
        for (w, h, edge) in [(1045, 1027, 512), (449, 633, 256), (801, 16, 125), (17, 31, 128)] {
            let source = DynamicImage::ImageRgb16(Rgb16::from_fn(w, h, |x, y| {
                image::Rgb([(x*1181+y*331) as u16,(x*511+y*565) as u16,(x*y*333) as u16])
            }));
            let eight = DynamicImage::ImageRgb8(source.to_rgb8());
            for img in [&source,&eight] {
                for turns in 1..=3 {
                    for crop in [[0.;4],[0.13,0.27,0.09,0.06],[0.47,0.46,0.47,0.46]] {
                        let edit = Edits { turns, crop, ..edits()[0] };
                        let a = reference(img,&edit,edge);
                        let b = fitted_raster_display(img,&edit,edge,&|| false).unwrap();
                        assert!((a.0,a.1)==(b.0,b.1) && a.2==b.2 && a.3==b.3,
                            "turned crop mismatch {w}x{h} turn {turns} crop {crop:?} {:?}",img.color());
                    }
                }
            }
        }
    }

    #[test]
    fn raster_box_plan_rejects_invalid_turns_bounds_and_empty_regions() {
        assert!(RasterBoxPlan::new([9,5],4,[0,0,9,5],[4,4]).is_none());
        assert!(RasterBoxPlan::new([9,5],1,[0,0,9,5],[4,4]).is_none());
        assert!(RasterBoxPlan::new([9,5],1,[0,0,5,9],[4,0]).is_none());
        assert!(RasterBoxPlan::new([9,5],1,[0,0,5,0],[4,4]).is_none());
        assert!(RasterBoxPlan::new([300,300],0,[0,0,300,300],[1,1]).is_none());
        assert!(RasterBoxPlan::new([9,5],1,[0,0,5,9],[4,4]).is_some());
    }

    #[test]
    fn fitted_complex_raster_rejects_spatial_geometry_full_and_cancelled() {
        let source = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            800,
            500,
            image::Rgb([80, 110, 230]),
        ));
        let edit = edits()[0];
        assert!(fitted_raster_display(&source, &edit, 200, &|| true).is_none());
        assert!(fitted_raster_display(&source, &edit, 800, &|| false).is_none());
        for edit in [
            Edits { turns: 1, distortion: 0.04, ..edit },
            Edits {
                crop: [0.1, 0., 0., 0.],
                straighten: 1.2,
                ..edit
            },
            Edits {
                vignette: 0.4,
                ..edit
            },
            Edits { grain: 0.4, ..edit },
            Edits {
                denoise: 0.2,
                ..edit
            },
            Edits {
                monochrome: true,
                ..edit
            },
            Edits { style: 2, ..edit },
        ] {
            assert!(fitted_raster_display(&source, &edit, 200, &|| false).is_none());
        }
    }

    #[test]
    #[ignore = "actual 20MP local JPEG, release-mode comparison"]
    fn benchmark_fitted_complex_raster_real() {
        use std::{path::PathBuf, time::Instant};
        let path =
            PathBuf::from(std::env::var_os("NEFKON_FITTED_BENCH_PATH").expect("local copied JPEG"));
        let source = crate::decode::raster(&path, None).unwrap().0;
        let edit = std::env::var_os("NEFKON_FITTED_BENCH_RECIPE").map_or_else(
            || edits()[0],
            |p| crate::recipe::decode_toml(&std::fs::read(p).unwrap()).unwrap(),
        );
        let mode = std::env::var("NEFKON_FITTED_BENCH_MODE").unwrap_or_else(|_| "ab".into());
        let mut times = [Vec::new(), Vec::new()];
        let mut hashes = [None, None];
        for n in 0..12 {
            for which in [n % 2, 1 - n % 2] {
                if (mode == "old" && which == 1) || (mode == "new" && which == 0) {
                    continue;
                }
                let now = Instant::now();
                let output = if which == 0 {
                    reference(&source, &edit, 2048)
                } else {
                    fitted_raster_display(&source, &edit, 2048, &|| false).unwrap()
                };
                if n >= 2 {
                    times[which].push(now.elapsed().as_secs_f64() * 1000.);
                }
                let h = format!("{:x}", Sha256::digest(output.2.into_flattened()));
                let combined = (h, output.3);
                if let Some(before) = hashes[which].as_ref() {
                    assert_eq!(&combined, before);
                } else {
                    hashes[which] = Some(combined);
                }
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
                    "fitted-complex {:?} {} n={} p50_ms={:.3} sha={}",
                    path.file_name(),
                    if i == 0 { "old" } else { "direct" },
                    t.len(),
                    t[t.len() / 2],
                    hashes[i].as_ref().unwrap().0
                );
            }
        }
    }
}
