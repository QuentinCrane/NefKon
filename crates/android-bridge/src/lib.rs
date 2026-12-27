//! Android's JVM owns the descriptors and bitmaps for the duration of each call.
#![cfg(target_os = "android")]

use nefkon_core::decode;
use std::{
    ffi::c_void,
    fs::File,
    io::{BufReader, Cursor, Read, Seek},
    os::fd::BorrowedFd,
    ptr,
};

type Handle = *mut c_void;

#[repr(C)]
#[derive(Default)]
struct Info {
    width: u32,
    height: u32,
    stride: u32,
    format: i32,
    flags: u32,
}

#[link(name = "jnigraphics")]
unsafe extern "C" {
    fn AndroidBitmap_getInfo(env: Handle, bitmap: Handle, info: *mut Info) -> i32;
    fn AndroidBitmap_lockPixels(env: Handle, bitmap: Handle, pixels: *mut Handle) -> i32;
    fn AndroidBitmap_unlockPixels(env: Handle, bitmap: Handle) -> i32;
}

// Returns the valid top-left rectangle as width << 16 | height. Zero means unsupported.
// SAFETY: JNI passes a writable, exclusively owned software bitmap and an open descriptor.
#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_decode(
    env: Handle,
    _receiver: Handle,
    fd: i32,
    bitmap: Handle,
    mode: i32,
) -> i32 {
    if fd < 0 || bitmap.is_null() {
        return 0;
    }
    std::panic::catch_unwind(|| {
        // Duplicating does not extend the Kotlin borrow or transfer its ownership.
        let Ok(owned) = (unsafe { BorrowedFd::borrow_raw(fd) }).try_clone_to_owned() else {
            return 0;
        };
        let mut input = BufReader::new(File::from(owned));
        // Some SAF providers serve a pipe. Bound sequential reads, even for corrupt files.
        if input.stream_position().is_err() {
            let mut prefix = Vec::new();
            let budget = if mode == 0 {
                320 * 1024
            } else {
                12 * 1024 * 1024
            };
            if input.take(budget).read_to_end(&mut prefix).is_err() {
                return 0;
            }
            let cursor = Cursor::new(prefix);
            let decoded = if mode == 0 {
                decode::small_raw_thumbnail_from(cursor)
            } else {
                decode::embedded_preview(cursor, mode == 2)
            };
            return decoded.map_or(0, |img| blit(env, bitmap, img));
        }
        let decoded = match mode {
            0 => decode::small_raw_thumbnail_from(input),
            1 | 2 => decode::embedded_preview(input, mode == 2),
            _ => return 0,
        };
        let Ok(image) = decoded else { return 0 };
        blit(env, bitmap, image)
    })
    .unwrap_or(0)
}

fn blit(env: Handle, bitmap: Handle, mut image: image::DynamicImage) -> i32 {
    let mut info = Info::default();
    if unsafe { AndroidBitmap_getInfo(env, bitmap, &mut info) } != 0
        || info.format != 1
        || !(1..=4096).contains(&info.width)
        || !(1..=4096).contains(&info.height)
        || info.stride < info.width * 4
    {
        return 0;
    }
    if image.width() > info.width || image.height() > info.height {
        image = image.thumbnail(info.width, info.height);
    }
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    if width == 0 || height == 0 {
        return 0;
    }
    let mut pixels = ptr::null_mut();
    // All fallible work happens before locking. Copy only the valid rectangle by stride.
    unsafe {
        if AndroidBitmap_lockPixels(env, bitmap, &mut pixels) != 0 {
            return 0;
        }
        for (y, row) in rgba.as_raw().chunks_exact(width as usize * 4).enumerate() {
            ptr::copy_nonoverlapping(
                row.as_ptr(),
                pixels.cast::<u8>().add(y * info.stride as usize),
                row.len(),
            );
        }
        if AndroidBitmap_unlockPixels(env, bitmap) != 0 {
            return 0;
        }
    }
    ((width << 16) | height) as i32
}

use image::{DynamicImage, codecs::jpeg::JpegEncoder};
use nefkon_core::{
    Result,
    catalog::Edits,
    engine::{Independent, Prepared, Provider, Quality},
    render,
};
use std::{
    io::{BufWriter, Write},
    path::Path,
    sync::Mutex,
};

enum Source {
    Sensor(Box<dyn Prepared>),
    Jpeg(DynamicImage),
}
impl Source {
    fn open(path: &Path, preview: bool) -> Result<Self> {
        if decode::is_raw(path) {
            let quality = if preview {
                Quality::Preview(1280)
            } else {
                Quality::Full
            };
            return Ok(Self::Sensor(Independent.prepare(path, quality)?));
        }
        let (w, h) = image::image_dimensions(path)?;
        if u64::from(w) * u64::from(h) > 64_000_000 {
            return Err("oversized JPEG".into());
        }
        let mut img = decode::preview(path)?;
        if preview && w.max(h) > 1280 {
            img = img.thumbnail(1280, 1280);
        }
        Ok(Self::Jpeg(img))
    }
    fn render(&self, edit: &Edits) -> Result<DynamicImage> {
        match self {
            Self::Sensor(raw) => Ok(DynamicImage::ImageRgb16(raw.render(edit)?)),
            Self::Jpeg(img) => render::adjust_rgb(img.clone(), edit),
        }
    }
}

// The ID is derived from the complete staged source. Never retain a Java reference.
static PREVIEW: Mutex<Option<(i64, Source)>> = Mutex::new(None);

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_develop(
    env: Handle,
    _receiver: Handle,
    fd: i32,
    id: i64,
    bitmap: Handle,
    out: i32,
    edge: i32,
    ev: f32,
    warmth: f32,
    tint: f32,
    shadows: f32,
    highlights: f32,
    contrast: f32,
    saturation: f32,
    clarity: f32,
    sharpness: f32,
    denoise: f32,
    turns: i32,
    style: i32,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    mid: f32,
    brightness: f32,
    dehaze: f32,
    color_boost: f32,
    dynamic_tone: f32,
    grain: f32,
    distortion: f32,
    vignette: f32,
    black: f32,
    white: f32,
    lightness: f32,
    chroma: f32,
    hue: f32,
    low: f32,
    medium: f32,
    high: f32,
) -> i32 {
    std::panic::catch_unwind(|| -> Result<i32> {
        let edit = Edits {
            ev,
            warmth,
            tint,
            shadows,
            highlights,
            contrast,
            saturation,
            clarity,
            sharpness,
            denoise,
            turns: turns.try_into()?,
            style: style.try_into()?,
            crop: [left, top, right, bottom],
            mid,
            brightness,
            dehaze,
            color_boost,
            dynamic_tone,
            grain,
            distortion,
            vignette,
            tone_ends: [black, white],
            lch: [lightness, chroma, hue],
            curves: [[low, medium, high], [0.; 3], [0.; 3], [0.; 3]],
            ..Default::default()
        };
        edit.validate()?;
        let mut slot = PREVIEW.lock().unwrap_or_else(|e| e.into_inner());
        if fd < 0 {
            *slot = None;
            return Ok(0);
        }
        // Only Kotlin's complete, immutable private copies enter the mmap-based engine.
        let path = std::fs::read_link(format!("/proc/self/fd/{fd}"))?;
        if out == -2 {
            if bitmap.is_null() {
                return Ok(0);
            }
            *slot = None;
            let source = Source::open(&path, false)?;
            let image = source.render(&edit)?;
            drop(source);
            let (w, h) = (image.width(), image.height());
            let x = ((edge as u32 >> 16) as f32 / 10000.0 * w as f32) as u32;
            let y = ((edge as u32 & 65535) as f32 / 10000.0 * h as f32) as u32;
            let region = image.crop_imm(
                x.saturating_sub(640).min(w.saturating_sub(1280)),
                y.saturating_sub(640).min(h.saturating_sub(1280)),
                w.min(1280),
                h.min(1280),
            );
            return Ok(blit(env, bitmap, region));
        }
        if out < 0 {
            if bitmap.is_null() {
                return Ok(0);
            }
            if slot.as_ref().is_none_or(|(key, _)| *key != id) {
                *slot = None;
                *slot = Some((id, Source::open(&path, true)?));
            }
            return Ok(blit(env, bitmap, slot.as_ref().unwrap().1.render(&edit)?));
        }
        *slot = None;
        let source = Source::open(&path, false)?;
        let mut img = source.render(&edit)?;
        drop(source);
        if edge > 0 && img.width().max(img.height()) > edge as u32 {
            img = img.thumbnail(edge as u32, edge as u32);
        }
        let rgb = img.into_rgb8();
        // Kotlin owns the private output file and only publishes a verified JPEG.
        let owned = unsafe { BorrowedFd::borrow_raw(out) }.try_clone_to_owned()?;
        let mut writer = BufWriter::new(File::from(owned));
        JpegEncoder::new_with_quality(&mut writer, 95).encode_image(&rgb)?;
        writer.flush()?;
        writer.get_ref().sync_all()?;
        Ok(1)
    })
    .ok()
    .and_then(|r| r.ok())
    .unwrap_or(0)
}
