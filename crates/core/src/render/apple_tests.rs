use super::*;
use image::metadata::Orientation;

#[test]
fn display_boundaries_follow_the_rgb16_renderer() {
    let cuts = display_cuts();
    assert_eq!(cuts[0], 0.);
    for (i, &cut) in cuts.iter().enumerate().skip(1) {
        for bits in cut.to_bits() - 128..=cut.to_bits() + 128 {
            let v = f32::from_bits(bits);
            assert_eq!(
                (usize::from(srgb(v)) + 128) / 257,
                if v < cut { i - 1 } else { i }
            );
        }
    }
}

#[test]
fn metal_eligibility_excludes_spatial_and_cross_channel_edits() {
    let rgb = LinearRgb {
        orientation: Orientation::NoTransforms,
        width: 1,
        height: 1,
        pixels: vec![[0.; 3]].into(),
    };
    for edit in [
        Edits {
            contrast: 0.2,
            ..Default::default()
        },
        Edits {
            sharpness: 0.2,
            ..Default::default()
        },
        Edits {
            turns: 1,
            ..Default::default()
        },
        Edits {
            crop: [0.1; 4],
            ..Default::default()
        },
        Edits {
            ev: f32::NAN,
            ..Default::default()
        },
    ] {
        assert!(rgb.display_input(&edit).is_none());
    }
}

#[test]
#[ignore = "requires an Apple GPU"]
fn metal_matches_oriented_rgb16_at_rounding_edges() {
    let cuts = display_cuts();
    let values: Vec<_> = cuts
        .iter()
        .skip(1)
        .flat_map(|cut| [cut.next_down(), *cut, cut.next_up()])
        .chain([-0.2, -0., 0., 0.0031308, 1., 1.7])
        .collect();
    let (width, height) = (795, 413);
    let pixels = (0..width * height)
        .map(|i| {
            let x = i as usize;
            [
                values[x % values.len()],
                ((x * 31) % 65536) as f32 / 65535.,
                values[(x * 73 + 11) % values.len()],
            ]
        })
        .collect();
    let mut rgb = LinearRgb {
        orientation: Orientation::NoTransforms,
        width,
        height,
        pixels,
    };
    let mut gpu = nefkon_apple::MetalPreview::new(&rgb.pixels, [width, height]).unwrap();
    for o in 1..=8 {
        rgb.orientation = Orientation::from_exif(o).unwrap();
        for e in [
            Edits::default(),
            Edits {
                ev: 0.37,
                warmth: 0.12,
                wb_kelvin: 4200,
                tint: -0.27,
                ..Default::default()
            },
            Edits {
                ev: -4.7,
                tint: 0.75,
                wb_preset: 7,
                wb_kelvin: 9200,
                ..Default::default()
            },
            Edits {
                ev: 5.,
                ..Default::default()
            },
        ] {
            let input = rgb.display_input(&e).unwrap();
            let got = gpu
                .render(input.cuts, input.gains, input.orientation)
                .unwrap();
            let expected =
                image::DynamicImage::ImageRgb16(rgb.render_edits(&e).unwrap()).into_rgba8();
            let mismatch = got.iter().zip(expected.as_raw()).position(|(a, b)| a != b);
            assert_eq!(got.len(), expected.len());
            assert_eq!(mismatch, None, "orientation {o}, EV {}", e.ev);
        }
    }
}
