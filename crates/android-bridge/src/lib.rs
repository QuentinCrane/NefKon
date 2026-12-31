//! Android's JVM owns the descriptors and bitmaps for the duration of each call.
#![cfg(target_os = "android")]
mod preview_lru;
mod preview_pixels;
use preview_lru::PreviewLru;

use image::{DynamicImage, ImageReader};
use nefkon_core::{
    Result, Rgb16, calibration,
    catalog::Edits,
    decode,
    engine::{Mode, Prepared, Quality, Registry},
    output, photo, recipe, render, xmp,
};
use std::{
    ffi::c_void,
    fmt::Write as _,
    fs::File,
    io::{BufRead, BufReader, Cursor, Read, Seek},
    os::fd::BorrowedFd,
    path::Path,
    ptr,
    sync::Mutex,
};

type Handle = *mut c_void;

// Verified against NDK 28.2.13676358 jni.h (struct JNINativeInterface, 233 entries).
const JNI_EXCEPTION_CLEAR: usize = 17;
const JNI_GET_ARRAY_LENGTH: usize = 171;
const JNI_NEW_BYTE_ARRAY: usize = 176;
const JNI_GET_BYTE_ARRAY_REGION: usize = 200;
const JNI_SET_BYTE_ARRAY_REGION: usize = 208;
const JNI_EXCEPTION_CHECK: usize = 228;

unsafe fn jni_vtable(env: Handle) -> *const *const c_void {
    unsafe { *(env as *const *const *const c_void) }
}

unsafe fn jni_clear_if_exception(env: Handle) -> bool {
    unsafe {
        let table = jni_vtable(env);
        let check: unsafe extern "system" fn(Handle) -> u8 =
            std::mem::transmute(*table.add(JNI_EXCEPTION_CHECK));
        if check(env) != 0 {
            let clear: unsafe extern "system" fn(Handle) =
                std::mem::transmute(*table.add(JNI_EXCEPTION_CLEAR));
            clear(env);
            true
        } else {
            false
        }
    }
}

unsafe fn jni_read_bytes(env: Handle, array: Handle, max_len: usize) -> Option<Vec<u8>> {
    if env.is_null() || array.is_null() {
        return None;
    }
    unsafe {
        let table = jni_vtable(env);
        let get_len: unsafe extern "system" fn(Handle, Handle) -> i32 =
            std::mem::transmute(*table.add(JNI_GET_ARRAY_LENGTH));
        let len = get_len(env, array);
        if jni_clear_if_exception(env) || len < 0 || (len as usize) > max_len {
            return None;
        }
        let mut buf = vec![0u8; len as usize];
        if len > 0 {
            let get_region: unsafe extern "system" fn(Handle, Handle, i32, i32, *mut u8) =
                std::mem::transmute(*table.add(JNI_GET_BYTE_ARRAY_REGION));
            get_region(env, array, 0, len, buf.as_mut_ptr());
            if jni_clear_if_exception(env) {
                return None;
            }
        }
        Some(buf)
    }
}

unsafe fn jni_new_bytes(env: Handle, data: &[u8]) -> Handle {
    if env.is_null() || data.len() > i32::MAX as usize {
        return ptr::null_mut();
    }
    unsafe {
        let table = jni_vtable(env);
        let new_arr: unsafe extern "system" fn(Handle, i32) -> Handle =
            std::mem::transmute(*table.add(JNI_NEW_BYTE_ARRAY));
        let arr = new_arr(env, data.len() as i32);
        if arr.is_null() || jni_clear_if_exception(env) {
            return ptr::null_mut();
        }
        if !data.is_empty() {
            let set_region: unsafe extern "system" fn(Handle, Handle, i32, i32, *const u8) =
                std::mem::transmute(*table.add(JNI_SET_BYTE_ARRAY_REGION));
            set_region(env, arr, 0, data.len() as i32, data.as_ptr());
            if jni_clear_if_exception(env) {
                return ptr::null_mut();
            }
        }
        arr
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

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

fn decode_raster_stream<R: BufRead + Seek>(input: R) -> Result<DynamicImage> {
    let mut reader = ImageReader::new(input).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12000);
    limits.max_image_height = Some(12000);
    limits.max_alloc = Some(192 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let orientation = image::ImageDecoder::orientation(&mut decoder)?;
    let mut img = DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(orientation);
    Ok(img)
}

// Returns the valid top-left rectangle as width << 16 | height. Zero means unsupported.
// mode: 0 = RAW small thumb, 1 = RAW small preview, 2 = RAW large preview, 3 = raster (TIFF/PNG/JPEG)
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
            let budget = match mode {
                0 => 320 * 1024,
                3 => 32 * 1024 * 1024,
                _ => 12 * 1024 * 1024,
            };
            if input.take(budget).read_to_end(&mut prefix).is_err() {
                return 0;
            }
            let cursor = Cursor::new(prefix);
            let decoded = match mode {
                0 => decode::small_raw_thumbnail_from(cursor),
                1 | 2 => decode::embedded_preview(cursor, mode == 2),
                3 => decode_raster_stream(cursor),
                _ => return 0,
            };
            return decoded.map_or(0, |img| blit(env, bitmap, img));
        }
        let decoded = match mode {
            0 => decode::small_raw_thumbnail_from(input),
            1 | 2 => decode::embedded_preview(input, mode == 2),
            3 => decode_raster_stream(input),
            _ => return 0,
        };
        let Ok(image) = decoded else { return 0 };
        blit(env, bitmap, image)
    })
    .unwrap_or(0)
}

fn blit(env: Handle, bitmap: Handle, mut image: DynamicImage) -> i32 {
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
    let (width, height) = (image.width(), image.height());
    // JPEG/NEF embedded previews and sRGB RGB16 images can write directly to
    // the JVM-owned bitmap. Preserve the color-aware converter for other CICP
    // spaces and formats; only opaque RGB can bypass its RGBA allocation.
    let copied = match image {
        DynamicImage::ImageRgb8(rgb) if rgb.color_space() == image::metadata::Cicp::SRGB => {
            copy_bitmap_rows(
                env,
                bitmap,
                &info,
                width,
                height,
                rgb.as_raw().as_chunks::<3>().0,
                preview_pixels::rgba8,
            )
        }
        DynamicImage::ImageRgb16(rgb) if rgb.color_space() == image::metadata::Cicp::SRGB => {
            copy_bitmap_rows(
                env,
                bitmap,
                &info,
                width,
                height,
                rgb.as_raw().as_chunks::<3>().0,
                preview_pixels::rgba16,
            )
        }
        other => {
            let rgba = other.into_rgba8();
            copy_bitmap_rows(
                env,
                bitmap,
                &info,
                width,
                height,
                rgba.as_raw().as_chunks::<4>().0,
                |p| *p,
            )
        }
    };
    if copied {
        ((width << 16) | height) as i32
    } else {
        0
    }
}

enum Source {
    Sensor(Box<dyn Prepared>),
    Raster(DynamicImage),
}

impl Source {
    fn open(path: &Path, edit: &Edits, preview: bool, mode: Mode) -> Result<Self> {
        if decode::is_raw(path) {
            let quality = if preview {
                Quality::Preview(1280)
            } else {
                Quality::Full
            };
            // Shared independent registry: reuse camera-baseline measurements
            // for the exact same source across sampled/full deliveries. There
            // is never an external SDK on this Android path.
            static REGISTRY: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
            let registry = REGISTRY.get_or_init(Registry::default);
            let selection = registry.select(mode, path, edit)?;
            return Ok(Self::Sensor(selection.prepare(path, quality)?));
        }
        let (w, h) = image::image_dimensions(path)?;
        if u64::from(w) * u64::from(h) > 64_000_000 {
            return Err("oversized image".into());
        }
        let mut img = decode::raster(path, None)?.0;
        if preview && img.width().max(img.height()) > 1280 {
            img = img.thumbnail(1280, 1280);
        }
        Ok(Self::Raster(img))
    }

    fn render_rgb16(&self, edit: &Edits) -> Result<Rgb16> {
        match self {
            Self::Sensor(raw) => raw.render(edit),
            Self::Raster(img) => Ok(render::adjust_rgb(img.clone(), edit)?.into_rgb16()),
        }
    }

    fn status(&self, edit: &Edits, mode: Mode) -> u32 {
        match self {
            Self::Sensor(raw) if raw.resolved_edits(edit).camera_fit.is_some() => 1,
            Self::Sensor(_) if mode == Mode::CameraMatched => 2,
            _ => 0,
        }
    }
    fn estimate_awb(&self) -> Option<(u16, f32, f32)> {
        match self {
            Self::Sensor(raw) => raw.estimate_awb().map(|a| (a.kelvin, a.warmth, a.tint)),
            Self::Raster(img) => {
                let rgb = img.to_rgb8();
                let mut sum = [0u64; 3];
                let mut count = 0u64;
                for px in rgb.pixels().step_by(8) {
                    let [r, g, b] = px.0;
                    let hi = r.max(g).max(b);
                    let lo = r.min(g).min(b);
                    if lo > 35 && hi < 220 && hi - lo < 35 {
                        sum[0] += u64::from(r);
                        sum[1] += u64::from(g);
                        sum[2] += u64::from(b);
                        count += 1;
                    }
                }
                if count < 10 {
                    return None;
                }
                let sample = [
                    (sum[0] / count) as u8,
                    (sum[1] / count) as u8,
                    (sum[2] / count) as u8,
                ];
                render::gray_balance(sample, 0.0, 0.0).map(|(w, t)| (0, w, t))
            }
        }
    }
}

fn sanitize_local_render(mut edit: Edits) -> Edits {
    // Desktop AI denoise depends on an external Python/ONNX worker unavailable on Android.
    // Keep the stored recipe intact, but render locally without failing.
    if edit.ai_denoise > 0 {
        edit.ai_denoise = 0;
        edit.ai_model = 0;
        edit.ai_detail = 0;
        edit.ai_last_amount = 0;
    }
    edit
}

// Exact content digest plus processing mode and Bayer denoise. Truncated
// fingerprints or an old mode must never reuse another prepared source.
#[derive(Clone, Copy, PartialEq, Eq)]
struct PreviewKey {
    digest: [u8; 32],
    mode: Mode,
    raw_dn: u8,
}
static PREVIEW: Mutex<PreviewLru<PreviewKey, Source>> = Mutex::new(PreviewLru::new());
fn local_mode(wire: i32) -> Result<Mode> {
    match wire {
        0 => Ok(Mode::Independent),
        1 => Ok(Mode::CameraMatched),
        _ => Err("invalid Android develop mode".into()),
    }
}
unsafe fn source_key(env: Handle, hash: Handle, mode: Mode, raw_dn: u8) -> Result<PreviewKey> {
    let bytes = unsafe { jni_read_bytes(env, hash, 32) }.ok_or("missing source digest")?;
    let digest = bytes.try_into().map_err(|_| "wrong source digest length")?;
    Ok(PreviewKey {
        digest,
        mode,
        raw_dn,
    })
}
const PREVIEW_NEEDS_RESIZE: u32 = 0x8000;
fn preview_info(
    env: Handle,
    bitmap: Handle,
    w: u32,
    h: u32,
    status: u32,
) -> std::result::Result<Info, i64> {
    let mut info = Info::default();
    if !(1..=1280).contains(&w)
        || !(1..=1280).contains(&h)
        || bitmap.is_null()
        || unsafe { AndroidBitmap_getInfo(env, bitmap, &mut info) } != 0
        || info.format != 1
        || !(1..=1280).contains(&info.width)
        || !(1..=1280).contains(&info.height)
        || info.stride < info.width * 4
    {
        return Err(0);
    }
    if w > info.width || h > info.height {
        return Err(pack_preview(
            ((w << 16) | h) as i32,
            status | PREVIEW_NEEDS_RESIZE,
        ));
    }
    Ok(info)
}
fn blit_preview_image(env: Handle, bitmap: Handle, mut image: DynamicImage, status: u32) -> i64 {
    // Preserve the original 1280 long-edge contract even if a geometry edit expands the raster.
    if image.width().max(image.height()) > 1280 {
        image = image.thumbnail(1280, 1280);
    }
    let (w, h) = (image.width(), image.height());
    if let Err(report) = preview_info(env, bitmap, w, h, status) {
        return report;
    }
    if let DynamicImage::ImageRgb16(rgb) = &image
        && rgb.color_space() == image::metadata::Cicp::SRGB
        && rgb.as_raw().len() == w as usize * h as usize * 3
    {
        return blit_preview_rows(
            env,
            bitmap,
            w,
            h,
            rgb.as_raw().as_chunks::<3>().0,
            status,
            preview_pixels::rgba16,
        );
    }
    // Existing color-aware path remains for non-sRGB or other representations.
    pack_preview(blit(env, bitmap, image), status)
}
fn blit_preview_rgb8(
    env: Handle,
    bitmap: Handle,
    w: u32,
    h: u32,
    rgb: &[[u8; 3]],
    status: u32,
) -> i64 {
    blit_preview_rows(env, bitmap, w, h, rgb, status, preview_pixels::rgba8)
}
fn blit_preview_rows<T>(
    env: Handle,
    bitmap: Handle,
    w: u32,
    h: u32,
    rgb: &[T],
    status: u32,
    convert: impl Fn(&T) -> [u8; 4],
) -> i64 {
    let info = match preview_info(env, bitmap, w, h, status) {
        Ok(info) => info,
        Err(report) => return report,
    };
    if copy_bitmap_rows(env, bitmap, &info, w, h, rgb, convert) {
        pack_preview(((w << 16) | h) as i32, status)
    } else {
        0
    }
}

fn copy_bitmap_rows<T>(
    env: Handle,
    bitmap: Handle,
    info: &Info,
    w: u32,
    h: u32,
    rgb: &[T],
    convert: impl Fn(&T) -> [u8; 4],
) -> bool {
    if w == 0 || h == 0 || w > info.width || h > info.height || rgb.len() != w as usize * h as usize
    {
        return false;
    }
    let Some(length) = (info.stride as usize).checked_mul(h as usize) else {
        return false;
    };
    let mut pixels = ptr::null_mut();
    // SAFETY: JNI owns this mutable software bitmap. Dimensions and stride
    // are checked, and only the valid rows are borrowed during the lock.
    unsafe {
        if AndroidBitmap_lockPixels(env, bitmap, &mut pixels) != 0 {
            return false;
        }
        if pixels.is_null() {
            let _ = AndroidBitmap_unlockPixels(env, bitmap);
            return false;
        }
        let dst = std::slice::from_raw_parts_mut(pixels.cast::<u8>(), length);
        let copied = preview_pixels::copy_rows(
            rgb,
            w as usize,
            h as usize,
            info.stride as usize,
            dst,
            convert,
        );
        AndroidBitmap_unlockPixels(env, bitmap) == 0 && copied
    }
}

fn pack_preview(rect: i32, status: u32) -> i64 {
    if rect <= 0 {
        0
    } else {
        ((u64::from(status) << 32) | u64::from(rect as u32)) as i64
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_developToml(
    env: Handle,
    _receiver: Handle,
    fd: i32,
    hash: Handle,
    bitmap: Handle,
    recipe_bytes: Handle,
    mode: i32,
    arg: i32,
    engine_mode: i32,
) -> i64 {
    std::panic::catch_unwind(|| -> Result<i64> {
        let mut slot = PREVIEW.lock().unwrap_or_else(|e| e.into_inner());
        if fd < 0 || mode == -3 || mode == -4 {
            slot.clear();
            if mode == -4 {
                render::release_recycled_preview_storage();
            }
            return Ok(0);
        }
        let raw_bytes = unsafe { jni_read_bytes(env, recipe_bytes, 1024 * 1024) }
            .ok_or("missing recipe bytes")?;
        let edit = sanitize_local_render(recipe::decode_toml(&raw_bytes)?);
        let engine = local_mode(engine_mode)?;
        let path = std::fs::read_link(format!("/proc/self/fd/{fd}"))?;
        if mode == -2 {
            if bitmap.is_null() {
                return Ok(0);
            }
            slot.clear();
            let source = Source::open(&path, &edit, false, engine)?;
            let image = DynamicImage::ImageRgb16(source.render_rgb16(&edit)?);
            let status = source.status(&edit, engine);
            drop(source);
            let (w, h) = (image.width(), image.height());
            let x = ((arg as u32 >> 16) as f32 / 10000.0 * w as f32) as u32;
            let y = ((arg as u32 & 65535) as f32 / 10000.0 * h as f32) as u32;
            let region = image.crop_imm(
                x.saturating_sub(640).min(w.saturating_sub(1280)),
                y.saturating_sub(640).min(h.saturating_sub(1280)),
                w.min(1280),
                h.min(1280),
            );
            return Ok(pack_preview(blit(env, bitmap, region), status));
        }
        if mode == -1 {
            if bitmap.is_null() {
                return Ok(0);
            }
            let key = unsafe { source_key(env, hash, engine, edit.effective().raw_denoise) }?;
            // Kotlin supplies 1 on low-RAM phones, 2 on other devices.
            let source = slot.get_or_load(key, if arg == 2 { 2 } else { 1 }, || {
                Source::open(&path, &edit, true, engine)
            })?;
            let status = source.status(&edit, engine);
            // Same pixel quantization as RGB16 -> RGB8, but no full RGB16 or RGBA
            // intermediate for compatible sensor preview controls.
            if let Source::Sensor(prepared) = source
                && let Some((w, h, rgb, _)) = prepared.render_display_rgb8(&edit, 1280)
            {
                return Ok(blit_preview_rgb8(env, bitmap, w, h, &rgb, status));
            }
            let rendered = DynamicImage::ImageRgb16(source.render_rgb16(&edit)?);
            return Ok(blit_preview_image(env, bitmap, rendered, status));
        }
        Ok(0)
    })
    .ok()
    .and_then(|r| r.ok())
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_exportToml(
    env: Handle,
    _receiver: Handle,
    fd: i32,
    out_fd: i32,
    recipe_bytes: Handle,
    xmp_bytes: Handle,
    format: i32,
    quality: i32,
    limit_edge: i32,
    short_edge: i32,
    keep_exif: i32,
    engine_mode: i32,
) -> i32 {
    std::panic::catch_unwind(|| -> Result<i32> {
        if fd < 0 || out_fd < 0 {
            return Ok(0);
        }
        {
            let mut slot = PREVIEW.lock().unwrap_or_else(|e| e.into_inner());
            slot.clear();
        }
        let raw_bytes = unsafe { jni_read_bytes(env, recipe_bytes, 1024 * 1024) }
            .ok_or("missing recipe bytes")?;
        let edit = sanitize_local_render(recipe::decode_toml(&raw_bytes)?);
        let path = std::fs::read_link(format!("/proc/self/fd/{fd}"))?;
        let source = Source::open(&path, &edit, false, local_mode(engine_mode)?)?;
        let rgb = source.render_rgb16(&edit)?;
        drop(source);
        let rgb = render::limit_delivery(
            rgb,
            (limit_edge > 0).then_some(limit_edge as u32),
            short_edge != 0,
        )?;
        let meta = if keep_exif != 0 {
            photo::read(&path).ok()
        } else {
            None
        };
        let xmp_values = unsafe { jni_read_bytes(env, xmp_bytes, 512 * 1024) }.and_then(|b| {
            let text = String::from_utf8(b).ok()?;
            let fields: Vec<String> = text.split('\u{001f}').map(str::to_owned).collect();
            (fields.len() == xmp::FIELDS.len() && fields.iter().any(|v| !v.is_empty()))
                .then_some(fields)
        });
        let (ext, opts) = match format {
            1 => (
                "tif",
                output::Options {
                    jpeg_quality: 95,
                    tiff8: false,
                    lzw: true,
                },
            ),
            2 => (
                "tif",
                output::Options {
                    jpeg_quality: 95,
                    tiff8: true,
                    lzw: true,
                },
            ),
            3 => (
                "tif",
                output::Options {
                    jpeg_quality: 95,
                    tiff8: false,
                    lzw: false,
                },
            ),
            4 => (
                "tif",
                output::Options {
                    jpeg_quality: 95,
                    tiff8: true,
                    lzw: false,
                },
            ),
            _ => (
                "jpg",
                output::Options {
                    jpeg_quality: quality.clamp(1, 100) as u8,
                    tiff8: false,
                    lzw: false,
                },
            ),
        };
        let owned = unsafe { BorrowedFd::borrow_raw(out_fd) }.try_clone_to_owned()?;
        let mut out_file = File::from(owned);
        output::encode_to(
            &mut out_file,
            ext,
            rgb,
            None,
            opts,
            meta.as_ref(),
            xmp_values.as_deref(),
        )?;
        out_file.sync_all()?;
        Ok(1)
    })
    .ok()
    .and_then(|r| r.ok())
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_inspect(
    env: Handle,
    _receiver: Handle,
    fd: i32,
    is_tiff: i32,
    recipe_bytes: Handle,
) -> Handle {
    let result = std::panic::catch_unwind(|| -> Result<Vec<u8>> {
        if fd < 0 {
            return Err("invalid fd".into());
        }
        let owned = unsafe { BorrowedFd::borrow_raw(fd) }.try_clone_to_owned()?;
        let file = File::from(owned);
        let p = photo::read_file(file, is_tiff != 0)?;
        let edits = unsafe { jni_read_bytes(env, recipe_bytes, 1024 * 1024) }
            .and_then(|b| recipe::decode_toml(&b).ok())
            .unwrap_or_default();
        let focus_geom = p.focus.and_then(|f| f.geometry(p.orientation, &edits));

        let mut json = String::with_capacity(512);
        json.push('{');
        let _ = write!(json, "\"make\":{},", json_escape(&p.make));
        let _ = write!(json, "\"model\":{},", json_escape(&p.model));
        let _ = write!(json, "\"lens\":{},", json_escape(&p.lens));
        let _ = write!(json, "\"time\":{},", json_escape(&p.time));
        let _ = write!(json, "\"subsecond\":{},", json_escape(&p.subsecond));
        let _ = write!(json, "\"orientation\":{},", p.orientation);
        if let Some([w, h]) = p.image_dimensions() {
            let _ = write!(json, "\"width\":{w},\"height\":{h},");
        }
        if let Some(iso) = p.iso {
            let _ = write!(json, "\"iso\":{iso},");
        }
        if let Some(s) = p.shutter.filter(|v| v.is_finite()) {
            let _ = write!(json, "\"shutter\":{s},");
        }
        if let Some(a) = p.aperture.filter(|v| v.is_finite()) {
            let _ = write!(json, "\"aperture\":{a},");
        }
        if let Some(f) = p.focal.filter(|v| v.is_finite()) {
            let _ = write!(json, "\"focal\":{f},");
        }
        if let Some(b) = p.exposure_bias.filter(|v| v.is_finite()) {
            let _ = write!(json, "\"exposure_bias\":{b},");
        }
        if let Some(awb) = p.auto_white_balance {
            let _ = write!(json, "\"auto_wb\":{awb},");
        }
        if let Some(v) = p.nikon.raw_size {
            let _ = write!(json, "\"raw_size\":{v},");
        }
        if let Some(v) = p.nikon.image_area {
            let _ = write!(json, "\"image_area\":{v},");
        }
        if let Some(v) = p.nikon.shutter_mode {
            let _ = write!(json, "\"shutter_mode\":{v},");
        }
        if !p.nikon.white_balance.is_empty() {
            let _ = write!(json, "\"wb\":{},", json_escape(&p.nikon.white_balance));
        }
        if let Some([a, b]) = p.nikon.fine_tune {
            let _ = write!(json, "\"wb_fine_a\":{a},\"wb_fine_b\":{b},");
        }
        if let Some(k) = p.nikon.auto_kelvin {
            let _ = write!(json, "\"auto_kelvin\":{k},");
        }
        if let Some(pc) = &p.nikon.picture_control {
            let _ = write!(json, "\"pc_name\":{},", json_escape(&pc.name));
            if let Some(v) = pc.contrast {
                let _ = write!(json, "\"pc_contrast\":{v},");
            }
            if let Some(v) = pc.brightness {
                let _ = write!(json, "\"pc_brightness\":{v},");
            }
            if let Some(v) = pc.saturation {
                let _ = write!(json, "\"pc_saturation\":{v},");
            }
            if let Some(v) = pc.hue {
                let _ = write!(json, "\"pc_hue\":{v},");
            }
        }
        if let Some(g) = focus_geom {
            let [x0, y0, x1, y1] = g.bounds;
            let _ = write!(json, "\"focus_bounds\":[{x0},{y0},{x1},{y1}],");
            if let Some([cx, cy]) = g.point {
                let _ = write!(json, "\"focus_point\":[{cx},{cy}],");
            }
        }
        json.push_str("\"ok\":true}");
        Ok(json.into_bytes())
    });
    match result {
        Ok(Ok(bytes)) => unsafe { jni_new_bytes(env, &bytes) },
        _ => ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_estimateCameraFit(
    env: Handle,
    _receiver: Handle,
    fd: i32,
) -> Handle {
    let result = std::panic::catch_unwind(|| -> Result<Vec<u8>> {
        if fd < 0 {
            return Err("无效文件描述符".into());
        }
        let path = std::fs::read_link(format!("/proc/self/fd/{fd}"))?;
        let m = calibration::estimate(&path)?;
        let full = recipe::encode_toml(Edits {
            camera_fit: Some(m.fit),
            ..Default::default()
        })?;
        let text = String::from_utf8(full)?;
        let marker = "[edits.camera_fit]";
        let start = text.find(marker).ok_or("无法提取机内观感配置")?;
        let section = text[start..].trim().to_owned();
        let mut json = String::with_capacity(section.len() + 256);
        json.push('{');
        let _ = write!(json, "\"section\":{},", json_escape(&section));
        let _ = write!(json, "\"matched\":{},", m.matched);
        let _ = write!(json, "\"tone\":{},", m.fit.tone);
        let _ = write!(json, "\"geometry\":{},", m.fit.geometry);
        let _ = write!(json, "\"corner_ev\":{},", m.fit.corner_ev);
        let _ = write!(json, "\"has_radial\":{},", m.fit.has_radial());
        if let Some(cr) = m.fit.color_refinement {
            let _ = write!(json, "\"color_refinement\":{},", cr.enabled);
        }
        if let Some(vp) = m.fit.vivid_from_portrait {
            let _ = write!(json, "\"vivid_from_portrait\":{vp},");
        }
        if let Some(ch) = m.fit.chroma {
            let _ = write!(json, "\"chroma\":{},", ch.enabled);
        }
        json.push_str("\"ok\":true}");
        Ok(json.into_bytes())
    });
    let payload = match result {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(err)) => format!("{{\"ok\":false,\"error\":{}}}", json_escape(&err.to_string())).into_bytes(),
        Err(_) => b"{\"ok\":false,\"error\":\"\xe8\xa7\xa3\xe7\xa0\x81\xe5\xbc\x82\xe5\xb8\xb8\xef\xbc\x8c\xe4\xb8\x8d\xe8\x83\xbd\xe4\xbc\xb0\xe7\xae\x97\"}".to_vec(),
    };
    unsafe { jni_new_bytes(env, &payload) }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_estimateAwb(
    env: Handle,
    _receiver: Handle,
    fd: i32,
    hash: Handle,
    engine_mode: i32,
) -> Handle {
    let result = std::panic::catch_unwind(|| -> Result<Vec<u8>> {
        if fd < 0 {
            return Err("invalid fd".into());
        }
        let path = std::fs::read_link(format!("/proc/self/fd/{fd}"))?;
        let mut slot = PREVIEW.lock().unwrap_or_else(|e| e.into_inner());
        let engine = local_mode(engine_mode)?;
        let key = unsafe { source_key(env, hash, engine, 0) }?;
        let estimate = if let Some(src) = slot.get(&key) {
            src.estimate_awb()
        } else {
            // Free prepared buffers before a separate neutral decode, keeping low-RAM peak bounded.
            slot.clear();
            Source::open(&path, &Edits::default(), true, engine)?.estimate_awb()
        };
        let (k, w, t) = estimate.ok_or("没有足够中性样本供独立白平衡估计")?;
        Ok(format!("{{\"kelvin\":{k},\"warmth\":{w},\"tint\":{t}}}").into_bytes())
    });
    match result {
        Ok(Ok(bytes)) => unsafe { jni_new_bytes(env, &bytes) },
        _ => ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_grayBalance(
    env: Handle,
    _receiver: Handle,
    r: i32,
    g: i32,
    b: i32,
    warmth: f32,
    tint: f32,
) -> Handle {
    let result = std::panic::catch_unwind(|| {
        let (w, t) = render::gray_balance(
            [
                r.clamp(0, 255) as u8,
                g.clamp(0, 255) as u8,
                b.clamp(0, 255) as u8,
            ],
            warmth,
            tint,
        )?;
        Some(format!("{{\"warmth\":{w},\"tint\":{t}}}").into_bytes())
    });
    match result {
        Ok(Some(bytes)) => unsafe { jni_new_bytes(env, &bytes) },
        _ => ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_normalizeRecipe(
    env: Handle,
    _receiver: Handle,
    toml_bytes: Handle,
) -> Handle {
    let result = std::panic::catch_unwind(|| -> Result<Vec<u8>> {
        let bytes = unsafe { jni_read_bytes(env, toml_bytes, 1024 * 1024) }
            .ok_or("missing recipe bytes")?;
        let edits = recipe::decode_toml(&bytes)?;
        recipe::encode_toml(edits)
    });
    match result {
        Ok(Ok(bytes)) => unsafe { jni_new_bytes(env, &bytes) },
        _ => ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_renderXmp(
    env: Handle,
    _receiver: Handle,
    fields_bytes: Handle,
) -> Handle {
    let result = std::panic::catch_unwind(|| -> Result<Vec<u8>> {
        let bytes =
            unsafe { jni_read_bytes(env, fields_bytes, 512 * 1024) }.ok_or("missing xmp bytes")?;
        let text = String::from_utf8(bytes)?;
        let values: Vec<String> = text.split('\u{001f}').map(str::to_owned).collect();
        if values.len() != xmp::FIELDS.len() || values.iter().all(|v| v.is_empty()) {
            return Err("empty xmp".into());
        }
        Ok(xmp::Packet::empty().render(&values)?.into_bytes())
    });
    match result {
        Ok(Ok(bytes)) => unsafe { jni_new_bytes(env, &bytes) },
        _ => ptr::null_mut(),
    }
}
