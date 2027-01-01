use image::{DynamicImage, codecs::jpeg::JpegEncoder};
use nefkon_core::{
    catalog::Edits,
    engine::{Independent, Provider, Quality},
};
use std::{fs, path::Path};
#[test]
#[ignore = "requires a local NEF and a matching full-size Android JPEG"]
fn android_delivery_matches_desktop() {
    let input = std::env::var("NEFKON_TEST_NEF").unwrap();
    let jpeg = std::env::var("NEFKON_TEST_JPEG").unwrap();
    let edits = Edits {
        ev: std::env::var("NEFKON_TEST_EV").unwrap().parse().unwrap(),
        ..Default::default()
    };
    let raw = Independent
        .prepare(Path::new(&input), Quality::Full)
        .unwrap();
    let image = DynamicImage::ImageRgb16(raw.render(&edits).unwrap()).into_rgb8();
    let mut expected = Vec::new();
    JpegEncoder::new_with_quality(&mut expected, 95)
        .encode_image(&image)
        .unwrap();
    let actual = fs::read(jpeg).unwrap();
    let reference = image::load_from_memory(&expected).unwrap().to_rgb8();
    let decoded = image::load_from_memory(&actual).unwrap().to_rgb8();
    assert_eq!(reference.dimensions(), decoded.dimensions());
    let mae = reference
        .as_raw()
        .iter()
        .zip(decoded.as_raw())
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum::<u64>() as f64
        / decoded.as_raw().len() as f64;
    println!("JPEG byte match {}, pixel MAE {mae:.5}", actual == expected);
    assert!(mae < 0.1);
}

#[test]
#[ignore = "requires the three-file Android acceptance bundle"]
fn desktop_accepts_mobile_recipes() {
    let root = std::path::PathBuf::from(std::env::var_os("NEFKON_TEST_BUNDLE").unwrap());
    for (name, stars, ev) in [
        ("DSC_4301.NEF", 1, 0.0),
        ("DSC_4345.NEF", 0, 0.93),
        ("DSC_4305.JPG", 0, 0.0),
    ] {
        let (_, recipe) = nefkon_core::recipe::load(&root.join(name)).unwrap();
        let edit = recipe.expect("missing recipe");
        assert_eq!(edit.rating, stars);
        assert_eq!(edit.ev, ev);
        edit.validate().unwrap();
    }
}

#[test]
#[ignore = "requires the Android tablet JPEG, original and exported v2 recipe"]
fn tablet_jpeg_matches_exported_recipe() {
    let photo = std::path::PathBuf::from(std::env::var_os("NEFKON_TABLET_SOURCE").unwrap());
    let output = std::env::var_os("NEFKON_TABLET_JPEG").unwrap();
    let (_, edit) = nefkon_core::recipe::load(&photo).unwrap();
    let edit = edit.expect("unpack the recipe next to the source photo");
    edit.validate().unwrap();
    assert_ne!(edit.mid, 0.0, "exercise a new Android adjustment");
    let original = nefkon_core::decode::preview(&photo).unwrap();
    let rendered = nefkon_core::render::adjust_rgb(original, &edit).unwrap();
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 95)
        .encode_image(&rendered.into_rgb8())
        .unwrap();
    let expected = image::load_from_memory(&jpeg).unwrap().into_rgb8();
    let actual = image::open(output).unwrap().into_rgb8();
    assert_eq!(expected.dimensions(), actual.dimensions());
    let mae = expected
        .as_raw()
        .iter()
        .zip(actual.as_raw())
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum::<u64>() as f64
        / actual.as_raw().len() as f64;
    println!("Desktop vs Android JPEG pixel MAE {mae:.6}");
    assert!(mae < 0.1);
}

#[test]
fn android_v2_toml_recipe_decodes_cleanly_in_desktop_core() {
    let mut sample = String::from(
        r#"version = 2

[edits]
rating = 4
label = 6
protected = true
ev = 0.75
warmth = -0.25
wb_preset = 3
wb_kelvin = 5200
tint = 0.15
mid = 0.1
shadows = 0.3
highlights = -0.2
contrast = 0.2
saturation = 0.15
bypass = false
disabled_groups = 10
style = 2
brightness = 0.05
dehaze = 0.25
hue = -12.0
color_boost = 0.2
lch = [0.05, -0.1, 0.15]
skin_softness = 0.3
skin_tone = -0.1
raw_denoise = 35
denoise = 0.4
sharpness = 1.2
quick_sharp = 0.15
mid_sharp = -0.05
clarity = 0.2
dynamic_tone = 0.45
grain = 0.3
grain_seed = 12345
negative = true
turns = 2
straighten = -3.2
perspective = [0.1, -0.05]
distortion = 0.15
vignette = -0.2
levels = [0.04, 0.06]
tone_ends = [-0.35, 0.4]
curves = [[0.02, -0.03, 0.04], [0.01, 0.0, -0.01], [0.0, 0.02, 0.0], [-0.02, 0.0, 0.02]]
smooth_curves = true
crop = [0.05, 0.06, 0.07, 0.08]
"#,
    );
    for i in 0..8 {
        if i == 0 {
            sample.push_str("\n[[edits.patches]]\nactive = true\nsource = [0.2, 0.2]\ntarget = [0.5, 0.5]\nradius = 0.05\n");
        } else {
            sample.push_str("\n[[edits.patches]]\nactive = false\nsource = [0.0, 0.0]\ntarget = [0.0, 0.0]\nradius = 0.0\n");
        }
    }
    for i in 0..8 {
        if i == 0 {
            sample.push_str("\n[[edits.local]]\nactive = true\nposition = [0.3, 0.7]\nradius = 0.18\nev = -0.5\nsaturation = 0.2\n");
        } else {
            sample.push_str("\n[[edits.local]]\nactive = false\nposition = [0.0, 0.0]\nradius = 0.0\nev = 0.0\nsaturation = 0.0\n");
        }
    }
    for i in 0..4 {
        if i == 0 {
            sample.push_str("\n[[edits.free_curves]]\nactive = true\ncount = 2\nnodes = [[0.25, 0.3], [0.75, 0.85], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]]\n");
        } else {
            sample.push_str("\n[[edits.free_curves]]\nactive = false\ncount = 0\nnodes = [[0.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]]\n");
        }
    }
    let edits = nefkon_core::recipe::decode_toml(sample.as_bytes()).unwrap();
    edits.validate().unwrap();
    assert_eq!(edits.rating, 4);
    assert_eq!(edits.label, 6);
    assert!(edits.protected);
    assert_eq!(edits.raw_denoise, 35);
    assert!(edits.smooth_curves);
    assert_eq!(edits.free_curves[0].count, 2);
    assert!(edits.local[0].active);
    assert!(edits.patches[0].active);
    let roundtrip = nefkon_core::recipe::encode_toml(edits).unwrap();
    assert_eq!(nefkon_core::recipe::decode_toml(&roundtrip).unwrap(), edits);
}

#[test]
fn android_native_controls_round_trip_and_reject_invalid() {
    use nefkon_core::recipe::{decode_toml, encode_toml};
    let recipe = r#"version = 2
[edits]
native_wb = 7
native_kelvin = 5100
native_picture = 12
native_process = 1
native_adl = 3
native_tint = 0.0
native_pc_contrast = 0.0
native_pc_saturation = -1.0
native_pc_brightness = 0.0
native_pc_hue = 0.0
native_pc_sharpness = 3.0
native_pc_clarity = 0.0
native_pc_mid_sharp = 0.0
native_flex_tone = [0,0,10,-5,0,0]
native_flex_mixer = [0,12,-5,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]
native_flex_grading = [359,10,-3,0,0,0,15,40,7]
native_flex_shared = [50,0]
native_nr = 3
native_dehaze = 0
native_portrait = [0.25,-0.5]
native_grain = [0,2]
ai_model = 1
ai_denoise = 50
"#;
    let edit = decode_toml(recipe.as_bytes()).unwrap();
    assert_eq!(edit.native_pc_contrast, Some(0.0));
    assert_eq!(edit.native_dehaze, Some(0));
    assert_eq!(edit.ai_denoise, 50);
    let roundtrip = decode_toml(&encode_toml(edit).unwrap()).unwrap();
    assert_eq!(edit, roundtrip);
    for invalid in [
        recipe.replace("359,10,-3", "360,10,-3"),
        recipe.replace("[0.25,-0.5]", "[0.13,-0.5]"),
        recipe.replace("native_dehaze = 0", "unknown_native = 0"),
    ] {
        assert!(decode_toml(invalid.as_bytes()).is_err());
    }
}

#[test]
#[ignore = "requires NEFKON_BENCH_NEF; benchmarks Android-sized preview on the host"]
fn android_sized_fast_preview_matches_previous_rgb16_path() {
    use nefkon_core::engine::{Mode, Registry};
    use std::time::Instant;
    let path = std::path::PathBuf::from(std::env::var_os("NEFKON_BENCH_NEF").unwrap());
    let registry = Registry::default();
    let prepared = registry
        .select(Mode::Independent, &path, &Edits::default())
        .unwrap()
        .prepare(&path, Quality::Preview(1280))
        .unwrap();
    let mut old = Vec::new();
    let mut new = Vec::new();
    for i in 0..20 {
        let e = Edits {
            ev: (i as f32 - 10.) / 5.,
            warmth: 0.1,
            tint: -0.1,
            turns: (i % 4) as u8,
            ..Default::default()
        };
        let time = Instant::now();
        let expected = DynamicImage::ImageRgb16(prepared.render(&e).unwrap()).into_rgb8();
        old.push(time.elapsed().as_secs_f64() * 1000.);
        let time = Instant::now();
        let (w, h, rgb, _) = prepared.render_display_rgb8(&e, 1280).unwrap();
        new.push(time.elapsed().as_secs_f64() * 1000.);
        assert_eq!((w, h), expected.dimensions());
        assert_eq!(rgb.as_flattened(), expected.as_raw());
    }
    old.sort_by(f64::total_cmp);
    new.sort_by(f64::total_cmp);
    println!(
        "Android-sized 1280 preview host only, 20 exact renders incl rotation: old RGB16+RGB8 p50={:.3}ms p95={:.3}ms; new RGB8+hist p50={:.3}ms p95={:.3}ms",
        old[9], old[18], new[9], new[18]
    );
    assert!(
        prepared
            .render_display_rgb8(
                &Edits {
                    contrast: 0.2,
                    ..Default::default()
                },
                1280
            )
            .is_none()
    );
}

#[test]
#[ignore = "requires host-generated Android JVM fixture in NEFKON_INTEROP_FIXTURE_DIR"]
fn actual_jvm_recipe_roundtrips_through_desktop_serializer() {
    let root = std::path::PathBuf::from(std::env::var_os("NEFKON_INTEROP_FIXTURE_DIR").unwrap());
    let input = std::fs::read(root.join("android-generated.toml")).unwrap();
    let e = nefkon_core::recipe::decode_toml(&input).unwrap();
    e.validate().unwrap();
    assert_eq!((e.rating, e.label, e.protected), (4, 6, true));
    assert_eq!((e.ev, e.warmth, e.wb_kelvin), (0.93, -0.25, 5200));
    assert_eq!(e.native_pc_contrast, Some(0.0));
    assert_eq!(e.native_tint, Some(0.0));
    assert_eq!(
        e.native_flex_grading,
        Some([359, 10, -3, 0, 0, 0, 15, 40, 7])
    );
    assert_eq!(e.native_flex_shared, Some([50, 0]));
    assert_eq!(e.crop, [0.05, 0.04, 0.07, 0.08]);
    let desktop = nefkon_core::recipe::encode_toml(e).unwrap();
    assert_eq!(nefkon_core::recipe::decode_toml(&desktop).unwrap(), e);
    std::fs::write(root.join("desktop-generated.toml"), desktop).unwrap();
    assert_eq!(
        std::fs::read(root.join("android-generated.toml")).unwrap(),
        input
    );
}

#[test]
fn android_color_management_profiles_embed_and_roundtrip_jpeg_and_tiff() {
    use image::Rgb;
    use nefkon_core::{
        Rgb16,
        color::{BuiltinRgb, Target, srgb_icc},
        decode::{RasterColor, raster},
        output::{Options, export_with},
    };

    let srgb = srgb_icc().unwrap();
    let srgb_target = Target::from_bytes(srgb.clone()).unwrap();
    assert_eq!(srgb_target.icc(), srgb.as_slice());

    // Build a deterministic 48x32 16-bit chart spanning saturated primaries, skin tones, and gray.
    let mut chart = Rgb16::new(48, 32);
    let swatches = [
        [58000u16, 12000, 12000], // saturated red
        [14000, 56000, 14000],    // saturated green
        [12000, 16000, 60000],    // saturated blue
        [52000, 38000, 30000],    // warm portrait skin
        [32768, 32768, 32768],    // neutral mid-gray
        [6000, 6000, 6000],       // deep shadow
    ];
    for (x, y, px) in chart.enumerate_pixels_mut() {
        let idx = ((x / 16) + (y / 16) * 3) as usize % swatches.len();
        *px = Rgb(swatches[idx]);
    }

    let dir = tempfile::tempdir().unwrap();

    // Verify Display P3 and Adobe RGB (1998) export to both 16-bit TIFF and JPEG with embedded ICC,
    // and round-trip back through NefKon's color-managed raster decoder within strict error bounds.
    for (name, builtin) in [
        ("display_p3", BuiltinRgb::DisplayP3),
        ("adobe_rgb", BuiltinRgb::AdobeRgb),
    ] {
        let target = builtin.target().unwrap();
        let mut converted = chart.clone();
        target.convert(&mut converted).unwrap();
        // Saturated sRGB red in a wider gamut (P3 / Adobe RGB) must have lower R code value.
        assert!(
            converted.get_pixel(4, 4)[0] < chart.get_pixel(4, 4)[0],
            "{name} should map sRGB red inward into wider gamut"
        );
        // Neutral mid-gray stays neutral.
        let gray = converted.get_pixel(20, 20);
        assert!(gray[0].abs_diff(gray[1]) <= 24 && gray[1].abs_diff(gray[2]) <= 24);

        let tif_path = dir.path().join(format!("{name}.tif"));
        export_with(
            &tif_path,
            converted.clone(),
            Some(target.icc().to_vec()),
            Options {
                jpeg_quality: 95,
                tiff8: false,
                lzw: true,
            },
        )
        .unwrap();
        let (redecoded, color) = raster(&tif_path, None).unwrap();
        assert_eq!(
            color,
            RasterColor::Converted,
            "{name} TIFF must carry a valid matrix ICC profile"
        );
        let back = redecoded.into_rgb16();
        let max_diff = chart
            .as_raw()
            .iter()
            .zip(back.as_raw())
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(
            max_diff <= 64,
            "{name} 16-bit TIFF ICC round-trip max 16-bit delta too high: {max_diff}"
        );

        let jpg_path = dir.path().join(format!("{name}.jpg"));
        export_with(
            &jpg_path,
            converted,
            Some(target.icc().to_vec()),
            Options {
                jpeg_quality: 96,
                tiff8: false,
                lzw: true,
            },
        )
        .unwrap();
        let (jpg_img, jpg_color) = raster(&jpg_path, None).unwrap();
        assert_eq!(
            jpg_color,
            RasterColor::Converted,
            "{name} JPEG must carry embedded APP2 ICC profile"
        );
        let jpg_back = jpg_img.into_rgb8();
        let orig_u8 = DynamicImage::ImageRgb16(chart.clone()).into_rgb8();
        let mae = orig_u8
            .as_raw()
            .iter()
            .zip(jpg_back.as_raw())
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum::<u64>() as f64
            / orig_u8.as_raw().len() as f64;
        assert!(
            mae < 3.0,
            "{name} JPEG ICC round-trip MAE too high: {mae:.3}"
        );
    }

    // Verify deterministic sRGB ICC export on JPEG.
    let srgb_jpg = dir.path().join("srgb.jpg");
    export_with(&srgb_jpg, chart, Some(srgb), Options::default()).unwrap();
    let (_, srgb_color) = raster(&srgb_jpg, None).unwrap();
    assert_eq!(srgb_color, RasterColor::Converted);
}

#[test]
fn android_local_geometry_matches_core_local_position_reference_vectors() {
    use nefkon_core::{recipe::decode_toml, render::local_position};

    // Case 1: Combined rotation + straighten + crop + perspective + distortion.
    let e1 = Edits {
        turns: 1,
        straighten: 7.5,
        crop: [0.10, 0.08, 0.12, 0.06],
        perspective: [0.20, -0.15],
        distortion: 0.25,
        ..Default::default()
    };
    let src1 = [0.35f32, 0.62f32];
    let disp1 = local_position(src1, &e1, 1.4, false).expect("case 1 forward");
    let back1 = local_position(disp1, &e1, 1.4, true).expect("case 1 inverse");
    assert!(
        (back1[0] - src1[0]).abs() < 1e-4,
        "case 1 x mismatch: {back1:?}"
    );
    assert!(
        (back1[1] - src1[1]).abs() < 1e-4,
        "case 1 y mismatch: {back1:?}"
    );
    println!("LOCAL_GEOM_CASE1 disp=({:.6}, {:.6})", disp1[0], disp1[1]);

    // Case 2: 270 deg turn + crop + CameraFit radial distortion decoded from v2 TOML.
    let curve_knots = (0..32)
        .map(|i| ((i as f32 / 32.0) * 65535.0).round() as u16)
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let toml_case2 = format!(
        "version = 2\n[edits]\nturns = 3\ncrop = [0.05, 0.10, 0.05, 0.05]\n[edits.camera_fit]\ntone = false\ngeometry = true\ncurve = [{curve_knots}]\nmatrix = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]\nradial = [0.02, 0.03, -0.01]\nhorizontal = 0.692\ncorner_ev = 0.0\n"
    );
    let e2 = decode_toml(toml_case2.as_bytes()).unwrap();
    let src2 = [0.28f32, 0.71f32];
    let disp2 = local_position(src2, &e2, 0.75, false).expect("case 2 forward");
    let back2 = local_position(disp2, &e2, 0.75, true).expect("case 2 inverse");
    assert!(
        (back2[0] - src2[0]).abs() < 1e-4,
        "case 2 x mismatch: {back2:?}"
    );
    assert!(
        (back2[1] - src2[1]).abs() < 1e-4,
        "case 2 y mismatch: {back2:?}"
    );
    println!("LOCAL_GEOM_CASE2 disp=({:.6}, {:.6})", disp2[0], disp2[1]);
}

#[test]
fn android_real_z30_sample_develop_denoise_cancel_and_p3_export() {
    use nefkon_core::{
        catalog::{ClonePatch, LocalPoint},
        color::{BuiltinRgb, srgb_icc},
        output::{Options, export_with},
    };
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/DSC_4301.NEF");
    if !sample.is_file() {
        return;
    }
    let mut edits = Edits {
        ev: 0.35,
        highlights: -0.35,
        shadows: 0.30,
        skin_tone: 0.10,
        skin_softness: 0.15,
        raw_denoise: 35,
        denoise: 0.20,
        turns: 1,
        crop: [0.05, 0.05, 0.05, 0.05],
        ..Default::default()
    };
    edits.local[0] = LocalPoint {
        active: true,
        position: [0.45, 0.55],
        radius: 0.18,
        ev: 0.25,
        saturation: 0.10,
    };
    edits.patches[0] = ClonePatch {
        active: true,
        source: [0.25, 0.25],
        target: [0.35, 0.35],
        radius: 0.05,
    };
    edits.validate().unwrap();

    let registry = nefkon_core::engine::Registry::default();
    let selection = registry
        .select(nefkon_core::engine::Mode::Independent, &sample, &edits)
        .unwrap();
    let prepared = selection.prepare(&sample, Quality::Preview(960)).unwrap();

    // Cooperative cancel predicate immediately aborts without panicking or leaking invalid state.
    let cancelled = prepared.render_controlled(&edits, &|| true);
    assert!(cancelled.is_err(), "expected cancelled preview render");

    // Full controlled render with cancel=false succeeds and produces real non-empty image.
    let rendered = prepared.render_controlled(&edits, &|| false).unwrap();
    assert!(rendered.width() > 300 && rendered.height() > 300);
    assert!(rendered.as_raw().iter().any(|&v| v > 1000));

    // Export both sRGB and Display P3 to a temp directory (never touches samples/).
    let dir = tempfile::tempdir().unwrap();
    let srgb_path = dir.path().join("z30_srgb.jpg");
    export_with(
        &srgb_path,
        rendered.clone(),
        Some(srgb_icc().unwrap()),
        Options::default(),
    )
    .unwrap();
    assert!(fs::metadata(&srgb_path).unwrap().len() > 4096);

    let p3 = BuiltinRgb::DisplayP3.target().unwrap();
    let mut p3_rgb = rendered;
    p3.convert(&mut p3_rgb).unwrap();
    let p3_path = dir.path().join("z30_p3.tif");
    export_with(
        &p3_path,
        p3_rgb,
        Some(p3.icc().to_vec()),
        Options {
            jpeg_quality: 95,
            tiff8: false,
            lzw: true,
        },
    )
    .unwrap();
    assert!(fs::metadata(&p3_path).unwrap().len() > 16384);
}
