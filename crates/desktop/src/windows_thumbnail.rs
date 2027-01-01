//! Narrow WIC scaled JPEG thumbnail fast path. Unsupported or color-managed
//! images must continue through the application's existing accurate decoder.
use std::{
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    os::windows::io::AsRawHandle,
    path::Path,
};
use windows::{
    Win32::{
        Graphics::Imaging::*,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
    },
    core::Interface,
};

struct Apartment;
impl Apartment {
    fn enter() -> Option<Self> {
        // SAFETY: Initialize COM on this worker thread; only successful calls
        // (including S_FALSE) receive a matching CoUninitialize in Drop.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        }
        Some(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

// Only parse a bounded EXIF segment, never follow arbitrary nested metadata.
// Accept explicitly sRGB EXIF and all eight standard orientation values.
fn exif_meta(t: &[u8]) -> Option<u8> {
    let little = match t.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16at = |i: usize| {
        let x: [u8; 2] = t.get(i..i.checked_add(2)?)?.try_into().ok()?;
        Some(if little {
            u16::from_le_bytes(x)
        } else {
            u16::from_be_bytes(x)
        })
    };
    let u32at = |i: usize| {
        let x: [u8; 4] = t.get(i..i.checked_add(4)?)?.try_into().ok()?;
        Some(if little {
            u32::from_le_bytes(x)
        } else {
            u32::from_be_bytes(x)
        })
    };
    if u16at(2)? != 42 {
        return None;
    }
    let ifd0 = u32at(4)? as usize;
    let entry = |ifd: usize, tag: u16| -> Option<Option<usize>> {
        let count = usize::from(u16at(ifd)?);
        let begin = ifd.checked_add(2)?;
        t.get(begin..begin.checked_add(count.checked_mul(12)?)?)?;
        let mut found = None;
        for n in 0..count {
            let at = begin + n * 12;
            if u16at(at)? == tag {
                if found.is_some() {
                    return None;
                }
                found = Some(at);
            }
        }
        Some(found)
    };
    let orientation = match entry(ifd0, 0x0112)? {
        Some(a) => {
            if u16at(a + 2)? != 3 || u32at(a + 4)? != 1 {
                return None;
            }
            u16at(a + 8)?
        }
        None => 1,
    };
    if !(1..=8).contains(&orientation) {
        return None;
    }
    let exif = entry(ifd0, 0x8769)??;
    if u16at(exif + 2)? != 4 || u32at(exif + 4)? != 1 {
        return None;
    }
    let color = entry(u32at(exif + 8)? as usize, 0xa001)??;
    if u16at(color + 2)? != 3 || u32at(color + 4)? != 1 || u16at(color + 8)? != 1 {
        return None;
    }
    Some(orientation as u8)
}
// Inspect JPEG markers before SOS without loading compressed image or full raster.
// Unknown color metadata (including ICC/Adobe/Photoshop/XMP) falls back.
fn jpeg_meta(mut r: impl Read) -> Option<u8> {
    fn byte(r: &mut impl Read) -> Option<u8> {
        let mut b = [0];
        r.read_exact(&mut b).ok()?;
        Some(b[0])
    }
    if byte(&mut r)? != 0xff || byte(&mut r)? != 0xd8 {
        return None;
    }
    let mut orientation = None;
    let mut jfif = false;
    let mut baseline = false;
    // Naked baseline YCbCr has the same untagged sRGB working interpretation
    // as the ordinary raster path. Never infer this for an unknown APP segment.
    let mut bare = true;
    let mut bytes = 2usize;
    for _ in 0..1024 {
        if byte(&mut r)? != 0xff {
            return None;
        }
        let mut m = byte(&mut r)?;
        while m == 0xff {
            bytes = bytes.checked_add(1)?;
            if bytes > 4 * 1024 * 1024 {
                return None;
            }
            m = byte(&mut r)?;
        }
        if m == 0xda {
            return if baseline && (jfif || orientation.is_some() || bare) {
                Some(orientation.unwrap_or(1))
            } else {
                None
            };
        }
        if m == 0 || m == 0xd8 || m == 0xd9 || m == 1 || (0xd0..=0xd7).contains(&m) {
            return None;
        }
        let mut n = [0; 2];
        r.read_exact(&mut n).ok()?;
        let len = usize::from(u16::from_be_bytes(n)).checked_sub(2)?;
        bytes = bytes.checked_add(len + 4)?;
        if bytes > 4 * 1024 * 1024 {
            return None;
        }
        let mut segment = vec![0; len];
        r.read_exact(&mut segment).ok()?;
        if !matches!(m, 0xdb | 0xc4 | 0xdd | 0xc0) {
            bare = false;
        }
        match m {
            0xe0 => {
                if segment.starts_with(b"JFIF\0") {
                    jfif = true;
                } else if !segment.starts_with(b"JFXX\0") {
                    return None;
                }
            }
            0xe1 => {
                if orientation.is_some() {
                    return None;
                }
                orientation = Some(exif_meta(segment.strip_prefix(b"Exif\0\0")?)?);
            }
            0xe2 | 0xed | 0xee => return None,
            0xc0 => {
                if baseline || segment.len() != 15 || segment[0] != 8 || segment[5] != 3 {
                    return None;
                }
                bare &= [segment[6], segment[9], segment[12]] == [1, 2, 3];
                baseline = true;
            }
            0xc1..=0xcf if !matches!(m, 0xc4 | 0xc8 | 0xcc) => return None,
            _ => {}
        }
    }
    None
}

fn fit(w: u32, h: u32, max: [u32; 2]) -> Option<[u32; 2]> {
    if w == 0 || h == 0 || max[0] == 0 || max[1] == 0 {
        return None;
    }
    let scale = (f64::from(max[0]) / f64::from(w))
        .min(f64::from(max[1]) / f64::from(h))
        .min(1.);
    Some([
        (f64::from(w) * scale).round().max(1.) as u32,
        (f64::from(h) * scale).round().max(1.) as u32,
    ])
}
fn buf(w: u32, h: u32, channels: u32) -> Option<Vec<u8>> {
    let n = w.checked_mul(h)?.checked_mul(channels)? as usize;
    if n > 64 * 1024 * 1024 {
        return None;
    }
    let mut b = Vec::new();
    b.try_reserve_exact(n).ok()?;
    b.resize(n, 0);
    Some(b)
}
fn orient_bgr(input: &[u8], w: u32, h: u32, o: u8) -> Option<([usize; 2], Vec<u8>)> {
    let (dw, dh) = if o >= 5 { (h, w) } else { (w, h) };
    let mut out = buf(dw, dh, 4)?;
    for y in 0..h {
        for x in 0..w {
            let (xx, yy) = match o {
                1 => (x, y),
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (h - 1 - y, x),
                7 => (h - 1 - y, w - 1 - x),
                8 => (y, w - 1 - x),
                _ => return None,
            };
            let i = ((y * w + x) * 3) as usize;
            let j = ((yy * dw + xx) * 4) as usize;
            let p = input.get(i..i + 3)?;
            out[j..j + 4].copy_from_slice(&[p[2], p[1], p[0], 255]);
        }
    }
    Some(([dw as usize, dh as usize], out))
}

/// JPEG-only native scaled decode: explicit sRGB, JFIF, or unmarked baseline
/// YCbCr with conventional component IDs. All
/// other formats, ICC-tagged/ambiguous metadata, unsupported transforms and
/// errors return None. Caller must fall back to its regular decoder.
pub fn raster_thumbnail(path: &Path, max: [u32; 2]) -> Option<([usize; 2], Vec<u8>)> {
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"))
    {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let orientation = jpeg_meta(BufReader::new(&mut file))?;
    file.seek(SeekFrom::Start(0)).ok()?;
    let _com = Apartment::enter()?;
    // SAFETY: all COM interfaces live on this thread, released before _com;
    // input handle remains owned/open for decoder lifetime. We allocate only
    // its native scaled pixel output below; source dimensions/buffers bounded.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let decoder = factory
            .CreateDecoderFromFileHandle(
                file.as_raw_handle() as usize,
                &GUID_VendorMicrosoft,
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        if decoder.GetContainerFormat().ok()? != GUID_ContainerFormatJpeg
            || decoder.GetFrameCount().ok()? != 1
        {
            return None;
        }
        if decoder.GetDecoderInfo().ok()?.GetCLSID().ok()? != CLSID_WICJpegDecoder {
            return None;
        }
        let frame = decoder.GetFrame(0).ok()?;
        // Defend against any embedded profile overlooked by the header parser.
        let mut contexts = [Some(factory.CreateColorContext().ok()?)];
        let mut count = 0;
        match frame.GetColorContexts(&mut contexts, &mut count) {
            Ok(()) if count == 0 => {}
            Ok(()) if count == 1 => {
                let context = contexts[0].as_ref()?;
                if context.GetType().ok()? != WICColorContextExifColorSpace
                    || context.GetExifColorSpace().ok()? != 1
                {
                    return None;
                }
            }
            // Some WIC versions report no color context as unsupported operation.
            // Header parser has already rejected ICC and ambiguous EXIF color.
            Err(e) if e.code().0 == 0x88982f81u32 as i32 => {}
            _ => return None,
        }
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        if frame.GetPixelFormat().ok()? != GUID_WICPixelFormat24bppBGR {
            return None;
        }
        let bound = if orientation >= 5 {
            [max[1], max[0]]
        } else {
            max
        };
        let [tw, th] = fit(w, h, bound)?;
        let native: IWICBitmapSourceTransform = frame.cast().ok()?;
        let (mut sw, mut sh) = (tw, th);
        native.GetClosestSize(&mut sw, &mut sh).ok()?;
        if sw < tw || sh < th {
            sw = tw.saturating_mul(2).min(w);
            sh = th.saturating_mul(2).min(h);
            native.GetClosestSize(&mut sw, &mut sh).ok()?;
        }
        if sw < tw || sh < th || sw > w || sh > h {
            return None;
        }
        // No full-resolution allocation for substantially larger photographs.
        if sw == w && sh == h && (w > tw.saturating_mul(2) || h > th.saturating_mul(2)) {
            return None;
        }
        #[cfg(test)]
        eprintln!("WIC source {w}x{h}, native scale {sw}x{sh}, final {tw}x{th}");
        let mut fmt = GUID_WICPixelFormat24bppBGR;
        native.GetClosestPixelFormat(&mut fmt).ok()?;
        if fmt != GUID_WICPixelFormat24bppBGR {
            return None;
        }
        let stride = sw.checked_mul(3)?;
        let mut scaled = buf(sw, sh, 3)?;
        native
            .CopyPixels(
                std::ptr::null(),
                sw,
                sh,
                &fmt,
                WICBitmapTransformRotate0,
                stride,
                &mut scaled,
            )
            .ok()?;
        if (sw, sh) == (tw, th) {
            return orient_bgr(&scaled, tw, th, orientation);
        }
        let bitmap = factory
            .CreateBitmapFromMemory(sw, sh, &fmt, stride, &scaled)
            .ok()?;
        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&bitmap, tw, th, WICBitmapInterpolationModeFant)
            .ok()?;
        let mut small = buf(tw, th, 3)?;
        scaler
            .CopyPixels(std::ptr::null(), tw.checked_mul(3)?, &mut small)
            .ok()?;
        orient_bgr(&small, tw, th, orientation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn make_exif(o: u16, c: u16) -> Vec<u8> {
        let mut t = b"Exif\0\0II\x2A\0\x08\0\0\0".to_vec();
        t.extend(2u16.to_le_bytes());
        let mut tag = |id: u16, ty: u16, val: u32| {
            t.extend(id.to_le_bytes());
            t.extend(ty.to_le_bytes());
            t.extend(1u32.to_le_bytes());
            t.extend(val.to_le_bytes());
        };
        tag(0x112, 3, o as u32);
        tag(0x8769, 4, 38);
        t.extend(0u32.to_le_bytes());
        t.extend(1u16.to_le_bytes());
        t.extend(0xa001u16.to_le_bytes());
        t.extend(3u16.to_le_bytes());
        t.extend(1u32.to_le_bytes());
        t.extend((c as u32).to_le_bytes());
        t.extend(0u32.to_le_bytes());
        t
    }
    fn app(j: &[u8], m: u8, body: &[u8]) -> Vec<u8> {
        let mut a = j[..2].to_vec();
        a.extend([0xff, m]);
        a.extend(((body.len() + 2) as u16).to_be_bytes());
        a.extend(body);
        a.extend(&j[2..]);
        a
    }
    #[test]
    fn scaled_wic_jpeg_srgb_orientation_and_icc_fallback() {
        let mut pixels = vec![0; 1200 * 800 * 3];
        for y in 0..800 {
            for x in 0..1200 {
                let i = (y * 1200 + x) * 3;
                pixels[i..i + 3].copy_from_slice(if y < 400 {
                    if x < 600 {
                        &[240, 20, 15]
                    } else {
                        &[20, 240, 15]
                    }
                } else if x < 600 {
                    &[15, 20, 240]
                } else {
                    &[240, 240, 15]
                });
            }
        }
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 95)
            .encode(&pixels, 1200, 800, image::ExtendedColorType::Rgb8)
            .unwrap();
        let p = std::env::temp_dir().join(format!(
            "nefkon-wic-test-{}-{}.jpg",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&p, &jpeg).unwrap();
        assert_eq!(jpeg_meta(jpeg.as_slice()), Some(1));
        let ([w, h], rgba) = raster_thumbnail(&p, [200, 140]).expect("WIC native untagged JPEG");
        assert_eq!([w, h], [200, 133]);
        assert_eq!(rgba.len(), w * h * 4);
        if jpeg.get(2..4) == Some(&[0xff, 0xe0]) {
            // Strip only JFIF, preserving the encoded coefficients and all
            // actual image data. The native result must be exactly identical.
            let length = u16::from_be_bytes(jpeg[4..6].try_into().unwrap()) as usize;
            assert!(jpeg[6..].starts_with(b"JFIF\0"));
            let mut naked = jpeg[..2].to_vec();
            naked.extend(&jpeg[4 + length..]);
            assert_eq!(jpeg_meta(naked.as_slice()), Some(1));
            std::fs::write(&p, &naked).unwrap();
            assert_eq!(
                raster_thumbnail(&p, [200, 140]),
                Some(([w, h], rgba.clone()))
            );
            std::fs::write(&p, app(&naked, 0xe3, b"unknown marker")).unwrap();
            assert!(raster_thumbnail(&p, [200, 140]).is_none());
        } else {
            panic!("fixture JPEG must include JFIF to test stripping");
        }
        let color = |data: &[u8], w: usize, x: usize, y: usize| {
            data[(y * w + x) * 4..(y * w + x) * 4 + 4].to_vec()
        };
        assert!(color(&rgba, w, 20, 20)[0] > 220);
        assert!(color(&rgba, w, w - 20, h - 20)[1] > 220);
        for o in 1..=8 {
            let exif = make_exif(o, 1);
            assert_eq!(exif_meta(&exif[6..]), Some(o as u8));
            let j = app(&jpeg, 0xe1, &exif);
            std::fs::write(&p, &j).unwrap();
            let ([w, h], rgba) =
                raster_thumbnail(&p, [200, 140]).expect("sRGB EXIF native thumbnail");
            let d = if o >= 5 { [93, 140] } else { [200, 133] };
            assert_eq!([w, h], d);
            assert_eq!(rgba.len(), w * h * 4);
            assert!(rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
            let corner = color(&rgba, w, 15, 15);
            let expected = match o {
                1 | 5 => [240, 20, 15],
                2 | 8 => [20, 240, 15],
                3 | 7 => [240, 240, 15],
                4 | 6 => [15, 20, 240],
                _ => unreachable!(),
            };
            for i in 0..3 {
                assert!(
                    corner[i].abs_diff(expected[i]) < 12,
                    "o={o} corner={corner:?}"
                );
            }
        }
        std::fs::write(&p, app(&jpeg, 0xe2, b"ICC_PROFILE\0\x01\x01custom")).unwrap();
        assert!(raster_thumbnail(&p, [200, 140]).is_none());
        std::fs::write(&p, app(&jpeg, 0xe1, &make_exif(1, 65535))).unwrap();
        assert!(raster_thumbnail(&p, [200, 140]).is_none());
        std::fs::remove_file(p).unwrap();
    }
    #[test]
    fn odd_and_thin_jpeg_dimensions_are_bounded_or_fallback() {
        let p = std::env::temp_dir().join(format!(
            "nefkon-wic-odd-{}-{}.jpg",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        for (w, h) in [
            (601, 401),
            (801, 1201),
            (1, 4097),
            (4097, 1),
            (7, 11),
            (1, 1),
        ] {
            let mut jpeg = Vec::new();
            let pixels = vec![128; w as usize * h as usize * 3];
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90)
                .encode(&pixels, w, h, image::ExtendedColorType::Rgb8)
                .unwrap();
            std::fs::write(&p, &jpeg).unwrap();
            let actual = raster_thumbnail(&p, [200, 140]);
            if let Some(([a, b], rgba)) = actual {
                let [ew, eh] = fit(w, h, [200, 140]).unwrap();
                assert_eq!([a, b], [ew as usize, eh as usize]);
                assert_eq!(rgba.len(), a * b * 4);
                assert!(
                    rgba.as_chunks::<4>()
                        .0
                        .iter()
                        .all(|p| p[3] == 255 && p[..3].iter().all(|c| c.abs_diff(128) <= 3))
                );
            } else {
                // Extremely thin/small inputs are permitted to fall back if WIC
                // cannot return exact supported native scaling. Ordinary odd sizes should work.
                assert!(w < 8 || h < 8, "ordinary odd dimensions rejected {w}x{h}");
                let decoded = image::open(&p).unwrap();
                assert_eq!([decoded.width(), decoded.height()], [w, h]);
            }
        }
        std::fs::remove_file(p).unwrap();
    }
    #[test]
    #[ignore = "local synthetic 24 MP timing comparison"]
    fn scaled_wic_jpeg_24mp_timing() {
        use std::time::Instant;
        let (w, h) = (6000u32, 4000u32);
        let mut pixels = vec![0; (w * h * 3) as usize];
        for (i, p) in pixels.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            p.copy_from_slice(&[
                ((x / 17 + y / 7) % 256) as u8,
                ((y / 13 + x / 19) % 256) as u8,
                ((x / 11 + y / 23) % 256) as u8,
            ]);
        }
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90)
            .encode(&pixels, w, h, image::ExtendedColorType::Rgb8)
            .unwrap();
        drop(pixels);
        let p = std::env::temp_dir().join(format!(
            "nefkon-wic-timing-{}-{}.jpg",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&p, &jpeg).unwrap();
        eprintln!("synthetic JPEG compressed bytes={}", jpeg.len());
        drop(jpeg);
        for _ in 0..3 {
            let t = Instant::now();
            let ([a, b], rgba) = raster_thumbnail(&p, [200, 140]).unwrap();
            let wic = t.elapsed();
            let t = Instant::now();
            let raster = image::open(&p).unwrap().thumbnail(200, 140);
            let full = t.elapsed();
            assert_eq!([a, b], [raster.width() as usize, raster.height() as usize]);
            assert_eq!(rgba.len(), a * b * 4);
            eprintln!(
                "WIC_ms={:.3} full_decode_thumbnail_ms={:.3}",
                wic.as_secs_f64() * 1000.,
                full.as_secs_f64() * 1000.
            );
        }
        std::fs::remove_file(p).unwrap();
    }
    #[test]
    fn naked_baseline_jpeg_requires_standard_components_and_no_unknown_metadata() {
        // SOI, DQT, conventional baseline SOF0, SOS are sufficient for the
        // header guard; actual pixel validity is still checked by WIC.
        let mut raw = vec![0xff, 0xd8, 0xff, 0xdb, 0, 3, 0];
        raw.extend([
            0xff, 0xc0, 0, 17, 8, 0, 16, 0, 16, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0, 0xff, 0xda,
        ]);
        assert_eq!(jpeg_meta(raw.as_slice()), Some(1));
        assert!(jpeg_meta(app(&raw, 0xe3, b"unknown profile").as_slice()).is_none());
        assert!(jpeg_meta(app(&raw, 0xe2, b"ICC_PROFILE\0").as_slice()).is_none());
        assert!(jpeg_meta(app(&raw, 0xee, b"Adobe").as_slice()).is_none());
        let sof = 7 + 4;
        raw[sof + 6] = b'R';
        raw[sof + 9] = b'G';
        raw[sof + 12] = b'B';
        assert!(jpeg_meta(raw.as_slice()).is_none());
    }
}
