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
