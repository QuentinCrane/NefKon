//! Borrow cached neutral sRGB raster rows until the JNI bitmap copy completes.
//! Do not change prepared source ownership, resize or color-management behavior.
use image::{DynamicImage, metadata::Cicp};
use nefkon_core::catalog::Edits;

pub(super) enum Rows<'a> {
    Rgb8(u32, u32, &'a [[u8; 3]]),
    Rgb16(u32, u32, &'a [[u16; 3]]),
}

pub(super) fn view<'a>(source: &'a DynamicImage, edit: &Edits) -> Option<Rows<'a>> {
    edit.validate().ok()?;
    if edit.independent_effective().appearance() != Edits::default()
        || source.color_space() != Cicp::SRGB
    {
        return None;
    }
    let (w, h) = (source.width(), source.height());
    let count = (w as usize).checked_mul(h as usize)?;
    if !(1..=1280).contains(&w) || !(1..=1280).contains(&h) {
        return None;
    }
    match source {
        DynamicImage::ImageRgb8(img) if img.as_raw().len() == count * 3 => {
            Some(Rows::Rgb8(w, h, img.as_raw().as_chunks::<3>().0))
        }
        DynamicImage::ImageRgb16(img) if img.as_raw().len() == count * 3 => {
            Some(Rows::Rgb16(w, h, img.as_raw().as_chunks::<3>().0))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::preview_pixels::{copy_rows, rgba8, rgba16};
    use super::*;
    use image::{ImageBuffer, Rgb, Rgba, metadata::CicpColorPrimaries};
    use nefkon_core::{mask_assets::MaskAssets, render};

    fn source(w: u32, h: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(ImageBuffer::from_fn(w, h, |x, y| {
            Rgb([(x * 17 + y * 3) as u8, (x + y * 9) as u8, (x ^ y) as u8])
        }))
    }
    fn output(src: &DynamicImage, edit: &Edits) -> Option<Vec<u8>> {
        let rows = view(src, edit)?;
        let stride = src.width() as usize * 4 + 12;
        let mut bytes = vec![99; stride * src.height() as usize];
        let good = match rows {
            Rows::Rgb8(w, h, p) => copy_rows(p, w as usize, h as usize, stride, &mut bytes, rgba8),
            Rows::Rgb16(w, h, p) => {
                copy_rows(p, w as usize, h as usize, stride, &mut bytes, rgba16)
            }
        };
        good.then_some(bytes)
    }
    #[test]
    fn borrowed_rows_match_original_preview_exactly() {
        for (w, h) in [(1, 1), (35, 71), (1280, 853), (733, 1280)] {
            let a = source(w, h);
            // Non-multiple-of-257 RGB16 values exercise original rounding.
            let b = DynamicImage::ImageRgb16(ImageBuffer::from_fn(w, h, |x, y| {
                Rgb([
                    (x * 123 + y * 41) as u16,
                    (x * 7 + y * 213) as u16,
                    (x * 953 + y * 81) as u16,
                ])
            }));
            for src in [&a, &b] {
                for edit in [
                    Edits::default(),
                    Edits {
                        rating: 4,
                        label: 1,
                        protected: true,
                        ..Default::default()
                    },
                    Edits {
                        bypass: true,
                        ev: 1.3,
                        turns: 1,
                        ..Default::default()
                    },
                ] {
                    let expected =
                        render::adjust_rgb_with_assets(src.clone(), &edit, &MaskAssets::default())
                            .unwrap()
                            .into_rgb16();
                    let stride = w as usize * 4 + 12;
                    let mut bytes = vec![99; stride * h as usize];
                    assert!(copy_rows(
                        expected.as_raw().as_chunks::<3>().0,
                        w as usize,
                        h as usize,
                        stride,
                        &mut bytes,
                        rgba16
                    ));
                    assert_eq!(Some(bytes), output(src, &edit));
                }
            }
        }
    }
    #[test]
    fn unknown_color_non_neutral_invalid_or_unbounded_use_old_path() {
        let src = source(10, 10);
        for edit in [
            Edits {
                ev: 0.1,
                ..Default::default()
            },
            Edits {
                turns: 1,
                ..Default::default()
            },
            Edits {
                monochrome: true,
                ..Default::default()
            },
            Edits {
                bypass: true,
                ev: f32::NAN,
                ..Default::default()
            },
        ] {
            assert!(view(&src, &edit).is_none());
        }
        let mut wide = src.clone();
        let mut cicp = Cicp::SRGB;
        cicp.primaries = CicpColorPrimaries::Rgb2020;
        wide.set_color_space(cicp).unwrap();
        assert!(view(&wide, &Edits::default()).is_none());
        assert!(view(&source(1281, 1), &Edits::default()).is_none());
        let rgba =
            DynamicImage::ImageRgba8(ImageBuffer::from_pixel(10, 10, Rgba([25, 50, 80, 128])));
        assert!(view(&rgba, &Edits::default()).is_none());
    }
}
