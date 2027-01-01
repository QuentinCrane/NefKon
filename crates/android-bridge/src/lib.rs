//! Android's JVM owns the descriptors and bitmaps for the duration of each call.
#![cfg(target_os = "android")]
mod cancel;
mod mask_overlay;
mod neutral_raster_preview;
mod owned_raster;
mod preview_lru;
mod preview_pixels;
mod tone_assist;
use cancel::{CancelRegistry, PREVIEW_CANCELLED, PREVIEW_NEEDS_RESIZE, PREVIEW_WIDE_GAMUT};
use preview_lru::PreviewLru;

use image::{DynamicImage, ImageReader};
use nefkon_core::{
    Result, Rgb16, calibration,
    catalog::Edits,
    color::{self, BuiltinRgb, Target},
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
    sync::{Mutex, OnceLock},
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
    fn open(path: &Path, edit: &Edits, preview_edge: Option<u32>, mode: Mode) -> Result<Self> {
        if decode::is_raw(path) {
            let quality = match preview_edge {
                Some(edge) => Quality::Preview(edge.clamp(512, 1280)),
                None => Quality::Full,
            };
            // Shared independent registry: reuse camera-baseline measurements
            // for the exact same source across sampled/full deliveries. There
            // is never an external SDK on this Android path.
            static REGISTRY: OnceLock<Registry> = OnceLock::new();
            let registry = REGISTRY.get_or_init(Registry::default);
            let selection = registry.select(mode, path, edit)?;
            return Ok(Self::Sensor(selection.prepare(path, quality)?));
        }
        let (w, h) = image::image_dimensions(path)?;
        if u64::from(w) * u64::from(h) > 64_000_000 {
            return Err("oversized image".into());
        }
        let mut img = decode::raster(path, None)?.0;
        if let Some(edge) = preview_edge {
            let limit = edge.clamp(512, 1280);
            if img.width().max(img.height()) > limit {
                img = img.thumbnail(limit, limit);
            }
        }
        Ok(Self::Raster(img))
    }

    fn render_mask_base_rgb16(
        &self, edit: &Edits, assets: &nefkon_core::mask_assets::MaskAssets,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Rgb16> {
        if cancelled() { return Err("render cancelled".into()); }
        let rgb = match self {
            Self::Sensor(raw) => raw.render_mask_preview_with_assets(edit, None, assets, cancelled)?
                .ok_or("missing working mask base")?,
            Self::Raster(img) => render::adjust_rgb_mask_base_preview_with_assets(img.clone(), edit, assets)?,
        };
        if cancelled() { return Err("render cancelled".into()); }
        Ok(rgb)
    }

    fn render_mask_layer_rgb16(
        &self, edit: &Edits, layer: usize, assets: &nefkon_core::mask_assets::MaskAssets,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Rgb16> {
        if cancelled() { return Err("mask overlay cancelled".into()); }
        let rgb = match self {
            Self::Sensor(raw) => raw.render_mask_preview_with_assets(edit, Some(layer), assets, cancelled)?
                .ok_or("missing mask layer alpha")?,
            Self::Raster(img) => render::adjust_rgb_mask_preview_with_assets(img.clone(), edit, layer, assets)?,
        };
        if cancelled() { return Err("mask overlay cancelled".into()); }
        Ok(rgb)
    }

    fn render_rgb16(
        &self,
        edit: &Edits,
        assets: &nefkon_core::mask_assets::MaskAssets,
    ) -> Result<Rgb16> {
        match self {
            Self::Sensor(raw) => raw.render_with_assets(edit, assets),
            Self::Raster(img) => {
                Ok(render::adjust_rgb_with_assets(img.clone(), edit, assets)?.into_rgb16())
            }
        }
    }

    /// Full export owns a newly decoded source; cached previews use render_rgb16.
    fn render_owned_rgb16(
        self,
        edit: &Edits,
        assets: &nefkon_core::mask_assets::MaskAssets,
    ) -> Result<Rgb16> {
        match self {
            Self::Sensor(raw) => raw.render_with_assets(edit, assets),
            Self::Raster(img) => owned_raster::full(img, edit, assets),
        }
    }

    fn render_rgb16_controlled(
        &self,
        edit: &Edits,
        assets: &nefkon_core::mask_assets::MaskAssets,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Rgb16> {
        if cancelled() {
            return Err("render cancelled".into());
        }
        match self {
            Self::Sensor(raw) => raw.render_controlled_with_assets(edit, assets, cancelled),
            Self::Raster(img) => {
                let out = render::adjust_rgb_with_assets(img.clone(), edit, assets)?.into_rgb16();
                if cancelled() {
                    return Err("render cancelled".into());
                }
                Ok(out)
            }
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

// Exact content digest plus processing mode, Bayer denoise, and preview edge.
// Truncated fingerprints or an old mode/edge must never reuse another prepared source.
#[derive(Clone, Copy, PartialEq, Eq)]
struct PreviewKey {
    digest: [u8; 32],
    mode: Mode,
    raw_dn: u8,
    max_edge: u32,
}
static PREVIEW: Mutex<PreviewLru<PreviewKey, Source>> = Mutex::new(PreviewLru::new());
static CANCEL: CancelRegistry = CancelRegistry::new();
// A transient overlay may be cancelled independently; it never supersedes a foreground image.
static MASK_OVERLAY_CANCEL: CancelRegistry = CancelRegistry::new();
static AUTO_TONE_CANCEL: CancelRegistry = CancelRegistry::new();

fn display_p3_preview_target() -> Option<&'static Target> {
    static TARGET: OnceLock<Option<Target>> = OnceLock::new();
    TARGET
        .get_or_init(|| BuiltinRgb::DisplayP3.target().ok())
        .as_ref()
}

fn local_mode(wire: i32) -> Result<Mode> {
    match wire {
        0 => Ok(Mode::Independent),
        1 => Ok(Mode::CameraMatched),
        _ => Err("invalid Android develop mode".into()),
    }
}
unsafe fn source_key(
    env: Handle,
    hash: Handle,
    mode: Mode,
    raw_dn: u8,
    max_edge: u32,
) -> Result<PreviewKey> {
    let bytes = unsafe { jni_read_bytes(env, hash, 32) }.ok_or("missing source digest")?;
    let digest = bytes.try_into().map_err(|_| "wrong source digest length")?;
    Ok(PreviewKey {
        digest,
        mode,
        raw_dn,
        max_edge,
    })
}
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
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_cancelDevelop(
    _env: Handle,
    _receiver: Handle,
) -> i64 {
    CANCEL.bump() as i64
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_cancelDevelopIf(
    _env: Handle,
    _receiver: Handle,
    token: i64,
) -> u8 {
    u8::from(token > 0 && CANCEL.cancel_if_current(token as u64))
}

unsafe fn local_mask_assets(
    env: Handle,
    root: Handle,
    hash: Handle,
    edit: &Edits,
) -> Result<nefkon_core::mask_assets::MaskAssets> {
    use nefkon_core::mask_assets::{MaskAssets, referenced_ids};
    let ids = referenced_ids(edit);
    if ids.is_empty() {
        return Ok(MaskAssets::default());
    }
    let digest: [u8; 32] = unsafe { jni_read_bytes(env, hash, 32) }
        .ok_or("missing mask source digest")?
        .try_into()
        .map_err(|_| "invalid mask source digest")?;
    let root = unsafe { jni_read_bytes(env, root, 4096) }.ok_or("missing mask asset directory")?;
    let root = std::path::PathBuf::from(String::from_utf8(root)?);
    MaskAssets::load_private_directory(&root, digest, ids)
}

unsafe fn develop_toml_impl(
    env: Handle,
    fd: i32,
    hash: Handle,
    bitmap: Handle,
    recipe_bytes: Handle,
    mode: i32,
    arg: i32,
    engine_mode: i32,
    max_edge: i32,
    color_space: i32,
    cancel_token: i64,
    mask_root: Handle,
) -> i64 {
    let token = cancel_token.max(0) as u64;
    std::panic::catch_unwind(|| -> Result<i64> {
        if CANCEL.is_cancelled(token) {
            return Ok(PREVIEW_CANCELLED);
        }
        let mut slot = PREVIEW.lock().unwrap_or_else(|e| e.into_inner());
        if fd < 0 || mode == -3 || mode == -4 {
            slot.clear();
            if mode == -4 {
                render::release_recycled_preview_storage();
            }
            return Ok(0);
        }
        if CANCEL.is_cancelled(token) {
            return Ok(PREVIEW_CANCELLED);
        }
        let raw_bytes = unsafe { jni_read_bytes(env, recipe_bytes, 1024 * 1024) }
            .ok_or("missing recipe bytes")?;
        let edit = sanitize_local_render(recipe::decode_toml(&raw_bytes)?);
        let engine = local_mode(engine_mode)?;
        let path = std::fs::read_link(format!("/proc/self/fd/{fd}"))?;
        let edge = (max_edge as u32).clamp(512, 1280);
        let wide_p3 = color_space == 1;
        let check_cancel = || CANCEL.is_cancelled(token);
        let assets = unsafe { local_mask_assets(env, mask_root, hash, &edit) }?;

        if mode == -2 {
            if bitmap.is_null() {
                return Ok(0);
            }
            slot.clear();
            if check_cancel() {
                return Ok(PREVIEW_CANCELLED);
            }
            let source = Source::open(&path, &edit, None, engine)?;
            if check_cancel() {
                return Ok(PREVIEW_CANCELLED);
            }
            let (mut region, mut status) = match source {
                Source::Raster(img) => {
                    let region = match owned_raster::detail(img, &edit, &assets, arg, &check_cancel) {
                        Ok(img) => img,
                        Err(_) if check_cancel() => return Ok(PREVIEW_CANCELLED),
                        Err(e) => return Err(e),
                    };
                    (region, 0)
                }
                source => {
                    let rgb16 = match source.render_rgb16_controlled(&edit, &assets, &check_cancel) {
                        Ok(img) => img,
                        Err(_) if check_cancel() => return Ok(PREVIEW_CANCELLED),
                        Err(e) => return Err(e),
                    };
                    let status = source.status(&edit, engine);
                    drop(source);
                    (owned_raster::crop_detail(rgb16, arg), status)
                }
            };
            if wide_p3
                && let Some(target) = display_p3_preview_target()
                && target.convert(&mut region).is_ok()
            {
                status |= PREVIEW_WIDE_GAMUT;
            }
            if check_cancel() {
                return Ok(PREVIEW_CANCELLED);
            }
            return Ok(pack_preview(
                blit(env, bitmap, DynamicImage::ImageRgb16(region)),
                status,
            ));
        }
        if mode == -1 {
            if bitmap.is_null() {
                return Ok(0);
            }
            let key = unsafe { source_key(env, hash, engine, edit.effective().raw_denoise, edge) }?;
            if check_cancel() {
                return Ok(PREVIEW_CANCELLED);
            }
            // Kotlin supplies 1 on low-RAM phones, 2 on other devices.
            let source = slot.get_or_load(key, if arg == 2 { 2 } else { 1 }, || {
                Source::open(&path, &edit, Some(edge), engine)
            })?;
            if check_cancel() {
                return Ok(PREVIEW_CANCELLED);
            }
            let mut status = source.status(&edit, engine);
            // Same pixel quantization as RGB16 -> RGB8, avoiding full RGB16/RGBA
            // intermediates on standard sRGB display previews.
            if !wide_p3
                && !edit.masks.contains_raster()
                && let Source::Sensor(prepared) = source
                && let Some((w, h, rgb, _)) = prepared.render_display_rgb8(&edit, edge)
            {
                if check_cancel() {
                    return Ok(PREVIEW_CANCELLED);
                }
                return Ok(blit_preview_rgb8(env, bitmap, w, h, &rgb, status));
            }
            // A neutral cached sRGB raster already has the exact displayed samples.
            // Borrow it through the bitmap copy instead of cloning and allocating RGB16.
            if !wide_p3
                && let Source::Raster(img) = source
                && let Some(rows) = neutral_raster_preview::view(img, &edit)
            {
                if check_cancel() {
                    return Ok(PREVIEW_CANCELLED);
                }
                use neutral_raster_preview::Rows;
                return Ok(match rows {
                    Rows::Rgb8(w, h, p) => blit_preview_rgb8(env, bitmap, w, h, p, status),
                    Rows::Rgb16(w, h, p) =>
                        blit_preview_rows(env, bitmap, w, h, p, status, preview_pixels::rgba16),
                });
            }
            let mut rgb16 = match source.render_rgb16_controlled(&edit, &assets, &check_cancel) {
                Ok(img) => img,
                Err(_) if check_cancel() => return Ok(PREVIEW_CANCELLED),
                Err(e) => return Err(e),
            };
            if wide_p3
                && let Some(target) = display_p3_preview_target()
                && target.convert(&mut rgb16).is_ok()
            {
                status |= PREVIEW_WIDE_GAMUT;
            }
            if check_cancel() {
                return Ok(PREVIEW_CANCELLED);
            }
            let rendered = DynamicImage::ImageRgb16(rgb16);
            return Ok(blit_preview_image(env, bitmap, rendered, status));
        }
        Ok(0)
    })
    .ok()
    .and_then(|r| r.ok())
    .unwrap_or(0)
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
    unsafe {
        develop_toml_impl(
            env,
            fd,
            hash,
            bitmap,
            recipe_bytes,
            mode,
            arg,
            engine_mode,
            1280,
            0,
            0,
            ptr::null_mut(),
        )
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_developTomlEx(
    env: Handle,
    _receiver: Handle,
    fd: i32,
    hash: Handle,
    bitmap: Handle,
    recipe_bytes: Handle,
    mode: i32,
    arg: i32,
    engine_mode: i32,
    max_edge: i32,
    color_space: i32,
    cancel_token: i64,
) -> i64 {
    unsafe {
        develop_toml_impl(
            env,
            fd,
            hash,
            bitmap,
            recipe_bytes,
            mode,
            arg,
            engine_mode,
            max_edge,
            color_space,
            cancel_token,
            ptr::null_mut(),
        )
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_developTomlMasks(
    env: Handle,
    _receiver: Handle,
    fd: i32,
    hash: Handle,
    bitmap: Handle,
    recipe_bytes: Handle,
    mode: i32,
    arg: i32,
    engine_mode: i32,
    max_edge: i32,
    color_space: i32,
    cancel_token: i64,
    mask_root: Handle,
) -> i64 {
    unsafe {
        develop_toml_impl(
            env,
            fd,
            hash,
            bitmap,
            recipe_bytes,
            mode,
            arg,
            engine_mode,
            max_edge,
            color_space,
            cancel_token,
            mask_root,
        )
    }
}

unsafe fn export_toml_impl(
    env: Handle,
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
    color_space: i32,
    embed_icc: i32,
    icc_bytes: Handle,
    mask_root: Handle,
    hash: Handle,
) -> i32 {
    std::panic::catch_unwind(|| -> Result<i32> {
        if fd < 0 || out_fd < 0 {
            return Ok(0);
        }
        // Validate color profile target before allocating full-resolution sensor buffers.
        let target: Option<Target> = match color_space {
            1 => Some(BuiltinRgb::DisplayP3.target()?),
            2 => Some(BuiltinRgb::AdobeRgb.target()?),
            3 => {
                let bytes = match unsafe { jni_read_bytes(env, icc_bytes, 4 * 1024 * 1024) } {
                    Some(b) if !b.is_empty() => b,
                    _ => return Ok(-2),
                };
                match Target::from_bytes(bytes) {
                    Ok(t) => Some(t),
                    Err(_) => return Ok(-2),
                }
            }
            _ => None,
        };
        let profile_bytes: Option<Vec<u8>> = if let Some(t) = &target {
            Some(t.icc().to_vec())
        } else if embed_icc != 0 {
            Some(color::srgb_icc()?)
        } else {
            None
        };
        {
            let mut slot = PREVIEW.lock().unwrap_or_else(|e| e.into_inner());
            slot.clear();
        }
        let raw_bytes = unsafe { jni_read_bytes(env, recipe_bytes, 1024 * 1024) }
            .ok_or("missing recipe bytes")?;
        let edit = sanitize_local_render(recipe::decode_toml(&raw_bytes)?);
        let path = std::fs::read_link(format!("/proc/self/fd/{fd}"))?;
        let source = Source::open(&path, &edit, None, local_mode(engine_mode)?)?;
        let assets = unsafe { local_mask_assets(env, mask_root, hash, &edit) }?;
        if edit.masks.contains_raster() {
            let supplied: [u8; 32] = unsafe { jni_read_bytes(env, hash, 32) }
                .ok_or("missing source SHA")?
                .try_into()
                .map_err(|_| "invalid source SHA")?;
            if nefkon_core::mask_assets::sha256_file(&path)? != supplied {
                return Err("mask source changed".into());
            }
        }
        let mut rgb = source.render_owned_rgb16(&edit, &assets)?;
        rgb = render::limit_delivery(
            rgb,
            (limit_edge > 0).then_some(limit_edge as u32),
            short_edge != 0,
        )?;
        if let Some(t) = &target {
            t.convert(&mut rgb)?;
        }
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
            profile_bytes,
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
    unsafe {
        export_toml_impl(
            env,
            fd,
            out_fd,
            recipe_bytes,
            xmp_bytes,
            format,
            quality,
            limit_edge,
            short_edge,
            keep_exif,
            engine_mode,
            0,
            1,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_exportTomlEx(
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
    color_space: i32,
    embed_icc: i32,
    icc_bytes: Handle,
) -> i32 {
    unsafe {
        export_toml_impl(
            env,
            fd,
            out_fd,
            recipe_bytes,
            xmp_bytes,
            format,
            quality,
            limit_edge,
            short_edge,
            keep_exif,
            engine_mode,
            color_space,
            embed_icc,
            icc_bytes,
            ptr::null_mut(),
            ptr::null_mut(),
        )
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_exportTomlMasks(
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
    color_space: i32,
    embed_icc: i32,
    icc_bytes: Handle,
    mask_root: Handle,
    hash: Handle,
) -> i32 {
    unsafe {
        export_toml_impl(
            env,
            fd,
            out_fd,
            recipe_bytes,
            xmp_bytes,
            format,
            quality,
            limit_edge,
            short_edge,
            keep_exif,
            engine_mode,
            color_space,
            embed_icc,
            icc_bytes,
            mask_root,
            hash,
        )
    }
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
        let key = unsafe { source_key(env, hash, engine, 0, 1280) }?;
        let estimate = if let Some(src) = slot.get(&key) {
            src.estimate_awb()
        } else {
            // Free prepared buffers before a separate neutral decode, keeping low-RAM peak bounded.
            slot.clear();
            Source::open(&path, &Edits::default(), Some(1280), engine)?.estimate_awb()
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

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_parseXmp(
    env: Handle,
    _receiver: Handle,
    xmp_bytes: Handle,
) -> Handle {
    let result = std::panic::catch_unwind(|| -> Result<Vec<u8>> {
        let bytes =
            unsafe { jni_read_bytes(env, xmp_bytes, 4 * 1024 * 1024) }.ok_or("missing xmp xml")?;
        let text = String::from_utf8(bytes)?;
        let packet = xmp::Packet::parse(text)?;
        if packet.values.len() != xmp::FIELDS.len() || packet.values.iter().all(|v| v.is_empty()) {
            return Err("empty xmp".into());
        }
        Ok(packet.values.join("\u{001f}").into_bytes())
    });
    match result {
        Ok(Ok(bytes)) => unsafe { jni_new_bytes(env, &bytes) },
        _ => ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_validateIcc(
    env: Handle,
    _receiver: Handle,
    color_space: i32,
    icc_bytes: Handle,
) -> Handle {
    let result = std::panic::catch_unwind(|| -> Result<Vec<u8>> {
        let (sha256, len) = match color_space {
            0 => {
                let bytes = color::srgb_icc()?;
                let target = Target::from_bytes(bytes)?;
                (target.fingerprint(), target.icc().len())
            }
            1 => {
                let target = BuiltinRgb::DisplayP3.target()?;
                (target.fingerprint(), target.icc().len())
            }
            2 => {
                let target = BuiltinRgb::AdobeRgb.target()?;
                (target.fingerprint(), target.icc().len())
            }
            3 => {
                let bytes = unsafe { jni_read_bytes(env, icc_bytes, 4 * 1024 * 1024) }
                    .ok_or("请选择不超过 4 MiB 的 ICC 文件")?;
                let target = Target::from_bytes(bytes)?;
                (target.fingerprint(), target.icc().len())
            }
            _ => return Err("不支持的色彩空间".into()),
        };
        Ok(format!(
            "{{\"ok\":true,\"sha256\":{},\"bytes\":{len}}}",
            json_escape(&sha256)
        )
        .into_bytes())
    });
    let payload = match result {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(err)) => format!(
            "{{\"ok\":false,\"error\":{}}}",
            json_escape(&err.to_string())
        )
        .into_bytes(),
        Err(_) => b"{\"ok\":false,\"error\":\"ICC validation failed\"}".to_vec(),
    };
    unsafe { jni_new_bytes(env, &payload) }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_analyzeTone(
    env: Handle,
    _receiver: Handle,
    fd: i32,
    hash: Handle,
    recipe_bytes: Handle,
    engine_mode: i32,
) -> Handle {
    unsafe { analyze_tone_impl(env, fd, hash, recipe_bytes, engine_mode, ptr::null_mut()) }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_analyzeToneMasks(
    env: Handle,
    _receiver: Handle,
    fd: i32,
    hash: Handle,
    recipe_bytes: Handle,
    engine_mode: i32,
    mask_root: Handle,
) -> Handle {
    unsafe { analyze_tone_impl(env, fd, hash, recipe_bytes, engine_mode, mask_root) }
}

unsafe fn analyze_tone_impl(
    env: Handle,
    fd: i32,
    hash: Handle,
    recipe_bytes: Handle,
    engine_mode: i32,
    mask_root: Handle,
) -> Handle {
    let result = std::panic::catch_unwind(|| -> Result<Vec<u8>> {
        if fd < 0 {
            return Err("invalid fd".into());
        }
        let raw_bytes = unsafe { jni_read_bytes(env, recipe_bytes, 1024 * 1024) }
            .ok_or("missing recipe bytes")?;
        let edit = sanitize_local_render(recipe::decode_toml(&raw_bytes)?);
        let engine = local_mode(engine_mode)?;
        let path = std::fs::read_link(format!("/proc/self/fd/{fd}"))?;
        let mut slot = PREVIEW.lock().unwrap_or_else(|e| e.into_inner());
        let key = unsafe { source_key(env, hash, engine, edit.effective().raw_denoise, 1280) }?;
        let source = slot.get_or_load(key, 1, || Source::open(&path, &edit, Some(1280), engine))?;
        let assets = unsafe { local_mask_assets(env, mask_root, hash, &edit) }?;
        let rgb = source.render_rgb16(&edit, &assets)?;
        let analysis = tone_assist::analyze_rgb16(rgb.as_raw().as_chunks::<3>().0)
            .ok_or("无法分析画面直方图")?;
        Ok(format!(
            "{{\"ok\":true,\"highlight_clip_pct\":{:.2},\"shadow_clip_pct\":{:.2},\"p02\":{:.4},\"p50\":{:.4},\"p98\":{:.4},\"suggested_ev\":{:.2},\"suggested_highlights\":{:.2},\"suggested_shadows\":{:.2}}}",
            analysis.highlight_clip_pct,
            analysis.shadow_clip_pct,
            analysis.p02,
            analysis.p50,
            analysis.p98,
            analysis.suggested_ev,
            analysis.suggested_highlights,
            analysis.suggested_shadows,
        )
        .into_bytes())
    });
    match result {
        Ok(Ok(bytes)) => unsafe { jni_new_bytes(env, &bytes) },
        _ => ptr::null_mut(),
    }
}

/// A separate cancel generation never supersedes ordinary preview or masks.
#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_cancelAutoTone(
    _env: Handle, _receiver: Handle,
) -> i64 {
    AUTO_TONE_CANCEL.bump() as i64
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_recommendAutoTone(
    env: Handle, _receiver: Handle, fd: i32, hash: Handle, recipe_bytes: Handle,
    engine_mode: i32, token: i64, cache_slots: i32, max_edge: i32,
) -> Handle {
    let result = std::panic::catch_unwind(|| -> Result<Vec<u8>> {
        let token=token.max(0) as u64;
        let cancelled=|| AUTO_TONE_CANCEL.is_cancelled(token);
        if fd<0 || token==0 || cancelled(){return Err("cancelled Auto tone".into());}
        let raw=unsafe { jni_read_bytes(env,recipe_bytes,65536) }.ok_or("missing recipe")?;
        let author=recipe::decode_toml(&raw)?;
        if !nefkon_core::auto_tone::can_apply(&author){return Err("Auto tone disabled".into());}
        let analysis=sanitize_local_render(nefkon_core::auto_tone::analysis_recipe(author));
        let engine=local_mode(engine_mode)?;
        let path=std::fs::read_link(format!("/proc/self/fd/{fd}"))?;
        let edge=max_edge.clamp(512,1280) as u32;
        let key=unsafe { source_key(env,hash,engine,analysis.effective().raw_denoise,edge) }?;
        let rgb={
            let mut slot=PREVIEW.lock().unwrap_or_else(|e|e.into_inner());
            if cancelled(){return Err("cancelled Auto tone".into());}
            let source=slot.get_or_load(key,if cache_slots==2{2}else{1},
                || Source::open(&path,&analysis,Some(edge),engine))?;
            source.render_rgb16_controlled(&analysis,&nefkon_core::mask_assets::MaskAssets::default(),&cancelled)?
        };
        if cancelled(){return Err("cancelled Auto tone".into());}
        let recommendation=nefkon_core::auto_tone::recommend(rgb.as_raw().as_chunks::<3>().0)
            .ok_or("no useful tone recommendation")?;
        if cancelled(){return Err("cancelled Auto tone".into());}
        recipe::encode_toml(nefkon_core::auto_tone::apply(author,recommendation))
    });
    match result{
        Ok(Ok(bytes))=>unsafe{jni_new_bytes(env,&bytes)},
        _=>ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_cancelMaskOverlay(
    _env: Handle, _receiver: Handle,
) -> i64 {
    MASK_OVERLAY_CANCEL.bump() as i64
}

/// Exact selected-layer coverage from the shared pre-mask working stage, then
/// the same geometry and 1280px display limit as the regular preview. The
/// alpha transport is linear gray8 and does not modify the image or recipe.
#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_maskLayerAlpha(
    env: Handle, _receiver: Handle, fd: i32, hash: Handle, recipe_bytes: Handle,
    engine_mode: i32, overlay_token: i64, cache_slots: i32, max_edge: i32,
    layer: i32, mask_root: Handle,
) -> Handle {
    let result = std::panic::catch_unwind(|| -> Result<Vec<u8>> {
        let token = overlay_token.max(0) as u64;
        let foreground = CANCEL.snapshot();
        let cancelled = || MASK_OVERLAY_CANCEL.is_cancelled(token) || CANCEL.is_cancelled(foreground);
        if fd < 0 || token == 0 || !(0..4).contains(&layer) || cancelled() {
            return Err("cancelled or invalid mask source".into());
        }
        let raw_bytes = unsafe { jni_read_bytes(env, recipe_bytes, 1024 * 1024) }
            .ok_or("missing recipe bytes")?;
        let edit = sanitize_local_render(recipe::decode_toml(&raw_bytes)?);
        let selected = &edit.masks.layers[layer as usize];
        // Core intentionally retains authored coverage for disabled layers;
        // this viewer shows only enabled selections (including zero strength).
        if edit.bypass || edit.disabled_groups & 32 != 0 || !selected.active || selected.disabled {
            return Err("mask overlay inactive".into());
        }
        let engine = local_mode(engine_mode)?;
        let path = std::fs::read_link(format!("/proc/self/fd/{fd}"))?;
        let edge = max_edge.clamp(512, 1280) as u32;
        let assets = unsafe { local_mask_assets(env, mask_root, hash, &edit) }?;
        let mut slot = PREVIEW.lock().unwrap_or_else(|e| e.into_inner());
        if cancelled() { return Err("mask overlay cancelled".into()); }
        let key = unsafe { source_key(env, hash, engine, edit.effective().raw_denoise, edge) }?;
        let source = slot.get_or_load(key, if cache_slots == 2 { 2 } else { 1 },
            || Source::open(&path, &edit, Some(edge), engine))?;
        let mut alpha = source.render_mask_layer_rgb16(&edit, layer as usize, &assets, &cancelled)?;
        if alpha.width().max(alpha.height()) > 1280 {
            alpha = DynamicImage::ImageRgb16(alpha).thumbnail(1280, 1280).into_rgb16();
        }
        mask_overlay::encode(alpha.width(), alpha.height(), alpha.as_raw().as_chunks::<3>().0, &cancelled)
            .ok_or_else(|| "invalid or cancelled mask alpha".into())
    });
    match result {
        Ok(Ok(bytes)) => unsafe { jni_new_bytes(env, &bytes) },
        _ => ptr::null_mut(),
    }
}

/// Bounded working-space RGB16 for exact color-range picking.
#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_maskBaseRgb16(
    env: Handle, _receiver: Handle, fd: i32, hash: Handle, recipe_bytes: Handle,
    engine_mode: i32, cancel_token: i64, cache_slots: i32, mask_root: Handle,
) -> Handle {
    let result = std::panic::catch_unwind(|| -> Result<Vec<u8>> {
        let token = cancel_token.max(0) as u64;
        let cancelled = || CANCEL.is_cancelled(token);
        if fd < 0 || cancelled() { return Err("cancelled or invalid source".into()); }
        let raw_bytes = unsafe { jni_read_bytes(env, recipe_bytes, 1024 * 1024) }
            .ok_or("missing recipe bytes")?;
        let edit = sanitize_local_render(recipe::decode_toml(&raw_bytes)?);
        let engine = local_mode(engine_mode)?;
        let path = std::fs::read_link(format!("/proc/self/fd/{fd}"))?;
        let assets = unsafe { local_mask_assets(env, mask_root, hash, &edit) }?;
        let mut slot = PREVIEW.lock().unwrap_or_else(|e| e.into_inner());
        let key = unsafe { source_key(env, hash, engine, edit.effective().raw_denoise, 768) }?;
        let source = slot.get_or_load(key, if cache_slots == 2 { 2 } else { 1 }, || Source::open(&path, &edit, Some(768), engine))?;
        let rgb = source.render_mask_base_rgb16(&edit, &assets, &cancelled)?;
        let (w, h) = rgb.dimensions();
        if !(1..=1280).contains(&w) || !(1..=1280).contains(&h) {
            return Err("mask base exceeds bounded dimensions".into());
        }
        let mut bytes = Vec::with_capacity(8 + w as usize * h as usize * 6);
        bytes.extend_from_slice(&w.to_le_bytes());
        bytes.extend_from_slice(&h.to_le_bytes());
        for value in rgb.as_raw() { bytes.extend_from_slice(&value.to_le_bytes()); }
        if cancelled() { return Err("render cancelled".into()); }
        Ok(bytes)
    });
    match result {
        Ok(Ok(bytes)) => unsafe { jni_new_bytes(env, &bytes) },
        _ => ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_smartMaskDimensions(
    env: Handle,
    _receiver: Handle,
    fd: i32,
    hash: Handle,
) -> i64 {
    std::panic::catch_unwind(|| -> Result<i64> {
        let path = std::fs::read_link(format!("/proc/self/fd/{fd}"))?;
        let dims = if decode::is_raw(&path) {
            let edit = Edits::default();
            let mut slot = PREVIEW.lock().unwrap_or_else(|e| e.into_inner());
            let key = unsafe { source_key(env, hash, Mode::CameraMatched, 0, 768) }?;
            let source = slot.get_or_load(key, 1, || {
                Source::open(&path, &edit, Some(768), Mode::CameraMatched)
            })?;
            match source {
                Source::Sensor(prepared) => prepared
                    .source_dimensions()
                    .ok_or("missing RAW dimensions")?,
                _ => return Err("missing RAW dimensions".into()),
            }
        } else {
            let (w, h) = image::image_dimensions(&path)?;
            [w, h]
        };
        Ok((i64::from(dims[0]) << 32) | i64::from(dims[1]))
    })
    .ok()
    .and_then(|r| r.ok())
    .unwrap_or(0)
}
