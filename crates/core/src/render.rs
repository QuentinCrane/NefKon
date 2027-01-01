/// Display-only preview dimensions, RGB codes and channel histogram.
pub type DisplayPreview = (u32, u32, Vec<[u8; 3]>, [[u32; 256]; 3]);
use crate::{Result, Rgb16, catalog::Edits};
mod apple_detail;
pub mod awb;
#[cfg(feature = "denoise-lab")]
pub use bayer::lab;
mod bayer;
pub use bayer::ai::runtime_config_path as ai_runtime_config_path;
pub(crate) use bayer::ai::{PreviewPair, develop_ai, verified_runtime_identity};
mod chroma;
mod denoise;
mod spline;
pub use spline::NaturalCurve;
mod transfer;
mod monochrome;
mod raster_fitted;
pub use raster_fitted::fitted_raster_display;
pub use bayer::develop_owned_profiled;
pub(crate) use bayer::{StreamingPreview, denoise_raw, develop_owned};
use rawler::{
    RawImage,
    imgop::develop::{Intermediate, ProcessingStep, RawDevelop},
};

const MAX_RECYCLED_PREVIEW_PIXELS: usize = 4_500_000;

fn preview_buf_pool() -> &'static std::sync::Mutex<Option<Vec<[f32; 3]>>> {
    static POOL: std::sync::OnceLock<std::sync::Mutex<Option<Vec<[f32; 3]>>>> =
        std::sync::OnceLock::new();
    POOL.get_or_init(|| std::sync::Mutex::new(None))
}

/// An explicit memory-pressure event can discard expendable recycled storage.
/// Active prepared frames are not touched.
pub fn release_recycled_preview_storage() {
    let old = preview_buf_pool()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .take();
    drop(old);
}

pub(crate) enum PreviewBuf {
    Vec(Vec<[f32; 3]>),
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    Aligned(nefkon_apple::AlignedRgb),
}

impl std::ops::Deref for PreviewBuf {
    type Target = [[f32; 3]];
    fn deref(&self) -> &Self::Target {
        match self {
            Self::Vec(v) => v,
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            Self::Aligned(a) => a,
        }
    }
}

impl std::ops::DerefMut for PreviewBuf {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Self::Vec(v) => v,
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            Self::Aligned(a) => a,
        }
    }
}

impl PreviewBuf {
    pub(crate) fn into_linear_pixels(self) -> LinearPixels {
        match self {
            Self::Vec(v) => LinearPixels::Vec(v),
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            Self::Aligned(a) => LinearPixels::Aligned(std::sync::Arc::new(a)),
        }
    }
}

pub(crate) enum LinearPixels {
    Vec(Vec<[f32; 3]>),
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    Aligned(std::sync::Arc<nefkon_apple::AlignedRgb>),
}

impl std::ops::Deref for LinearPixels {
    type Target = [[f32; 3]];
    fn deref(&self) -> &Self::Target {
        match self {
            Self::Vec(v) => v,
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            Self::Aligned(a) => a,
        }
    }
}

impl From<Vec<[f32; 3]>> for LinearPixels {
    fn from(v: Vec<[f32; 3]>) -> Self {
        Self::Vec(v)
    }
}

impl FromIterator<[f32; 3]> for LinearPixels {
    fn from_iter<T: IntoIterator<Item = [f32; 3]>>(iter: T) -> Self {
        Self::Vec(iter.into_iter().collect())
    }
}

/// Acquire a preview-sized linear RGB buffer. On Apple Silicon this allocates/recycles
/// a unified-memory `MTLBuffer` directly so Metal previews require zero pixel copying;
/// on other targets it recycles the previous preview's `Vec` to avoid page-fault overhead.
pub(crate) fn take_preview_buf(len: usize) -> Result<PreviewBuf> {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    if len <= MAX_RECYCLED_PREVIEW_PIXELS
        && let Some(aligned) = nefkon_apple::AlignedRgb::try_new(len)
    {
        return Ok(PreviewBuf::Aligned(aligned));
    }
    if len <= MAX_RECYCLED_PREVIEW_PIXELS
        && let Ok(mut slot) = preview_buf_pool().lock()
        && let Some(mut buf) = slot.take()
    {
        if buf.len() == len {
            return Ok(PreviewBuf::Vec(buf));
        }
        if buf.capacity() >= len && buf.capacity() <= len.saturating_mul(2) {
            buf.resize(len, [0.0; 3]);
            return Ok(PreviewBuf::Vec(buf));
        }
    }
    let mut buf = Vec::new();
    buf.try_reserve_exact(len)
        .map_err(|_| "insufficient memory for preview buffer")?;
    buf.resize(len, [0.0; 3]);
    Ok(PreviewBuf::Vec(buf))
}

/// Floating point, after demosaicing and camera calibration, before display transfer.
pub struct LinearRgb {
    orientation: image::metadata::Orientation,
    width: u32,
    height: u32,
    pixels: LinearPixels,
}

/// Borrow the unquantized calibration frame. Only the green alignment plane
/// and the exact pixels requested by the fitter are converted to sRGB16.
/// The full-resolution RGB16 display/export pipeline is not materialized.
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), all(windows, target_arch = "x86_64")))]
pub(crate) struct CalibrationView<'a> {
    source: &'a LinearRgb,
    table: &'static [u32],
    ow: usize,
    oh: usize,
}

#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), all(windows, target_arch = "x86_64")))]
impl CalibrationView<'_> {
    pub(crate) fn dimensions(&self) -> (u32, u32) {
        (self.ow as u32, self.oh as u32)
    }

    #[inline(always)]
    fn linear_pixel(&self, x: usize, y: usize) -> [f32; 3] {
        use image::metadata::Orientation as O;
        let (w, h) = (self.source.width as usize, self.source.height as usize);
        let (sx, sy) = match self.source.orientation {
            O::NoTransforms => (x, y),
            O::FlipHorizontal => (w - 1 - x, y),
            O::Rotate180 => (w - 1 - x, h - 1 - y),
            O::FlipVertical => (x, h - 1 - y),
            O::Rotate90FlipH => (y, x),
            O::Rotate90 => (y, h - 1 - x),
            O::Rotate270FlipH => (w - 1 - y, h - 1 - x),
            O::Rotate270 => (w - 1 - y, x),
        };
        self.source.pixels[sy * w + sx]
    }

    #[inline(always)]
    pub(crate) fn pixel(&self, x: u32, y: u32) -> [u16; 3] {
        self.linear_pixel(x as usize, y as usize)
            .map(|p| transfer::encode(self.table, p))
    }

    // Preserve the reference's oriented addition order. Tiling the transpose
    // makes neighboring oriented rows access neighboring native source samples.
    pub(crate) fn green_half(&self) -> Result<Vec<f32>> {
        use rayon::prelude::*;
        let (w, h) = (self.ow, self.oh);
        let (hw, hh) = (w / 2, h / 2);
        let mut out = vec![0.; hw * hh];
        let read = |x, y| -> Result<f32> {
            let p = self.linear_pixel(x, y);
            if !p.iter().all(|v| v.is_finite()) {
                return Err("non-finite linear sample".into());
            }
            Ok(f32::from(transfer::encode(self.table, p[1])) / 65535.)
        };
        const TILE: usize = 16;
        if hw > 0 {
            out.par_chunks_mut(hw * TILE).enumerate().try_for_each(
                |(band, output)| -> Result<()> {
                    for x0 in (0..hw).step_by(TILE) {
                        let x1 = (x0 + TILE).min(hw);
                        for (row, dst) in output.chunks_exact_mut(hw).enumerate() {
                            let y = 2 * (band * TILE + row);
                            for (col, out) in dst.iter_mut().enumerate().take(x1).skip(x0) {
                                let x = 2 * col;
                                *out = 0.25
                                    * (read(x, y)?
                                        + read(x + 1, y)?
                                        + read(x, y + 1)?
                                        + read(x + 1, y + 1)?);
                            }
                        }
                    }
                    Ok(())
                },
            )?;
        }
        // The old full RGB16 conversion rejects nonfinite values even on
        // the odd trailing row/column omitted by the half-resolution plane.
        if w % 2 != 0 {
            for y in 0..h {
                read(w - 1, y)?;
            }
        }
        if h % 2 != 0 {
            for x in 0..w {
                read(x, h - 1)?;
            }
        }
        Ok(out)
    }
}

#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), all(windows, target_arch = "x86_64")))]
impl LinearRgb {
    pub(crate) fn calibration_view(&self) -> Result<CalibrationView<'_>> {
        use image::metadata::Orientation as O;
        let (w, h) = (self.width as usize, self.height as usize);
        if w.checked_mul(h) != Some(self.pixels.len()) || w == 0 || h == 0 {
            return Err("invalid calibration source dimensions".into());
        }
        let (ow, oh) = match self.orientation {
            O::Rotate90 | O::Rotate270 | O::Rotate90FlipH | O::Rotate270FlipH => (h, w),
            _ => (w, h),
        };
        Ok(CalibrationView {
            source: self,
            table: transfer::table(),
            ow,
            oh,
        })
    }
}

#[cfg(all(test, any(all(target_os = "macos", target_arch = "aarch64"), all(windows, target_arch = "x86_64"))))]
#[test]
fn calibration_samples_match_real_rgb16_for_all_orientations_and_odd_edges() {
    use image::metadata::Orientation as O;
    for orientation in [
        O::NoTransforms,
        O::FlipHorizontal,
        O::Rotate180,
        O::FlipVertical,
        O::Rotate90FlipH,
        O::Rotate90,
        O::Rotate270FlipH,
        O::Rotate270,
    ] {
        for (w, h) in [(35u32, 37u32), (557, 559)] {
            let mut pixels: Vec<[f32; 3]> = (0..w * h)
                .map(|i| {
                    let value =
                        |j: u32| (j.wrapping_mul(2654435761) % 65537) as f32 / 60000. - 0.025;
                    [
                        value(i),
                        value(i.wrapping_add(123)),
                        value(i.wrapping_add(987)),
                    ]
                })
                .collect();
            let source = LinearRgb {
                orientation,
                width: w,
                height: h,
                pixels: LinearPixels::Vec(std::mem::take(&mut pixels)),
            };
            let full = source.render(0.).unwrap();
            let view = source.calibration_view().unwrap();
            assert_eq!(view.dimensions(), full.dimensions());
            let (ow, oh) = full.dimensions();
            for y in 0..oh {
                for x in 0..ow {
                    assert_eq!(full[(x, y)].0, view.pixel(x, y), "{orientation:?}: {x},{y}");
                }
            }
            let mut expected = Vec::new();
            for y in 0..oh / 2 {
                for x in 0..ow / 2 {
                    let read = |x, y| f32::from(full[(x, y)].0[1]) / 65535.;
                    expected.push(
                        0.25 * (read(2 * x, 2 * y)
                            + read(2 * x + 1, 2 * y)
                            + read(2 * x, 2 * y + 1)
                            + read(2 * x + 1, 2 * y + 1)),
                    );
                }
            }
            assert_eq!(expected, view.green_half().unwrap());
        }
    }
    let mut pixels = vec![[0.5; 3]; 35 * 37];
    pixels[35 * 37 - 1][2] = f32::NAN;
    let source = LinearRgb {
        orientation: O::NoTransforms,
        width: 35,
        height: 37,
        pixels: LinearPixels::Vec(pixels),
    };
    assert!(source.render(0.).is_err());
    assert!(source.calibration_view().unwrap().green_half().is_err());
}

impl Drop for LinearRgb {
    fn drop(&mut self) {
        if let LinearPixels::Vec(v) = &mut self.pixels
            && (65_536..=MAX_RECYCLED_PREVIEW_PIXELS).contains(&v.capacity())
            && let Ok(mut slot) = preview_buf_pool().try_lock()
            && slot.is_none()
        {
            *slot = Some(std::mem::take(v));
        }
    }
}

pub fn develop(raw: &RawImage) -> Result<LinearRgb> {
    let mut pipeline = RawDevelop::default();
    pipeline.steps.retain(|s| *s != ProcessingStep::SRgb);
    let Intermediate::ThreeColor(rgb) = pipeline.develop_intermediate(raw)? else {
        return Err("expected a three-channel sensor conversion".into());
    };
    let size = rgb.dim();
    Ok(LinearRgb {
        orientation: image::metadata::Orientation::from_exif(raw.orientation.to_u16() as u8)
            .unwrap_or(image::metadata::Orientation::NoTransforms),
        width: size.w.try_into()?,
        height: size.h.try_into()?,
        pixels: LinearPixels::Vec(rgb.data),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Each completed block contributes its own pixel count, in any order.
    ColorBlock {
        pixels: usize,
        total: usize,
    },
    Local,
    Denoise,
    Sharpen,
    Clarity,
    Grain,
    Geometry,
}

pub type Reporter<'a> = dyn Fn(Progress) + Sync + 'a;

/// File decoders have already applied EXIF orientation. Raster edits assume
/// sRGB transfer; do not run a second demosaic or a camera matrix.
pub fn adjust_rgb(img: image::DynamicImage, edit: &Edits) -> Result<image::DynamicImage> {
    adjust_rgb_with_progress(img, edit, &|_| {})
}

pub fn adjust_rgb_with_progress(
    img: image::DynamicImage,
    edit: &Edits,
    report: &Reporter<'_>,
) -> Result<image::DynamicImage> {
    adjust_rgb_with_progress_and_assets(
        img,
        edit,
        report,
        &crate::mask_assets::MaskAssets::default(),
    )
}
pub fn adjust_rgb_with_assets(
    img: image::DynamicImage,
    edit: &Edits,
    assets: &crate::mask_assets::MaskAssets,
) -> Result<image::DynamicImage> {
    adjust_rgb_with_progress_and_assets(img, edit, &|_| {}, assets)
}
pub fn adjust_rgb_with_progress_and_assets(
    img: image::DynamicImage,
    edit: &Edits,
    report: &Reporter<'_>,
    assets: &crate::mask_assets::MaskAssets,
) -> Result<image::DynamicImage> {
    // Validate the original record even when bypass/disabled groups would
    // hide malformed fields. RAW and raster paths must reject the same data.
    edit.validate()?;
    let e = edit.independent_effective();
    if e.appearance() == Edits::default() {
        return Ok(img);
    }
    let rgb = img.into_rgb16();
    let table = linear_table();
    // Raster inputs are owned. Decode one pixel at a time into linear space
    // and write the adjusted sample back into the same 16-bit buffer.
    let out = render_into(
        rgb,
        image::metadata::Orientation::NoTransforms,
        edit,
        report,
        |_, p| p.map(|v| table[usize::from(v)]),
        None,
        assets,
    )?;
    Ok(image::DynamicImage::ImageRgb16(out))
}

/// Render the selected mask alpha from the true mask-free working RGB16 stage.
/// The input is already EXIF-oriented sRGB. Result channels are identical
/// linear alpha values, not display-referred color. No image/recipe is changed.
pub fn adjust_rgb_mask_preview(
    img: image::DynamicImage,
    edit: &Edits,
    layer: usize,
) -> Result<Rgb16> {
    adjust_rgb_mask_preview_with_assets(
        img,
        edit,
        layer,
        &crate::mask_assets::MaskAssets::default(),
    )
}
pub fn adjust_rgb_mask_preview_with_assets(
    img: image::DynamicImage,
    edit: &Edits,
    layer: usize,
    assets: &crate::mask_assets::MaskAssets,
) -> Result<Rgb16> {
    let table = linear_table();
    render_into(
        img.into_rgb16(),
        image::metadata::Orientation::NoTransforms,
        edit,
        &|_| {},
        |_, p| p.map(|v| table[usize::from(v)]),
        Some(MaskPreviewKind::Alpha(layer)),
        assets,
    )
}

/// True pre-mask working sRGB16, transformed to final display geometry.
/// Used for precisely sampling a color-range selector. No detail or grain.
pub fn adjust_rgb_mask_base_preview(img: image::DynamicImage, edit: &Edits) -> Result<Rgb16> {
    adjust_rgb_mask_base_preview_with_assets(img, edit, &crate::mask_assets::MaskAssets::default())
}
pub fn adjust_rgb_mask_base_preview_with_assets(
    img: image::DynamicImage,
    edit: &Edits,
    assets: &crate::mask_assets::MaskAssets,
) -> Result<Rgb16> {
    let table = linear_table();
    render_into(
        img.into_rgb16(),
        image::metadata::Orientation::NoTransforms,
        edit,
        &|_| {},
        |_, p| p.map(|v| table[usize::from(v)]),
        Some(MaskPreviewKind::BaseColor),
        assets,
    )
}

pub(crate) fn linear_table() -> &'static [f32] {
    static TABLE: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        (0..=u16::MAX)
            .map(|v| {
                let x = f32::from(v) / 65535.;
                if x <= 0.04045 {
                    x / 12.92
                } else {
                    ((x + 0.055) / 1.055).powf(2.4)
                }
            })
            .collect()
    })
}

#[test]
fn rgb_edits_preserve_depth_apply_exposure_and_rotate_only_once() {
    for (n, x) in linear_table().iter().enumerate() {
        assert_eq!(usize::from(srgb(*x)), n);
    }
    let src = image::DynamicImage::ImageRgb16(
        Rgb16::from_raw(2, 1, vec![10001, 21234, 32145, 0, 65535, 0]).unwrap(),
    );
    let mut e = Edits {
        rating: 5,
        ..Default::default()
    };
    assert_eq!(adjust_rgb(src.clone(), &e).unwrap(), src);
    e.turns = 1;
    let rotated = adjust_rgb(src.clone(), &e).unwrap().into_rgb16();
    assert_eq!(rotated.dimensions(), (1, 2));
    assert_eq!(rotated.get_pixel(0, 0).0, [10001, 21234, 32145]);
    e.ev = 1.;
    let brighter = adjust_rgb(src.clone(), &e).unwrap().into_rgb16();
    assert!(brighter.get_pixel(0, 0).0[0] > 10001);
    e.bypass = true;
    assert_eq!(adjust_rgb(src.clone(), &e).unwrap(), src);
}

pub(crate) fn srgb(linear: f32) -> u16 {
    let x = linear.clamp(0.0, 1.0);
    let encoded = if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 65535.0).round() as u16
}

/// The image crate's two-pass Lanczos3 filter uses an entire intermediate
/// Rgba32F image. For RGB16 delivery, compute the identical vertical taps and
/// horizontal taps per row, using just a reusable RGB float row per worker.
/// Weight normalization, tap order and final rounding match image 0.25.10.
fn resize_delivery_rgb16(img: &Rgb16, width: u32, height: u32) -> Result<Rgb16> {
    use rayon::prelude::*;
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 || width == 0 || height == 0 || u64::from(w) * u64::from(h) < 65536 {
        return Ok(image::imageops::resize(
            img,
            width,
            height,
            image::imageops::FilterType::Lanczos3,
        ));
    }
    let weights = |old: u32, new: u32| {
        let ratio = old as f32 / new as f32;
        let step = ratio.max(1.0);
        let support = 3.0 * step;
        let sinc = |x: f32| {
            let a = x * std::f32::consts::PI;
            if x == 0.0 { 1.0 } else { a.sin() / a }
        };
        (0..new)
            .map(|i| {
                let center = (i as f32 + 0.5) * ratio;
                let start =
                    ((center - support).floor() as i64).clamp(0, i64::from(old) - 1) as usize;
                let end = ((center + support).ceil() as i64).clamp(start as i64 + 1, i64::from(old))
                    as usize;
                let center = center - 0.5;
                let mut total = 0.0;
                let mut taps: Vec<f32> = (start..end)
                    .map(|j| {
                        let x = (j as f32 - center) / step;
                        let t = if x.abs() < 3.0 {
                            sinc(x) * sinc(x / 3.0)
                        } else {
                            0.0
                        };
                        total += t;
                        t
                    })
                    .collect();
                for t in &mut taps {
                    *t /= total;
                }
                (start, taps)
            })
            .collect::<Vec<_>>()
    };
    let ys = weights(h, height);
    let xs = weights(w, width);
    let mut dst = Rgb16::new(width, height);
    dst.set_color_space(img.color_space())?;
    let src = img.as_raw().as_chunks::<3>().0;
    let w = w as usize;
    let width = width as usize;
    dst.as_mut()
        .as_chunks_mut::<3>()
        .0
        .par_chunks_mut(width)
        .enumerate()
        .for_each_init(
            || vec![[0f32; 3]; w],
            |row, (oy, out)| {
                row.fill([0.; 3]);
                let (sy, taps) = &ys[oy];
                for (iy, &k) in taps.iter().enumerate() {
                    for (dst, &sample) in row.iter_mut().zip(&src[(sy + iy) * w..(sy + iy + 1) * w])
                    {
                        for c in 0..3 {
                            dst[c] += f32::from(sample[c]) * k;
                        }
                    }
                }
                for ((sx, taps), out) in xs.iter().zip(out) {
                    let mut rgb = [0f32; 3];
                    for (&sample, &k) in row[*sx..*sx + taps.len()].iter().zip(taps) {
                        for c in 0..3 {
                            rgb[c] += sample[c] * k;
                        }
                    }
                    *out = rgb.map(|v| v.clamp(0., 65535.).round() as u16);
                }
            },
        );
    Ok(dst)
}

/// Resize at delivery only; do not upscale or change the original recipe.
pub fn limit_edge(img: Rgb16, edge: Option<u32>) -> Result<Rgb16> {
    let Some(limit) = edge else { return Ok(img) };
    if limit == 0 {
        return Err("zero export size".into());
    }
    let (w, h) = img.dimensions();
    let longest = w.max(h);
    if longest <= limit {
        return Ok(img);
    }
    let scale = |n: u32| {
        ((u64::from(n) * u64::from(limit) + u64::from(longest / 2)) / u64::from(longest)).max(1)
            as u32
    };
    resize_delivery_rgb16(&img, scale(w), scale(h))
}
/// Limit short or long edge at delivery, retaining aspect and never upscaling.
pub fn limit_delivery(img: Rgb16, limit: Option<u32>, short: bool) -> Result<Rgb16> {
    if !short {
        return limit_edge(img, limit);
    }
    let Some(n) = limit else {
        return Ok(img);
    };
    if n == 0 {
        return Err("zero export size".into());
    }
    let (w, h) = img.dimensions();
    let small = w.min(h);
    if small <= n {
        return Ok(img);
    }
    let scale = |v: u32| {
        ((u64::from(v) * u64::from(n) + u64::from(small / 2)) / u64::from(small)).max(1) as u32
    };
    resize_delivery_rgb16(&img, scale(w), scale(h))
}
/// Independent vivid rendering from a low-contrast portrait estimate. Give
/// saturated colours more weight in the tone anchor than neutral ones.
/// These smooth, hand-tuned controls are global, not a per-photo colour LUT.
fn portrait_to_vivid(rgb: [u16; 3]) -> [u16; 3] {
    // Uniform x spacing of 1/8. Each pair is output level and slope at a
    // Hermite knot. Keep black and white fixed and ease off in the highlights.
    const TONE: [(f32, f32); 9] = [
        (0., 0.20),
        (0.039, 0.31),
        (0.103, 0.84),
        (0.250, 1.75),
        (0.477, 1.60),
        (0.656, 1.17),
        (0.792, 1.00),
        (0.910, 0.85),
        (1., 0.64),
    ];
    let p = rgb.map(|v| f32::from(v) / 65535.);
    let [r, g, b] = p;
    let gray = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let t = gray + 0.30 * (r.max(g).max(b) - gray);
    let i = ((t * 8.) as usize).min(7);
    let f = t * 8. - i as f32;
    let (a, ma) = TONE[i];
    let (b, mb) = TONE[i + 1];
    let delta = b - a;
    let y = a + f
        * (ma / 8. + f * (3. * delta - (2. * ma + mb) / 8. + f * ((ma + mb) / 8. - 2. * delta)));
    // Reduce chroma gain in the toe and shoulder to limit clipping.
    let k = 1.24 - 0.55 * (1. - t * 3.).max(0.) - 0.24 * ((t - 0.55) * 2.22).max(0.);
    p.map(|v| ((y + k * (v - t)) * 65535.).round() as u16)
}

/// Smooth C1 linear highlight rolloff before display transfer. Recovers
/// linear headroom above 1.0 proportionally so negative Highlights or positive
/// Dynamic Tone reveal bright detail instead of turning clipped white flat gray.
#[inline]
fn recover_highlights(rgb: [f32; 3], amount: f32) -> [f32; 3] {
    if amount <= 0.0 {
        return rgb;
    }
    let peak = rgb[0].max(rgb[1]).max(rgb[2]);
    let knee = 1.0 - 0.45 * amount;
    if peak <= knee || !peak.is_finite() {
        return rgb;
    }
    let head = 1.0 - knee;
    let excess = peak - knee;
    // Exact C1 rational shoulder: slope == 1 at `knee`, strictly monotonic -> 1.0.
    let compressed = knee + head * (excess / (head + excess));
    let scale = compressed / peak;
    let mut out = rgb.map(|c| c * scale);
    // Gently desaturate over-1.0 clipped highlights upward toward luminous white
    // (`compressed`), preserving strict highlight brightness gradation.
    if peak > 1.0 {
        let desat = ((peak - 1.0) / (peak + 0.6)).min(0.65) * amount;
        out = out.map(|c| c + (compressed - c) * desat);
    }
    out
}

/// Independent display-referred tonal shaping with smooth C2 shadow/highlight
/// curves and luminance-preserving ratio scaling to avoid hue shifts.
fn neutral_tone(e: &Edits) -> bool {
    e.shadows == 0.
        && e.highlights == 0.
        && e.contrast == 0.
        && e.saturation == 0.
        && e.style == 0
        && e.brightness == 0.
        && e.dehaze == 0.
        && e.hue == 0.
        && e.color_boost == 0.
        && e.dynamic_tone == 0.
        && !e.negative
}
#[derive(Clone, Copy)]
struct ToneConstants {
    neutral: bool,
    contrast_gain: f32,
    shadows: f32,
    highlights: f32,
    brightness: f32,
    hue_rotation: (f32, f32),
    look: &'static crate::looks::Look,
}
impl ToneConstants {
    fn new(e: &Edits) -> Self {
        let look = crate::looks::get(e.style);
        let contrast = e.contrast + look.contrast;
        Self {
            look,
            neutral: neutral_tone(e),
            contrast_gain: (contrast * 0.65).exp2(),
            shadows: e.shadows + look.shadows,
            highlights: e.highlights + look.highlights,
            brightness: e.brightness + look.brightness,
            hue_rotation: if e.hue != 0. {
                e.hue.to_radians().sin_cos()
            } else {
                (0., 1.)
            },
        }
    }
}

#[cfg(test)]
std::thread_local! {
    static TONE_LOOKUP_DISABLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[inline]
fn encoded_component(v: u16, negative: bool) -> f32 {
    let x = v as f32 / 65535.;
    if negative { 1. - x } else { x }
}

impl ToneConstants {
    #[inline]
    fn has_local_tone(self, e: &Edits) -> bool {
        self.shadows != 0.
            || self.highlights != 0.
            || e.dynamic_tone != 0.
            || self.brightness != 0.
    }

    #[inline]
    fn curve(self, x: f32, e: &Edits) -> f32 {
        // Preserve the scalar expression and evaluation order. This also
        // defines the exact continuous luminance curve (never interpolated).
        let one_m = 1. - x;
        let low = (9.481_482 * x * one_m * one_m * one_m).min(1.);
        let high = (9.481_482 * one_m * x * x * x).min(1.);
        let y = x
            + 0.20 * (self.shadows * low + self.highlights * high)
            + self.brightness * 0.20 * 4. * x * one_m
            + e.dynamic_tone * 0.20 * (low - high);
        let y = if e.dehaze == 0. {
            y
        } else {
            (y - e.dehaze * 0.07) / (1. - e.dehaze * 0.07)
        };
        ((y - 0.5) * self.contrast_gain + 0.5).clamp(0., 1.)
    }

    fn channel_lookup(self, e: &Edits, pixel_count: usize) -> Option<Box<[f32]>> {
        #[cfg(test)]
        if TONE_LOOKUP_DISABLED.with(std::cell::Cell::get) {
            return None;
        }
        // The three per-channel inputs are already encoded u16; evaluate
        // their full domain exactly once, not an interpolated approximation.
        // Luminance combines channels continuously and still uses curve().
        // The tiny images and simple channel-only edits skip this allocation.
        (pixel_count >= 1024 * 1024 && self.has_local_tone(e)).then(|| {
            (0..=u16::MAX)
                .map(|v| self.curve(encoded_component(v, e.negative), e))
                .collect::<Vec<_>>()
                .into_boxed_slice()
        })
    }
}

#[cfg(test)]
fn extra_tone(rgb: [u16; 3], e: &Edits) -> [u16; 3] {
    extra_tone_prepared(rgb, e, ToneConstants::new(e))
}
#[cfg(test)]
fn extra_tone_prepared(rgb: [u16; 3], e: &Edits, constants: ToneConstants) -> [u16; 3] {
    extra_tone_with_lookup(rgb, e, constants, None)
}
fn extra_tone_with_lookup(
    rgb: [u16; 3],
    e: &Edits,
    constants: ToneConstants,
    lookup: Option<&[f32]>,
) -> [u16; 3] {
    if constants.neutral {
        return rgb;
    }
    let mut c = rgb.map(|v| encoded_component(v, e.negative));
    let tone_curve = |x| constants.curve(x, e);
    let l0 = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let has_local_tone = constants.has_local_tone(e);
    if has_local_tone && l0 > 1e-5 {
        let l1 = tone_curve(l0);
        let per_ch = lookup.map_or_else(
            || c.map(tone_curve),
            |lut| rgb.map(|v| lut[usize::from(v)]),
        );
        let ratio = (l1 / l0).clamp(0.25, 4.0);
        // Preserve hue by scaling proportionally to luminance change, blended
        // gently with per-channel shaping so deep shadows/highlights stay smooth.
        let preserve = c.map(|v| (v * ratio).clamp(0., 1.));
        c = std::array::from_fn(|i| 0.65 * preserve[i] + 0.35 * per_ch[i]);
    } else {
        c = lookup.map_or_else(
            || c.map(tone_curve),
            |lut| rgb.map(|v| lut[usize::from(v)]),
        );
    }
    let [r, g, b] = c;
    let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let spread = r.max(g).max(b) - r.min(g).min(b);
    let k = if constants.look.monochrome {
        0.
    } else {
        1. + e.saturation + e.color_boost * (1. - spread) * 0.5 + constants.look.saturation
    };
    let mut out = [r, g, b].map(|x| (l + k * (x - l)).clamp(0., 1.));
    if e.hue != 0. {
        // Generic rotation in an opponent-color plane, not Nikon LCH.
        let [r, g, b] = out;
        let y = (r + g + b) / 3.;
        let u = (r - g) * 0.70710677;
        let v = (r + g - 2. * b) * 0.4082483;
        let (s, c) = constants.hue_rotation;
        let uu = c * u - s * v;
        let vv = s * u + c * v;
        out = [
            y + uu * 0.70710677 + vv * 0.4082483,
            y - uu * 0.70710677 + vv * 0.4082483,
            y - vv * 0.8164966,
        ];
    }
    out.map(|x| (x.clamp(0., 1.) * 65535.).round() as u16)
}
fn lch_adjust(rgb: [u16; 3], a: [f32; 3], encode: impl Fn(f32) -> u16) -> [u16; 3] {
    if a == [0.; 3] {
        return rgb;
    }
    let table = linear_table();
    let [r, g, b] = rgb.map(|v| table[usize::from(v)]);
    let x = (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047;
    let y = 0.2126729 * r + 0.7151522 * g + 0.0721750 * b;
    let z = (0.0193339 * r + 0.119_192 * g + 0.9503041 * b) / 1.08883;
    let f = |v: f32| {
        if v > 0.008856451 {
            v.cbrt()
        } else {
            (903.2963 * v + 16.) / 116.
        }
    };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    let l = (116. * fy - 16. + a[0] * 25.).clamp(0., 100.);
    let aa = 500. * (fx - fy);
    let bb = 200. * (fy - fz);
    let c = (aa * aa + bb * bb).sqrt() * (1. + a[1]);
    let h = bb.atan2(aa) + a[2] * std::f32::consts::PI;
    let (sin, cos) = h.sin_cos();
    let fy = (l + 16.) / 116.;
    let fx = fy + c * cos / 500.;
    let fz = fy - c * sin / 200.;
    let inv = |v: f32| {
        if v * v * v > 0.008856451 {
            v * v * v
        } else {
            (116. * v - 16.) / 903.2963
        }
    };
    let x = 0.95047 * inv(fx);
    let y = inv(fy);
    let z = 1.08883 * inv(fz);
    [
        3.2404542 * x - 1.5371385 * y - 0.4985314 * z,
        -0.969266 * x + 1.8760108 * y + 0.041556 * z,
        0.0556434 * x - 0.2040259 * y + 1.0572252 * z,
    ]
    .map(encode)
}
fn curve_value(x: f32, points: [f32; 3]) -> f32 {
    let anchors = [0., 0.25 + points[0], 0.5 + points[1], 0.75 + points[2], 1.];
    let u = x.clamp(0., 1.) * 4.;
    let i = (u.floor() as usize).min(3);
    let f = u - i as f32;
    (anchors[i] * (1. - f) + anchors[i + 1] * f).clamp(0., 1.)
}
fn signed_endpoints(x: f32, ends: [f32; 2]) -> f32 {
    let [black, white] = ends.map(|v| v * 0.24);
    let a = (-black).max(0.);
    let b = 1. - white.max(0.);
    let low = black.max(0.);
    let high = 1. + white.min(0.);
    low + ((x - a) / (b - a)).clamp(0., 1.) * (high - low)
}
fn free_curve_value(x: f32, c: &crate::catalog::FreeCurve) -> f32 {
    let mut prev = [0., 0.];
    for p in c.nodes[..c.count as usize]
        .iter()
        .copied()
        .chain([[1., 1.]])
    {
        if x <= p[0] {
            let t = (x - prev[0]) / (p[0] - prev[0]);
            return (prev[1] + t * (p[1] - prev[1])).clamp(0., 1.);
        }
        prev = p;
    }
    1.
}
fn has_curve_tables(e: &Edits) -> bool {
    e.levels != [0.; 2]
        || e.tone_ends != [0.; 2]
        || e.curves != [[0.; 3]; 4]
        || e.free_curves.iter().any(|c| c.active)
}

type CurveTables = [Vec<u16>; 3];
#[derive(PartialEq, Eq)]
struct CurveKey {
    levels: [u32; 2],
    tone_ends: [u32; 2],
    curves: [[u32; 3]; 4],
    // Include every value read by either interpolation branch, including signed
    // zero. No other edit or source-image field affects a curve table.
    free_curves: [(bool, u8, [[u32; 2]; 8]); 4],
    smooth: bool,
}
impl CurveKey {
    fn new(e: &Edits) -> Self {
        Self {
            levels: e.levels.map(f32::to_bits),
            tone_ends: e.tone_ends.map(f32::to_bits),
            curves: e.curves.map(|c| c.map(f32::to_bits)),
            free_curves: e
                .free_curves
                .map(|c| (c.active, c.count, c.nodes.map(|p| p.map(f32::to_bits)))),
            smooth: e.smooth_curves,
        }
    }
}

#[derive(Default)]
struct CurveCache {
    slot: std::sync::Mutex<Option<(CurveKey, std::sync::Arc<CurveTables>)>>,
}
impl CurveCache {
    fn get(&self, e: &Edits) -> Option<std::sync::Arc<CurveTables>> {
        if !has_curve_tables(e) {
            return None;
        }
        let key = CurveKey::new(e);
        if let Some((cached, tables)) = self.slot.lock().unwrap_or_else(|p| p.into_inner()).as_ref()
            && *cached == key
        {
            return Some(tables.clone());
        }
        // Build outside the lock: preview/export may run concurrently. Only the
        // most recently built table is retained (~384 KiB); an in-flight render
        // holds its own Arc and can never observe another recipe's table.
        let tables = std::sync::Arc::new(build_curve_tables(e)?);
        *self.slot.lock().unwrap_or_else(|p| p.into_inner()) = Some((key, tables.clone()));
        Some(tables)
    }
}
fn curve_tables(e: &Edits) -> Option<std::sync::Arc<CurveTables>> {
    static CACHE: std::sync::OnceLock<CurveCache> = std::sync::OnceLock::new();
    CACHE.get_or_init(CurveCache::default).get(e)
}

fn build_curve_tables(e: &Edits) -> Option<CurveTables> {
    if !has_curve_tables(e) {
        return None;
    }
    let levels = |x: f32| {
        signed_endpoints(
            ((x - e.levels[0]) / (1. - e.levels[0] - e.levels[1])).clamp(0., 1.),
            e.tone_ends,
        )
    };
    if e.smooth_curves && e.free_curves.iter().any(|c| c.active && c.count != 0) {
        let splines = e.free_curves.each_ref().map(NaturalCurve::new);
        let apply = |i: usize, x: f64| match &splines[i] {
            Some(s) => s.value(x),
            None if e.curves[i] == [0.; 3] => x,
            None => f64::from(curve_value(x as f32, e.curves[i])),
        };
        // Apply the channel first and the RGB master last, without rounding
        // between them. A 16-bit intermediate is visible on steep slopes.
        return Some(std::array::from_fn(|channel| {
            (0..=u16::MAX)
                .map(|code| {
                    let mut x = f64::from(code) / 65535.;
                    if e.levels != [0.; 2] || e.tone_ends != [0.; 2] {
                        x = f64::from(levels(x as f32));
                    }
                    let y = apply(0, apply(channel + 1, x));
                    (y * 65535.).round() as u16
                })
                .collect()
        }));
    }

    // Preserve the original master-first order, f32 arithmetic and both
    // quantization steps for existing recipes. Compose tables once per render.
    let linear = |i: usize, x: f32| {
        let y = if e.free_curves[i].active {
            free_curve_value(x, &e.free_curves[i])
        } else {
            curve_value(x, e.curves[i])
        };
        (y * 65535.).round() as u16
    };
    let master: Vec<_> = (0..=u16::MAX)
        .map(|j| linear(0, levels(f32::from(j) / 65535.)))
        .collect();
    Some(std::array::from_fn(|i| {
        master
            .iter()
            .map(|&j| linear(i + 1, f32::from(j) / 65535.))
            .collect()
    }))
}

fn detail(mut img: Rgb16, e: &Edits, report: &Reporter<'_>) -> Rgb16 {
    if e.denoise > 0. {
        report(Progress::Denoise);
        denoise::reduce(&mut img, e.denoise);
    }
    for (sigma, amount, step) in [
        (1.25, e.sharpness, Progress::Sharpen),
        (2.4, e.mid_sharp * 0.55, Progress::Sharpen),
        (0.8, e.quick_sharp * 0.6, Progress::Sharpen),
        (4.0, e.clarity * 0.55, Progress::Clarity),
    ] {
        if amount == 0. {
            continue;
        }
        report(step);
        if img.len() >= 3 * 65536 && img.width() >= 32 && img.height() >= 32 {
            img = if amount > 0. {
                apple_detail::filter_edge_protected(&img, sigma, amount)
            } else {
                apple_detail::filter(&img, sigma, Some(amount))
            };
            continue;
        }
        let blur = image::imageops::blur(&img, sigma);
        for (p, b) in img.pixels_mut().zip(blur.pixels()) {
            for c in 0..3 {
                let old = p[c] as f32;
                let diffuse = b[c] as f32;
                let v = old + amount * (old - diffuse);
                p[c] = v.clamp(0., 65535.).round() as u16;
            }
        }
    }
    img
}
/// Map a post-crop display point to its pre-manual-geometry, EXIF-oriented image position.
/// The displayed aspect is width/height after cropping.
pub fn local_position(
    point: [f32; 2],
    edits: &Edits,
    display_aspect: f32,
    inverse: bool,
) -> Option<[f32; 2]> {
    let e = edits.independent_effective();
    if !display_aspect.is_finite() || display_aspect <= 0. {
        return None;
    }
    let [l, t, r, b] = e.crop;
    let cw = 1. - l - r;
    let ch = 1. - t - b;
    let fw = display_aspect * ch / cw;
    let fh = 1.;
    let (s, c) = e.straighten.to_radians().sin_cos();
    let (mut u, mut v) = (point[0], point[1]);
    if inverse {
        u = l + u * cw;
        v = t + v * ch;
        [u, v] = crate::photo::manual_geometry([u, v], &e, true);
        let x = (u - 0.5) * fw;
        let y = (v - 0.5) * fh;
        u = (c * x + s * y) / fw + 0.5;
        v = (-s * x + c * y) / fh + 0.5;
        for _ in 0..e.turns {
            (u, v) = (v, 1. - u);
        }
    } else {
        for _ in 0..e.turns {
            (u, v) = (1. - v, u);
        }
        let x = (u - 0.5) * fw;
        let y = (v - 0.5) * fh;
        [u, v] = crate::photo::manual_geometry(
            [(c * x - s * y) / fw + 0.5, (s * x + c * y) / fh + 0.5],
            &e,
            false,
        );
        u = (u - l) / cw;
        v = (v - t) / ch;
    }
    ((0.0..=1.).contains(&u) && (0.0..=1.).contains(&v)).then_some([u, v])
}
fn local_color(img: &mut Rgb16, e: &Edits) {
    use rayon::prelude::*;
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return;
    }
    for p in e
        .local
        .iter()
        .filter(|p| p.active && (p.ev != 0. || p.saturation != 0.))
    {
        let cx = p.position[0] * w.saturating_sub(1) as f32;
        let cy = p.position[1] * h.saturating_sub(1) as f32;
        let radius = p.radius * w.min(h) as f32;
        let x0 = (cx - radius).floor().max(0.) as u32;
        let x1 = ((cx + radius).ceil() as u32).min(w - 1);
        let y0 = (cy - radius).floor().max(0.) as u32;
        let y1 = ((cy + radius).ceil() as u32).min(h - 1);
        // Keep the editable point order, but within one point each destination
        // pixel is independent. Limit traversal to the bounding rectangle.
        let apply = |y: u32, row: &mut [u16]| {
            let pixels = row.as_chunks_mut::<3>().0;
            for (x, rgb) in pixels
                .iter_mut()
                .enumerate()
                .take(x1 as usize + 1)
                .skip(x0 as usize)
            {
                let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt() / radius;
                if d >= 1. {
                    continue;
                }
                let k = 1. - d * d * (3. - 2. * d);
                let gain = (p.ev * k / 2.2).exp2();
                let mut out = rgb.map(|v| v as f32 / 65535. * gain);
                let l = 0.2126 * out[0] + 0.7152 * out[1] + 0.0722 * out[2];
                out = out.map(|v| l + (v - l) * (1. + p.saturation * k));
                *rgb = out.map(|v| (v.clamp(0., 1.) * 65535.).round() as u16);
            }
        };
        let stride = w as usize * 3;
        let rows = &mut img.as_mut()[y0 as usize * stride..(y1 as usize + 1) * stride];
        if u64::from(x1 - x0 + 1) * u64::from(y1 - y0 + 1) < 65536 {
            for (i, row) in rows.chunks_exact_mut(stride).enumerate() {
                apply(y0 + i as u32, row);
            }
        } else {
            rows.par_chunks_mut(stride)
                .enumerate()
                .for_each(|(i, row)| apply(y0 + i as u32, row));
        }
    }
}
fn clone_patches(img: &mut Rgb16, e: &Edits) {
    if !e.patches.iter().any(|p| p.active) {
        return;
    }
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return;
    }
    // All patches sample the same original before any destination changes.
    // Snapshot only the needed source rectangles for ordinary small spots;
    // choose one full clone if many large rectangles would allocate more.
    let active: Vec<_> = e.patches.iter().filter(|p| p.active).collect();
    let bounds: Vec<_> = active
        .iter()
        .map(|p| {
            let sx = p.source[0] * w.saturating_sub(1) as f32;
            let sy = p.source[1] * h.saturating_sub(1) as f32;
            let rad = p.radius * w.min(h) as f32 + 2.; // nearest sample + float edge margin
            let x = (sx - rad).floor().max(0.) as u32;
            let y = (sy - rad).floor().max(0.) as u32;
            let x1 = ((sx + rad).ceil() as u32).min(w - 1);
            let y1 = ((sy + rad).ceil() as u32).min(h - 1);
            (x, y, x1 - x + 1, y1 - y + 1)
        })
        .collect();
    let area: u64 = bounds
        .iter()
        .map(|&(_, _, bw, bh)| u64::from(bw) * u64::from(bh))
        .sum();
    let full = (area >= u64::from(w) * u64::from(h)).then(|| img.clone());
    let snapshots: Vec<_> = if full.is_none() {
        bounds
            .iter()
            .map(|&(x, y, bw, bh)| image::imageops::crop_imm(img, x, y, bw, bh).to_image())
            .collect()
    } else {
        Vec::new()
    };
    for (i, p) in active.into_iter().enumerate() {
        let tx = p.target[0] * w.saturating_sub(1) as f32;
        let ty = p.target[1] * h.saturating_sub(1) as f32;
        let sx = p.source[0] * w.saturating_sub(1) as f32;
        let sy = p.source[1] * h.saturating_sub(1) as f32;
        let rad = p.radius * w.min(h) as f32;
        let x0 = (tx - rad).floor().max(0.) as u32;
        let x1 = ((tx + rad).ceil() as u32).min(w - 1);
        let y0 = (ty - rad).floor().max(0.) as u32;
        let y1 = ((ty + rad).ceil() as u32).min(h - 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let dx = x as f32 - tx;
                let dy = y as f32 - ty;
                let d = (dx * dx + dy * dy).sqrt() / rad;
                if d >= 1. {
                    continue;
                }
                let xx = (sx + dx).round();
                let yy = (sy + dy).round();
                if xx < 0. || xx >= w as f32 || yy < 0. || yy >= h as f32 {
                    continue;
                }
                let k = 1. - d * d * (3. - 2. * d);
                let old = img[(x, y)];
                let sample = if let Some(original) = &full {
                    original[(xx as u32, yy as u32)]
                } else {
                    let (bx, by, _, _) = bounds[i];
                    snapshots[i][(xx as u32 - bx, yy as u32 - by)]
                };
                img[(x, y)] = image::Rgb(std::array::from_fn(|i| {
                    (old[i] as f32 * (1. - k) + sample[i] as f32 * k).round() as u16
                }));
            }
        }
    }
}
#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn per_pixel_mut(img: &mut Rgb16, f: impl Fn(u32, u32, &mut [u16; 3]) + Sync) {
    use rayon::prelude::*;
    let w = img.width() as usize;
    if w == 0 {
        return;
    }
    let pixels = img.as_mut().as_chunks_mut::<3>().0;
    // One row index per row handles coordinates without two runtime integer
    // divisions per pixel. Keep contiguous multi-row chunks so Rayon never
    // schedules one task per narrow row.
    let rows_per_job = (16_384 / w).max(1);
    let apply = |first_y: usize, rows: &mut [[u16; 3]]| {
        for (dy, row) in rows.chunks_mut(w).enumerate() {
            for (x, p) in row.iter_mut().enumerate() {
                f(x as u32, (first_y + dy) as u32, p);
            }
        }
    };
    if pixels.len() < 65_536 {
        apply(0, pixels);
    } else {
        pixels
            .par_chunks_mut(rows_per_job * w)
            .enumerate()
            .for_each(|(i, rows)| apply(i * rows_per_job, rows));
    }
}

#[test]
fn row_chunks_preserve_exact_pixel_coordinates() {
    for (w, h) in [
        (0, 0),
        (3, 6),
        (1, 70_000),
        (11, 6000),
        (257, 260),
        (20_000, 4),
    ] {
        let mut got = Rgb16::new(w, h);
        let pixel = |x: u32, y: u32| image::Rgb([x as u16, y as u16, (x ^ y) as u16]);
        per_pixel_mut(&mut got, |x, y, p| *p = pixel(x, y).0);
        assert_eq!(got, Rgb16::from_fn(w, h, pixel));
        assert_eq!(parallel_image(w, h, pixel), got);
    }
}

fn parallel_image(w: u32, h: u32, f: impl Fn(u32, u32) -> image::Rgb<u16> + Sync) -> Rgb16 {
    if u64::from(w) * u64::from(h) < 65536 {
        return Rgb16::from_fn(w, h, f);
    }
    let mut dst = Rgb16::new(w, h);
    per_pixel_mut(&mut dst, |x, y, p| *p = f(x, y).0);
    dst
}

fn skin_adjust(img: &mut Rgb16, e: &Edits) {
    if e.skin_softness == 0. && e.skin_tone == 0. {
        return;
    }
    let smooth = if e.skin_softness > 0. {
        let blur = if img.len() >= 3 * 65536 && img.width() >= 32 && img.height() >= 32 {
            apple_detail::filter(img, 2.5, None)
        } else {
            image::imageops::blur(img, 2.5)
        };
        Some(blur)
    } else {
        None
    };
    per_pixel_mut(img, |x, y, p| {
        let [r, g, b] = p.map(|v| v as f32 / 65535.);
        let yv = 0.299 * r + 0.587 * g + 0.114 * b;
        let cb = 0.5 - 0.168736 * r - 0.331264 * g + 0.5 * b;
        let cr = 0.5 + 0.5 * r - 0.418688 * g - 0.081312 * b;
        // C1 smoothstep skin locus (no hard discontinuities at cheek/shadow borders).
        let w = smoothstep(0.06, 0.16, yv)
            * smoothstep(0.0, 0.05, r - g)
            * smoothstep(0.28, 0.38, cb)
            * (1. - smoothstep(0.50, 0.60, cb))
            * smoothstep(0.49, 0.55, cr)
            * (1. - smoothstep(0.64, 0.72, cr));
        if w <= 1e-4 {
            return;
        }
        let mut out = p.map(f32::from);
        if let Some(s) = &smooth {
            let q = s[(x, y)].0.map(f32::from);
            // Protect fine high-contrast edges (eyelashes, lips) from blurring.
            let diff = ((out[0] - q[0]).abs() + (out[1] - q[1]).abs() + (out[2] - q[2]).abs())
                / (3. * 65535.);
            let edge_keep = 1. / (1. + (diff * 14.).powi(2));
            let k = e.skin_softness * w * 0.68 * edge_keep;
            for i in 0..3 {
                out[i] = out[i] * (1. - k) + q[i] * k;
            }
        }
        if e.skin_tone != 0. {
            // Luminance-preserving warm/rose shift in opponent space.
            let shift = e.skin_tone * w * 0.10 * (0.299 * out[0] + 0.587 * out[1] + 0.114 * out[2]);
            let dr = shift;
            let db = -shift * 1.15;
            let dg = -(0.299 * dr + 0.114 * db) / 0.587;
            out[0] += dr;
            out[1] += dg;
            out[2] += db;
        }
        *p = out.map(|v| v.clamp(0., 65535.).round() as u16);
    });
}
fn vignette(img: &mut Rgb16, e: &Edits) {
    if e.vignette == 0. {
        return;
    }
    let (w, h) = img.dimensions();
    per_pixel_mut(img, |x, y, p| {
        let nx = 2. * x as f32 / w.max(1) as f32 - 1.;
        let ny = 2. * y as f32 / h.max(1) as f32 - 1.;
        let gain = (e.vignette * (nx * nx + ny * ny) / 2.).exp2();
        for v in p.iter_mut() {
            *v = (*v as f32 * gain).clamp(0., 65535.).round() as u16;
        }
    });
}
fn warp_geometry(img: &Rgb16, e: &Edits) -> Rgb16 {
    let (w, h) = img.dimensions();
    parallel_image(w, h, |x, y| {
        let [u, v] = crate::photo::manual_geometry(
            [
                x as f32 / w.saturating_sub(1).max(1) as f32,
                y as f32 / h.saturating_sub(1).max(1) as f32,
            ],
            e,
            true,
        );
        if !(0.0..=1.).contains(&u) || !(0.0..=1.).contains(&v) {
            return image::Rgb([0; 3]);
        }
        let ix = u * w.saturating_sub(1) as f32;
        let iy = v * h.saturating_sub(1) as f32;
        let x0 = ix.floor() as u32;
        let x1 = (x0 + 1).min(w - 1);
        let y0 = iy.floor() as u32;
        let y1 = (y0 + 1).min(h - 1);
        let fx = ix - x0 as f32;
        let fy = iy - y0 as f32;
        image::Rgb(std::array::from_fn(|i| {
            let a = img[(x0, y0)][i] as f32 * (1. - fx) + img[(x1, y0)][i] as f32 * fx;
            let b = img[(x0, y1)][i] as f32 * (1. - fx) + img[(x1, y1)][i] as f32 * fx;
            (a * (1. - fy) + b * fy).round() as u16
        }))
    })
}
fn film_grain(img: &mut Rgb16, e: &Edits) {
    if e.grain == 0. {
        return;
    }
    per_pixel_mut(img, |x, y, p| {
        let mut h = x.wrapping_mul(0x9e3779b9) ^ y.wrapping_mul(0x85ebca6b) ^ e.grain_seed;
        h ^= h >> 16;
        h = h.wrapping_mul(0x7feb352d);
        h ^= h >> 15;
        h = h.wrapping_mul(0x846ca68b);
        h ^= h >> 16;
        let noise = (h as f32 / u32::MAX as f32 - 0.5) * 5000. * e.grain;
        for c in p.iter_mut() {
            *c = (*c as f32 + noise).clamp(0., 65535.).round() as u16;
        }
    });
}
/// Clockwise rotation around frame center, same canvas size and black outside data.
fn straighten(img: &Rgb16, angle: f32) -> Rgb16 {
    if angle == 0. {
        return img.clone();
    }
    let (w, h) = img.dimensions();
    let (s, c) = angle.to_radians().sin_cos();
    let cx = (w as f32 - 1.) / 2.;
    let cy = (h as f32 - 1.) / 2.;
    parallel_image(w, h, |x, y| {
        let dx = x as f32 - cx;
        let dy = y as f32 - cy;
        let ix = c * dx + s * dy + cx;
        let iy = -s * dx + c * dy + cy;
        if ix < 0. || iy < 0. || ix > w as f32 - 1. || iy > h as f32 - 1. {
            return image::Rgb([0; 3]);
        }
        let x0 = ix.floor() as u32;
        let y0 = iy.floor() as u32;
        let x1 = (x0 + 1).min(w - 1);
        let y1 = (y0 + 1).min(h - 1);
        let fx = ix - x0 as f32;
        let fy = iy - y0 as f32;
        image::Rgb(std::array::from_fn(|i| {
            let a = img[(x0, y0)][i] as f32 * (1. - fx) + img[(x1, y0)][i] as f32 * fx;
            let b = img[(x0, y1)][i] as f32 * (1. - fx) + img[(x1, y1)][i] as f32 * fx;
            (a * (1. - fy) + b * fy).round() as u16
        }))
    })
}
/// Approximate gray point balance using non-clipped 8-bit preview samples.
pub fn gray_balance(rgb: [u8; 3], warmth: f32, tint: f32) -> Option<(f32, f32)> {
    if rgb.iter().any(|v| *v < 8 || *v > 247) {
        return None;
    }
    let inv = |x: u8| {
        let v = f32::from(x) / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let [r, g, b] = rgb.map(inv);
    let dr = (g / r).log2();
    let db = (g / b).log2();
    Some((
        (warmth + (dr - db) / 1.3).clamp(-1., 1.),
        (tint + (dr + db) / 1.2).clamp(-1., 1.),
    ))
}
impl LinearRgb {
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Estimate physically grounded Auto White Balance (AWB) from linear scene pixels.
    pub fn estimate_awb(&self) -> Option<awb::AwbEstimate> {
        awb::estimate(&self.pixels)
    }

    pub fn preview(&self, long_edge: u32) -> Self {
        let step = self
            .width
            .max(self.height)
            .div_ceil(long_edge.max(1))
            .max(1);
        let width = self.width.div_ceil(step);
        let height = self.height.div_ceil(step);
        let pixels = self
            .pixels
            .chunks(self.width as usize)
            .step_by(step as usize)
            .flat_map(|row| row.iter().step_by(step as usize).copied())
            .collect();
        Self {
            orientation: self.orientation,
            width,
            height,
            pixels: LinearPixels::Vec(pixels),
        }
    }

    /// Sample an already developed linear frame using precisely the same grid
    /// as the sparse RAW developer, with the ordinary preview storage policy.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    pub(crate) fn sampled_preview_buffer(&self, long_edge: u32) -> Result<Self> {
        use rayon::prelude::*;
        let step = self
            .width
            .max(self.height)
            .div_ceil(long_edge.max(1))
            .max(1);
        let width = self.width.div_ceil(step);
        let height = self.height.div_ceil(step);
        let len = (width as usize)
            .checked_mul(height as usize)
            .ok_or("oversized preview")?;
        let mut pixels = take_preview_buf(len)?;
        if width != 0 {
            pixels
                .par_chunks_mut(width as usize)
                .enumerate()
                .for_each(|(y, row)| {
                    let src = y * step as usize * self.width as usize;
                    for (x, dst) in row.iter_mut().enumerate() {
                        *dst = self.pixels[src + x * step as usize];
                    }
                });
        }
        Ok(Self {
            orientation: self.orientation,
            width,
            height,
            pixels: pixels.into_linear_pixels(),
        })
    }

    /// Consume a calibration frame after the full-resolution measurement.
    /// Sparse source indices never precede the destination index, so compact
    /// in place and release surplus capacity on ordinary Vec-backed hosts.
    pub(crate) fn into_sampled_preview(self, long_edge: u32) -> Result<Self> {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            self.sampled_preview_buffer(long_edge)
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        {
            let mut source = self;
            let step = source
                .width
                .max(source.height)
                .div_ceil(long_edge.max(1))
                .max(1);
            let width = source.width.div_ceil(step);
            let height = source.height.div_ceil(step);
            let len = (width as usize)
                .checked_mul(height as usize)
                .ok_or("oversized preview")?;
            let LinearPixels::Vec(mut pixels) =
                std::mem::replace(&mut source.pixels, LinearPixels::Vec(Vec::new()));
            for y in 0..height as usize {
                for x in 0..width as usize {
                    let dst = y * width as usize + x;
                    let src = y * step as usize * source.width as usize + x * step as usize;
                    pixels[dst] = pixels[src];
                }
            }
            pixels.truncate(len);
            pixels.shrink_to_fit();
            if pixels.capacity() > len.saturating_mul(2) {
                let mut preview = take_preview_buf(len)?;
                preview.copy_from_slice(&pixels);
                return Ok(Self {
                    orientation: source.orientation,
                    width,
                    height,
                    pixels: preview.into_linear_pixels(),
                });
            }
            Ok(Self {
                orientation: source.orientation,
                width,
                height,
                pixels: LinearPixels::Vec(pixels),
            })
        }
    }

    #[cfg(test)]
    fn verify_sample_compaction() {
        for (w, h, edge) in [(1, 97, 10), (33, 17, 9), (257, 259, 128), (8, 6, 20)] {
            let p = (0..w * h)
                .map(|i| [i as f32, (i * 3) as f32, (i * 7) as f32])
                .collect::<Vec<_>>();
            let source = Self {
                orientation: image::metadata::Orientation::Rotate90,
                width: w,
                height: h,
                pixels: LinearPixels::Vec(p),
            };
            let expected = source.preview(edge);
            let actual = source.into_sampled_preview(edge).unwrap();
            assert_eq!(
                (expected.width, expected.height, expected.orientation),
                (actual.width, actual.height, actual.orientation)
            );
            assert_eq!(&*expected.pixels, &*actual.pixels);
            #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
            {
                let LinearPixels::Vec(v) = &actual.pixels;
                assert!(v.capacity() <= v.len() * 2);
            }
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            if let LinearPixels::Vec(v) = &actual.pixels {
                assert!(v.capacity() <= v.len() * 2);
            }
        }
    }
    /// Compute the usual unscaled display preview directly from linear data.
    /// No new color policy: match the production RGB16 transfer followed by
    /// full-range 8-bit quantization exactly. Return None for non-linear edits,
    /// resampling, invalid input or an allocation failure so callers use the
    /// standard 16-bit render path. Export remains on the RGB16 path.
    pub fn display_rgb8(&self, e: &Edits, max_edge: u32) -> Option<DisplayPreview> {
        use image::metadata::Orientation as O;
        use rayon::prelude::*;
        e.validate().ok()?;
        let e = e.independent_effective().appearance();
        let allowed = Edits {
            ev: e.ev,
            warmth: e.warmth,
            tint: e.tint,
            wb_kelvin: e.wb_kelvin,
            wb_preset: e.wb_preset,
            turns: e.turns,
            ..Default::default()
        };
        if e != allowed
            || self.width > max_edge
            || self.height > max_edge
            || self.width == 0
            || self.height == 0
        {
            return None;
        }
        let w = self.width as usize;
        let h = self.height as usize;
        let len = w.checked_mul(h)?;
        if len != self.pixels.len() || len > u32::MAX as usize {
            return None;
        }
        let orientation = combine_orientation(self.orientation, e.turns);
        let (out_w, out_h) = match orientation {
            O::Rotate90 | O::Rotate270 | O::Rotate90FlipH | O::Rotate270FlipH => (h, w),
            _ => (w, h),
        };
        // Match the fused RGB16 path's threshold, rather than switching to an
        // approximate 8-bit gamma LUT with different half-code boundaries.
        let table = (len >= 256 * 1024).then(transfer::table);
        let gains = linear_gains(&e);
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(len).ok()?;
        pixels.resize(len, [0u8; 3]);
        let convert =
            |src: [f32; 3], dst: &mut [u8; 3], hist: &mut [[u32; 256]; 3]| -> Option<()> {
                if !src.iter().all(|v| v.is_finite()) {
                    return None;
                }
                for c in 0..3 {
                    let x = src[c] * gains[c];
                    let v = if let Some(table) = table {
                        transfer::encode(table, x)
                    } else {
                        srgb(x)
                    };
                    let byte = ((u32::from(v) + 128) / 257) as u8;
                    dst[c] = byte;
                    hist[c][byte as usize] += 1;
                }
                Some(())
            };
        let merge = |mut a: [[u32; 256]; 3], b: [[u32; 256]; 3]| -> Option<[[u32; 256]; 3]> {
            for c in 0..3 {
                for n in 0..256 {
                    a[c][n] += b[c][n];
                }
            }
            Some(a)
        };
        let bins = if orientation == O::NoTransforms {
            pixels
                .par_chunks_mut(65536)
                .zip(self.pixels.par_chunks(65536))
                .map(|(dst, src)| {
                    let mut hist = [[0u32; 256]; 3];
                    for (d, &x) in dst.iter_mut().zip(src) {
                        convert(x, d, &mut hist)?;
                    }
                    Some(hist)
                })
                .try_reduce(|| [[0; 256]; 3], merge)?
        } else {
            const TILE: usize = 32;
            pixels
                .par_chunks_mut(TILE * out_w)
                .enumerate()
                .map(|(band, rows)| {
                    let mut hist = [[0u32; 256]; 3];
                    let oy0 = band * TILE;
                    for ox0 in (0..out_w).step_by(TILE) {
                        let ox1 = (ox0 + TILE).min(out_w);
                        for (local_y, row) in rows.chunks_exact_mut(out_w).enumerate() {
                            let oy = oy0 + local_y;
                            for (ox, dst) in row.iter_mut().enumerate().take(ox1).skip(ox0) {
                                let (sx, sy) = match orientation {
                                    O::FlipHorizontal => (w - 1 - ox, oy),
                                    O::Rotate180 => (w - 1 - ox, h - 1 - oy),
                                    O::FlipVertical => (ox, h - 1 - oy),
                                    O::Rotate90FlipH => (oy, ox),
                                    O::Rotate90 => (oy, h - 1 - ox),
                                    O::Rotate270FlipH => (w - 1 - oy, h - 1 - ox),
                                    O::Rotate270 => (w - 1 - oy, ox),
                                    O::NoTransforms => (ox, oy),
                                };
                                convert(self.pixels[sy * w + sx], dst, &mut hist)?;
                            }
                        }
                    }
                    Some(hist)
                })
                .try_reduce(|| [[0; 256]; 3], merge)?
        };
        Some((out_w as u32, out_h as u32, pixels, bins))
    }

    pub fn render(&self, ev: f32) -> Result<Rgb16> {
        self.render_edits(&Edits {
            ev,
            ..Default::default()
        })
    }
    pub fn render_edits(&self, e: &Edits) -> Result<Rgb16> {
        self.render_with_progress(e, &|_| {})
    }
    pub(crate) fn render_with_progress(&self, e: &Edits, report: &Reporter<'_>) -> Result<Rgb16> {
        self.render_with_progress_and_assets(e, report, &crate::mask_assets::MaskAssets::default())
    }
    pub fn render_edits_with_assets(
        &self,
        e: &Edits,
        assets: &crate::mask_assets::MaskAssets,
    ) -> Result<Rgb16> {
        self.render_with_progress_and_assets(e, &|_| {}, assets)
    }
    pub fn render_with_progress_and_assets(
        &self,
        e: &Edits,
        report: &Reporter<'_>,
        assets: &crate::mask_assets::MaskAssets,
    ) -> Result<Rgb16> {
        e.validate()?;
        let effective = e.independent_effective();
        let simple_only = effective.camera_fit.is_none_or(|c| {
            !c.tone && c.chroma.is_none_or(|n| !n.enabled) && !(c.geometry && c.has_radial())
        }) && !has_curve_tables(&effective)
            && effective.mid == 0.
            && effective.lch == [0.; 3]
            && neutral_tone(&effective)
            && !effective.monochrome
            && !effective.patches.iter().any(|p| p.active)
            && effective.skin_softness == 0.
            && effective.skin_tone == 0.
            && effective.vignette == 0.
            && !effective
                .local
                .iter()
                .any(|p| p.active && (p.ev != 0. || p.saturation != 0.))
            && !effective.masks.affects_image()
            && effective.denoise == 0.
            && effective.sharpness == 0.
            && effective.mid_sharp == 0.
            && effective.quick_sharp == 0.
            && effective.clarity == 0.
            && effective.grain == 0.
            && effective.straighten == 0.
            && effective.perspective == [0.; 2]
            && effective.distortion == 0.
            && effective.crop == [0.; 4];
        let len = self.width as usize * self.height as usize;
        if simple_only && len >= 256 * 1024 {
            let combined = combine_orientation(self.orientation, effective.turns);
            let gains = linear_gains(&effective);
            let table = transfer::table();
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            let (out_w, out_h) = match combined {
                image::metadata::Orientation::Rotate90
                | image::metadata::Orientation::Rotate270
                | image::metadata::Orientation::Rotate90FlipH
                | image::metadata::Orientation::Rotate270FlipH => (self.height, self.width),
                _ => (self.width, self.height),
            };
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            if let Some(raw) = nefkon_apple::render_simple_rgb16(
                &self.pixels,
                self.width as usize,
                self.height as usize,
                gains,
                table,
                combined.to_exif(),
            ) && let Some(img) = Rgb16::from_raw(out_w, out_h, raw)
            {
                report(Progress::ColorBlock {
                    pixels: len,
                    total: len,
                });
                report(Progress::Local);
                report(Progress::Geometry);
                return Ok(img);
            }
            #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
            {
                if let Some(img) = fused_simple_rgb16(
                    &self.pixels,
                    self.width as usize,
                    self.height as usize,
                    gains,
                    table,
                    combined,
                )? {
                    report(Progress::ColorBlock {
                        pixels: len,
                        total: len,
                    });
                    report(Progress::Local);
                    report(Progress::Geometry);
                    return Ok(img);
                }
            }
        }
        render_into(
            Rgb16::new(self.width, self.height),
            self.orientation,
            e,
            report,
            |i, _| self.pixels[i],
            None,
            assets,
        )
    }

    /// Selected alpha in the same geometry and prepared resolution as render_edits.
    /// This explicit path cannot affect the normal preview or full image output.
    pub fn render_mask_preview(&self, edit: &Edits, layer: usize) -> Result<Rgb16> {
        self.render_mask_preview_with_assets(
            edit,
            layer,
            &crate::mask_assets::MaskAssets::default(),
        )
    }
    pub fn render_mask_preview_with_assets(
        &self,
        edit: &Edits,
        layer: usize,
        assets: &crate::mask_assets::MaskAssets,
    ) -> Result<Rgb16> {
        render_into(
            Rgb16::new(self.width, self.height),
            self.orientation,
            edit,
            &|_| {},
            |i, _| self.pixels[i],
            Some(MaskPreviewKind::Alpha(layer)),
            assets,
        )
    }

    pub fn render_mask_base_preview(&self, edit: &Edits) -> Result<Rgb16> {
        self.render_mask_base_preview_with_assets(edit, &crate::mask_assets::MaskAssets::default())
    }
    pub fn render_mask_base_preview_with_assets(
        &self,
        edit: &Edits,
        assets: &crate::mask_assets::MaskAssets,
    ) -> Result<Rgb16> {
        render_into(
            Rgb16::new(self.width, self.height),
            self.orientation,
            edit,
            &|_| {},
            |i, _| self.pixels[i],
            Some(MaskPreviewKind::BaseColor),
            assets,
        )
    }
}

fn combine_orientation(
    base: image::metadata::Orientation,
    turns: u8,
) -> image::metadata::Orientation {
    use image::metadata::Orientation as O;
    let mut o = base;
    for _ in 0..(turns % 4) {
        o = match o {
            O::NoTransforms => O::Rotate90,
            O::Rotate90 => O::Rotate180,
            O::Rotate180 => O::Rotate270,
            O::Rotate270 => O::NoTransforms,
            O::FlipHorizontal => O::Rotate270FlipH,
            O::Rotate270FlipH => O::FlipVertical,
            O::FlipVertical => O::Rotate90FlipH,
            O::Rotate90FlipH => O::FlipHorizontal,
        };
    }
    o
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
fn fused_simple_rgb16(
    linear: &[[f32; 3]],
    w: usize,
    h: usize,
    gains: [f32; 3],
    table: &[u32],
    orientation: image::metadata::Orientation,
) -> Result<Option<Rgb16>> {
    use image::metadata::Orientation as O;
    use rayon::prelude::*;
    let (out_w, out_h) = match orientation {
        O::Rotate90 | O::Rotate270 | O::Rotate90FlipH | O::Rotate270FlipH => (h, w),
        _ => (w, h),
    };
    let count = w.checked_mul(h).ok_or("oversized RGB16 dimensions")?;
    if count != linear.len() {
        return Err("invalid RGB16 source dimensions".into());
    }
    // One fallible allocation, rather than reserving a never-used full frame
    // followed by the real parallel collect. Reuse that allocation for output.
    let mut collected: Vec<[u16; 3]> = Vec::new();
    collected
        .try_reserve_exact(count)
        .map_err(|_| "insufficient memory for RGB16 output")?;
    collected.resize(count, [0; 3]);
    let [g0, g1, g2] = gains;
    let convert = |rgb: [f32; 3]| -> Result<[u16; 3]> {
        if !rgb.iter().all(|v| v.is_finite()) {
            return Err("non-finite linear sample".into());
        }
        Ok([
            transfer::encode(table, rgb[0] * g0),
            transfer::encode(table, rgb[1] * g1),
            transfer::encode(table, rgb[2] * g2),
        ])
    };
    if orientation == O::NoTransforms {
        collected
            .par_iter_mut()
            .zip(linear.par_iter())
            .with_min_len(16384)
            .try_for_each(|(dst, &src)| -> Result<()> {
                *dst = convert(src)?;
                Ok(())
            })?;
    } else if out_w != 0 && out_h != 0 {
        // Output bands own disjoint rows. Traverse 32x32 tiles so 90/270-degree
        // orientations repeatedly use the same source cache lines before advancing.
        const TILE: usize = 32;
        collected
            .par_chunks_mut(TILE * out_w)
            .enumerate()
            .try_for_each(|(band, rows)| -> Result<()> {
                let oy0 = band * TILE;
                let height = rows.len() / out_w;
                for ox0 in (0..out_w).step_by(TILE) {
                    let ox1 = (ox0 + TILE).min(out_w);
                    for (local_y, row) in rows.chunks_exact_mut(out_w).enumerate().take(height) {
                        let oy = oy0 + local_y;
                        for (ox, dst) in row.iter_mut().enumerate().take(ox1).skip(ox0) {
                            let (sx, sy) = match orientation {
                                O::FlipHorizontal => (w - 1 - ox, oy),
                                O::Rotate180 => (w - 1 - ox, h - 1 - oy),
                                O::FlipVertical => (ox, h - 1 - oy),
                                O::Rotate90FlipH => (oy, ox),
                                O::Rotate90 => (oy, h - 1 - ox),
                                O::Rotate270FlipH => (w - 1 - oy, h - 1 - ox),
                                O::Rotate270 => (w - 1 - oy, ox),
                                O::NoTransforms => (ox, oy),
                            };
                            *dst = convert(linear[sy * w + sx])?;
                        }
                    }
                }
                Ok(())
            })?;
    }
    Ok(Rgb16::from_raw(
        out_w as u32,
        out_h as u32,
        collected.into_flattened(),
    ))
}

fn orient_rgb16(pixels: Rgb16, orientation: image::metadata::Orientation) -> Rgb16 {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        use image::metadata::Orientation::{Rotate90, Rotate270};
        let (w, h) = pixels.dimensions();
        if matches!(orientation, Rotate90 | Rotate270)
            && pixels.len() >= 3 * 65536
            && let Some(raw) =
                nefkon_apple::rotate_rgb16(&pixels, w as usize, h as usize, orientation == Rotate90)
            && let Some(result) = Rgb16::from_raw(h, w, raw)
        {
            return result;
        }
    }
    let mut out = image::DynamicImage::ImageRgb16(pixels);
    out.apply_orientation(orientation);
    out.into_rgb16()
}

/// Planckian locus chromaticity (Kang et al. 2002) converted to linear sRGB.
fn kelvin_srgb_white(kelvin: f32) -> [f32; 3] {
    let t = f64::from(kelvin.clamp(2500., 10000.));
    let t2 = t * t;
    let t3 = t2 * t;
    let x = if t <= 4000. {
        -0.2661239e9 / t3 - 0.2343589e6 / t2 + 0.8776956e3 / t + 0.179910
    } else {
        -3.0258469e9 / t3 + 2.1070379e6 / t2 + 0.2226347e3 / t + 0.240390
    };
    let x2 = x * x;
    let x3 = x2 * x;
    let y = if t <= 2222. {
        -1.1063814 * x3 - 1.34811020 * x2 + 2.18555832 * x - 0.20219683
    } else if t <= 4000. {
        -0.9549476 * x3 - 1.37418593 * x2 + 2.09137015 * x - 0.16748867
    } else {
        3.0817580 * x3 - 5.87338670 * x2 + 3.75112997 * x - 0.37001483
    };
    let big_x = x / y;
    let big_z = (1. - x - y) / y;
    [
        (3.2404542 * big_x - 1.5371385 - 0.4985314 * big_z).max(0.05) as f32,
        (-0.9692660 * big_x + 1.8760108 + 0.0415560 * big_z).max(0.05) as f32,
        (0.0556434 * big_x - 0.2040259 + 1.0572252 * big_z).max(0.05) as f32,
    ]
}

fn linear_gains(e: &Edits) -> [f32; 3] {
    let gain = e.ev.exp2();
    let [kr, kg, kb] = if e.wb_kelvin == 0 {
        [1., 1., 1.]
    } else {
        let ref_w = kelvin_srgb_white(5500.);
        let cur_w = kelvin_srgb_white(e.wb_kelvin as f32);
        let raw = [
            ref_w[0] / cur_w[0],
            ref_w[1] / cur_w[1],
            ref_w[2] / cur_w[2],
        ];
        let luma = (0.2126 * raw[0] + 0.7152 * raw[1] + 0.0722 * raw[2]).max(1e-4);
        raw.map(|v| v / luma)
    };
    let mut rgb = [
        kr * (e.warmth * 0.65 + e.tint * 0.2).exp2(),
        kg * (-e.tint * 0.4).exp2(),
        kb * (-e.warmth * 0.65 + e.tint * 0.2).exp2(),
    ];
    if e.wb_kelvin != 0 || e.warmth != 0. || e.tint != 0. {
        let luma = (0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]).max(1e-4);
        // Keep mid-gray luminance stable across white balance shifts.
        rgb = rgb.map(|v| v / luma);
    }
    rgb.map(|v| v * gain)
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub struct DisplayInput<'a> {
    pub linear: &'a [[f32; 3]],
    pub aligned: Option<std::sync::Arc<nefkon_apple::AlignedRgb>>,
    pub size: [u32; 2],
    pub orientation: u8,
    pub gains: [f32; 3],
    pub cuts: &'static [f32; 256],
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
impl LinearRgb {
    /// Only additive EV and white balance controls reduce to linear gains.
    /// Conservatively exclude every other field, including future edits.
    pub fn display_input(&self, e: &Edits) -> Option<DisplayInput<'_>> {
        e.validate().ok()?;
        let e = e.independent_effective().appearance();
        let allowed = Edits {
            ev: e.ev,
            warmth: e.warmth,
            tint: e.tint,
            wb_kelvin: e.wb_kelvin,
            wb_preset: e.wb_preset,
            ..Default::default()
        };
        if e != allowed {
            return None;
        }
        let aligned = match &self.pixels {
            LinearPixels::Aligned(a) => Some(std::sync::Arc::clone(a)),
            LinearPixels::Vec(_) => None,
        };
        Some(DisplayInput {
            linear: &self.pixels,
            aligned,
            size: [self.width, self.height],
            orientation: self.orientation.to_exif(),
            gains: linear_gains(&e),
            cuts: display_cuts(),
        })
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn display_cuts() -> &'static [f32; 256] {
    static CUTS: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    // Positive floats are sorted by their bit representation. Use the real
    // CPU transfer curve and both rounding steps, including half-code edges.
    CUTS.get_or_init(|| {
        std::array::from_fn(|code| {
            let (mut lo, mut hi) = (0, 1_f32.to_bits());
            while lo < hi {
                let mid = (lo + hi) / 2;
                let value = (usize::from(srgb(f32::from_bits(mid))) + 128) / 257;
                if value < code {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            f32::from_bits(lo)
        })
    })
}

/// The viewer consumes each plane immediately, so neither a second native
/// decode nor a retained full-resolution overlay is necessary.
pub struct MaskView<'a> {
    pub layer: usize,
    pub sample_base: bool,
    pub overlay_edge: u32,
    pub emit: &'a mut dyn FnMut(Option<usize>, &Rgb16),
    pub cancelled: &'a dyn Fn() -> bool,
}

enum MaskPreviewKind<'a> {
    Alpha(usize),
    BaseColor,
    View(MaskView<'a>),
}

/// Render the normal image and observe the very same pre-mask working colors.
/// The neutral raster path must preserve the input even for a dormant layer.
pub fn adjust_rgb_mask_view(
    mut rgb: Rgb16,
    edit: &Edits,
    assets: &crate::mask_assets::MaskAssets,
    view: MaskView<'_>,
) -> Result<Rgb16> {
    edit.validate()?;
    let effective = edit.independent_effective().appearance();
    let mut global = effective;
    global.masks = Default::default();
    // For local-only edits, skip two transfer lookups per channel. Guard the
    // shortcut once with every possible input on the current math library.
    static IDENTITY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if global == Edits::default()
        && *IDENTITY.get_or_init(|| {
            linear_table()
                .iter()
                .enumerate()
                .all(|(i, &x)| srgb(x) as usize == i)
        })
    {
        effective.masks.verify_assets(assets)?;
        emit_mask_view(
            view,
            &rgb,
            &effective,
            &edit.masks,
            edit.bypass || edit.disabled_groups & 32 != 0,
            assets,
        )?;
        crate::masks::apply_with_assets(&mut rgb, &effective.masks, assets)?;
        return Ok(rgb);
    }
    let passthrough = (effective == Edits::default()).then(|| rgb.clone());
    let table = linear_table();
    let result = render_into(
        rgb,
        image::metadata::Orientation::NoTransforms,
        edit,
        &|_| {},
        |_, p| p.map(|v| table[usize::from(v)]),
        Some(MaskPreviewKind::View(view)),
        assets,
    )?;
    Ok(passthrough.unwrap_or(result))
}


#[inline]
fn finish_global_tone(
    mut out: [u16; 3],
    e: &Edits,
    middle: f32,
    tone_constants: ToneConstants,
    tone_lookup: Option<&[f32]>,
    tables: Option<&CurveTables>,
    encode: impl Fn(f32) -> u16,
) -> [u16; 3] {
    if e.mid != 0. {
        for v in &mut out {
            let x = *v as f32 / 65535.;
            let y = if x <= 0.5 {
                x * 2. * middle
            } else {
                middle + (x - 0.5) * 2. * (1. - middle)
            };
            *v = (y * 65535.).round() as u16;
        }
    }
    out = lch_adjust(
        extra_tone_with_lookup(out, e, tone_constants, tone_lookup),
        e.lch,
        encode,
    );
    if let Some(t) = tables {
        for i in 0..3 {
            out[i] = t[i][out[i] as usize];
        }
    }
    out
}

fn render_into(
    mut pixels: Rgb16,
    orientation: image::metadata::Orientation,
    e: &Edits,
    report: &Reporter<'_>,
    sample: impl Fn(usize, [u16; 3]) -> [f32; 3] + Sync,
    preview: Option<MaskPreviewKind<'_>>,
    assets: &crate::mask_assets::MaskAssets,
) -> Result<Rgb16> {
    e.validate()?;
    if matches!(preview, Some(MaskPreviewKind::Alpha(i)) if i >= crate::masks::MAX_LAYERS) {
        return Err("invalid mask preview layer".into());
    }
    // Keep authored zero-amount layers visible while editing their geometry.
    // The normal rendering copy deliberately drops these neutral layers.
    let authored_mask = &e.masks;
    let mask_bypass = e.bypass || e.disabled_groups & 32 != 0;
    let (width, height) = pixels.dimensions();
    let mut effective = e.independent_effective();
    effective.masks.verify_assets(assets)?;
    let portrait_vivid = effective.style == 2
        && effective
            .camera_fit
            .is_some_and(|c| c.tone && c.vivid_from_portrait == Some(true));
    if portrait_vivid {
        // Replace just the generic vivid preset. Manual contrast, saturation,
        // levels, and curves still run once, in the usual order.
        effective.style = 0;
    }
    let e = &effective;
    let tables = curve_tables(e);
    let tone_constants = ToneConstants::new(e);
    let gains = linear_gains(e);
    let middle = 0.5 + e.mid * 0.4;
    let calibration = e.camera_fit.filter(|c| c.tone).map(|c| (c, c.lut()));
    let radial = calibration
        .as_ref()
        .filter(|(c, _)| c.corner_ev != 0.)
        .map(|(c, _)| {
            let norm = ((width - 1) as f32).powi(2) + ((height - 1) as f32).powi(2);
            let axis = |n: u32| {
                (0..n)
                    .map(|i| {
                        (c.corner_ev * (2. * i as f32 - (n - 1) as f32).powi(2) / norm.max(1.))
                            .exp2()
                    })
                    .collect::<Vec<_>>()
            };
            (axis(width), axis(height))
        });
    // Each pixel uses only its own source sample and immutable tables.
    // Keep global indices for radial calibration and preserve arithmetic order.
    use rayon::prelude::*;
    let len = width as usize * height as usize;
    let tone_lookup = tone_constants.channel_lookup(e, len);
    let samples = &mut pixels.as_mut()[..len * 3];
    let highlight_recovery = (-e.highlights).max(0.).max(e.dynamic_tone);
    let simple = calibration.is_none()
        && tables.is_none()
        && e.mid == 0.
        && e.lch == [0.; 3]
        && neutral_tone(e);
    const BLOCK: usize = 16384;
    let transfer = (len >= 1024 * 1024).then(transfer::table);
    let encode = |x| {
        if let Some(table) = transfer {
            return transfer::encode(table, x);
        }
        srgb(x)
    };
    let convert = |block: usize, dest: &mut [u16]| -> Result<()> {
        let offset = block * BLOCK;
        for (i, target) in dest.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let index = offset + i;
            let rgb = sample(index, *target);
            if !rgb.iter().all(|v| v.is_finite()) {
                return Err("non-finite linear sample".into());
            }
            if simple {
                *target = std::array::from_fn(|i| encode(rgb[i] * gains[i]));
                continue;
            }
            let radial_gain = radial
                .as_ref()
                .map_or(1., |(xs, ys)| xs[index % xs.len()] * ys[index / xs.len()]);
            let scaled = recover_highlights(
                std::array::from_fn(|i| rgb[i] * gains[i] * radial_gain),
                highlight_recovery,
            );
            let mut out = scaled.map(encode);
            if let Some((fit, lut)) = &calibration {
                out = fit.color(out.map(|v| lut[usize::from(v)]));
                if portrait_vivid {
                    out = portrait_to_vivid(out);
                }
            }
            out = finish_global_tone(
                out, e, middle, tone_constants, tone_lookup.as_deref(),
                tables.as_deref(), encode,
            );

            target.copy_from_slice(&out);
        }
        report(Progress::ColorBlock {
            pixels: dest.len() / 3,
            total: len,
        });
        Ok(())
    };
    if len < BLOCK * 4 {
        convert(0, samples)?;
    } else {
        samples
            .par_chunks_mut(BLOCK * 3)
            .enumerate()
            .try_for_each(|(block, dest)| convert(block, dest))?;
    }
    if let Some(noise) = e
        .camera_fit
        .and_then(|fit| fit.chroma)
        .filter(|c| c.enabled)
    {
        report(Progress::Denoise);
        chroma::reduce(&mut pixels, noise);
    }
    report(Progress::Local);
    let mut oriented = orient_rgb16(pixels, orientation);
    clone_patches(&mut oriented, e);
    skin_adjust(&mut oriented, e);
    vignette(&mut oriented, e);
    local_color(&mut oriented, e);
    let img = match preview {
        Some(MaskPreviewKind::Alpha(layer)) => {
            if mask_bypass {
                oriented.as_mut().fill(0);
            } else {
                crate::masks::write_alpha_with_assets(&mut oriented, authored_mask, layer, assets)?;
            }
            oriented
        }
        Some(MaskPreviewKind::BaseColor) => oriented,
        view => {
            if let Some(MaskPreviewKind::View(view)) = view {
                emit_mask_view(view, &oriented, e, authored_mask, mask_bypass, assets)?;
            }
            crate::masks::apply_with_assets(&mut oriented, &e.masks, assets)?;
            let mut img = detail(oriented, e, report);
            if e.grain != 0. {
                report(Progress::Grain);
            }
            film_grain(&mut img, e);
            if e.monochrome {
                monochrome::apply(&mut img, e.bw_mix);
            }
            img
        }
    };
    report(Progress::Geometry);
    finish_geometry(img, e)
}

fn emit_mask_view(
    view: MaskView<'_>,
    oriented: &Rgb16,
    e: &Edits,
    authored: &crate::masks::MaskStack,
    bypass: bool,
    assets: &crate::mask_assets::MaskAssets,
) -> Result<()> {
    if (view.cancelled)() {
        return Err("render cancelled".into());
    }
    if view.layer >= crate::masks::MAX_LAYERS {
        return Ok(());
    }
    let unchanged = e.turns == 0
        && e.straighten == 0.
        && e.perspective == [0.; 2]
        && e.distortion == 0.
        && e.camera_fit.is_none()
        && e.crop == [0.; 4];
    let empty = crate::masks::MaskStack::default();
    let stack = if bypass { &empty } else { authored };
    // Emit small planes synchronously. A malformed optional overlay never
    // replaces the main render. Geometry still runs on full-resolution alpha.
    let small = if unchanged {
        crate::masks::alpha_thumbnail(oriented, stack, view.layer, assets, view.overlay_edge)
    } else {
        None
    };
    let alpha = if let Some(alpha) = small {
        alpha
    } else {
        let mut alpha = oriented.clone();
        if crate::masks::write_alpha_with_assets(&mut alpha, stack, view.layer, assets).is_err() {
            return Ok(());
        }
        finish_geometry(alpha, e)?
    };
    (view.emit)(Some(view.layer), &alpha);
    drop(alpha);
    if view.sample_base && !(view.cancelled)() {
        if unchanged {
            (view.emit)(None, oriented);
        } else {
            (view.emit)(None, &finish_geometry(oriented.clone(), e)?);
        }
    }
    if (view.cancelled)() {
        return Err("render cancelled".into());
    }
    Ok(())
}

fn finish_geometry(mut img: Rgb16, e: &Edits) -> Result<Rgb16> {
    img = match e.turns {
        1 => orient_rgb16(img, image::metadata::Orientation::Rotate90),
        2 => image::imageops::rotate180(&img),
        3 => orient_rgb16(img, image::metadata::Orientation::Rotate270),
        _ => img,
    };
    if e.straighten != 0. {
        img = straighten(&img, e.straighten);
    }
    if e.perspective != [0.; 2]
        || e.distortion != 0.
        || e.camera_fit
            .is_some_and(|fit| fit.geometry && fit.has_radial())
    {
        img = warp_geometry(&img, e);
    }
    if e.crop == [0.; 4] {
        return Ok(img);
    }
    let (w, h) = img.dimensions();
    let [left, top, right, bottom] = e.crop;
    let x = ((w as f32 * left).floor() as u32).min(w - 1);
    let y = ((h as f32 * top).floor() as u32).min(h - 1);
    let cw = (w - x)
        .saturating_sub((w as f32 * right).floor() as u32)
        .max(1);
    let ch = (h - y)
        .saturating_sub((h as f32 * bottom).floor() as u32)
        .max(1);
    Ok(image::imageops::crop_imm(&img, x, y, cw, ch).to_image())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vivid_portrait_keeps_neutrals_ordered_and_preserves_endpoints() {
        let mut last = 0;
        for code in 0..=u16::MAX {
            let [r, g, b] = portrait_to_vivid([code; 3]);
            assert_eq!([g, b], [r, r]);
            assert!(r >= last);
            if code == 0 || code == u16::MAX {
                assert_eq!(r, code);
            }
            last = r;
        }
        let [r, g, b] = portrait_to_vivid([46000, 31000, 22800]);
        assert!(r > g && g > b && r - b > 46000 - 22800);
    }
    #[test]
    fn in_place_raster_matches_linear_pipeline_across_block_boundaries() {
        let src = Rgb16::from_fn(389, 249, |x, y| {
            image::Rgb([(x * 227 + y) as u16, (y * 331 + x) as u16, (x * y) as u16])
        });
        let table = linear_table();
        let linear = LinearRgb {
            width: src.width(),
            height: src.height(),
            orientation: image::metadata::Orientation::NoTransforms,
            pixels: LinearPixels::Vec(
                src.pixels()
                    .map(|p| p.0.map(|v| table[usize::from(v)]))
                    .collect(),
            ),
        };
        let basic = Edits {
            ev: 0.65,
            warmth: -0.2,
            ..Default::default()
        };
        for edit in [
            basic,
            Edits {
                turns: 3,
                contrast: 0.5,
                lch: [0.2, -0.2, 0.4],
                crop: [0.1, 0., 0.05, 0.1],
                ..basic
            },
        ] {
            let got = adjust_rgb(image::DynamicImage::ImageRgb16(src.clone()), &edit).unwrap();
            assert_eq!(got.into_rgb16(), linear.render_edits(&edit).unwrap());
        }
    }
    #[test]
    fn lch_transfer_reuse_preserves_scalar_codes() {
        let table = transfer::table();
        let encode = |x| transfer::encode(table, x);
        let codes = [0, 1, 317, 8021, 32768, 58931, 65534, 65535];
        for a in [
            [0.15, 0.25, -0.08],
            [-1., -1., 1.],
            [1., 1., -1.],
            [0., 0., 0.5],
        ] {
            for r in codes {
                for g in codes {
                    for b in codes {
                        let rgb = [r, g, b];
                        assert_eq!(lch_adjust(rgb, a, encode), lch_adjust(rgb, a, srgb));
                    }
                }
            }
        }
    }
    #[test]
    fn independent_lch_clone_and_skin() {
        let rgb = [41000, 24000, 16000];
        assert_eq!(lch_adjust(rgb, [0.; 3], srgb), rgb);
        assert_ne!(lch_adjust(rgb, [0.1, 0.2, 0.3], srgb), rgb);
        let mut img = Rgb16::from_fn(21, 21, |x, _| image::Rgb([x as u16 * 2000; 3]));
        let mut e = Edits::default();
        e.patches[0] = crate::catalog::ClonePatch {
            active: true,
            source: [0.2, 0.5],
            target: [0.8, 0.5],
            radius: 0.1,
        };
        clone_patches(&mut img, &e);
        assert_eq!(img[(16, 10)], image::Rgb([8000; 3]));
        assert_eq!(img[(0, 0)], image::Rgb([0; 3]));
        let mut skin = Rgb16::from_pixel(5, 5, image::Rgb([46000, 30000, 24000]));
        e.skin_tone = 1.;
        skin_adjust(&mut skin, &e);
        assert!(skin[(2, 2)][0] > 46000);
    }
    #[test]
    fn manual_geometry_roundtrip_and_black_outside() {
        let e = Edits {
            perspective: [0.6, -0.3],
            distortion: 0.5,
            vignette: 0.3,
            ..Default::default()
        };
        let p = [0.4, 0.6];
        let q = crate::photo::manual_geometry(p, &e, false);
        let r = crate::photo::manual_geometry(q, &e, true);
        assert!((r[0] - p[0]).abs() < 0.00001 && (r[1] - p[1]).abs() < 0.00001);
        let mut img = Rgb16::from_pixel(32, 24, image::Rgb([15000; 3]));
        vignette(&mut img, &e);
        assert!(img[(0, 0)][0] > 15000);
        let warped = warp_geometry(&img, &e);
        assert_eq!(warped.dimensions(), img.dimensions());
        assert!(warped.pixels().any(|p| p[0] == 0));
    }
    #[test]
    fn free_curve_insert_move_remove_and_wb_bypass() {
        let mut c = crate::catalog::FreeCurve {
            active: true,
            ..Default::default()
        };
        c.insert([0.4, 0.8]).unwrap();
        c.insert([0.2, 0.3]).unwrap();
        assert!(c.valid());
        assert!((free_curve_value(0.3, &c) - 0.55).abs() < 0.0001);
        c.move_node(0, [0.8, 0.1]);
        assert!(c.valid());
        c.remove(1);
        assert_eq!(c.count, 1);
        let e = Edits {
            wb_preset: 2,
            wb_kelvin: 3000,
            disabled_groups: 2,
            ..Default::default()
        };
        assert_eq!(e.effective().wb_kelvin, 0);
        assert_eq!(e.wb_kelvin, 3000);
    }
    #[test]
    fn independent_local_and_grain_and_crop_switch() {
        use crate::catalog::LocalPoint;
        let mut image = Rgb16::from_pixel(21, 21, image::Rgb([18000; 3]));
        let mut e = Edits {
            crop: [0.1, 0.05, 0.08, 0.02],
            turns: 1,
            straighten: 8.,
            ..Default::default()
        };
        let p = [0.4, 0.55];
        let shown = local_position(p, &e, 0.8, false).unwrap();
        let back = local_position(shown, &e, 0.8, true).unwrap();
        assert!((back[0] - p[0]).abs() < 0.0001 && (back[1] - p[1]).abs() < 0.0001);
        e.local[0] = LocalPoint {
            active: true,
            position: [0.5, 0.5],
            radius: 0.3,
            ev: 1.,
            saturation: 0.,
        };
        local_color(&mut image, &e);
        assert!(image[(10, 10)][0] > 18000);
        assert_eq!(image[(0, 0)][0], 18000);
        e.grain = 0.5;
        let mut b = image.clone();
        film_grain(&mut image, &e);
        film_grain(&mut b, &e);
        assert_eq!(image, b);
        e.disabled_groups = 16 | 32;
        assert_eq!(e.effective().crop, [0.; 4]);
        assert!(!e.effective().local[0].active);
        assert!(e.local[0].active);
        assert_eq!(
            extra_tone(
                [0; 3],
                &Edits {
                    negative: true,
                    ..Default::default()
                }
            ),
            [65535; 3]
        );
    }
    #[test]
    fn independent_signed_endpoints_and_group_bypass() {
        assert_eq!(signed_endpoints(0.5, [0., 0.]), 0.5);
        assert!(signed_endpoints(0., [1., 0.]) > 0.2);
        assert_eq!(signed_endpoints(0.2, [-1., 0.]), 0.);
        assert_eq!(signed_endpoints(0.8, [0., 1.]), 1.);
        assert!(signed_endpoints(1., [0., -1.]) < 0.8);
        let e = Edits {
            tone_ends: [0.5, -0.5],
            contrast: 0.3,
            ev: 1.,
            warmth: -0.4,
            disabled_groups: 1 | 4,
            ..Default::default()
        };
        let shown = e.effective();
        assert_eq!(shown.tone_ends, [0.; 2]);
        assert_eq!(shown.ev, 0.);
        assert_eq!(shown.warmth, -0.4);
        assert_eq!(e.ev, 1.);
        assert_eq!(e.tone_ends, [0.5, -0.5]);
    }
    #[test]
    fn curve_cache_is_exact_and_bounded_by_recipe_not_exposure() {
        let cache = CurveCache::default();
        let mut e = Edits::default();
        assert!(cache.get(&e).is_none());
        e.free_curves[0].active = true;
        e.free_curves[0].insert([0.35, 0.60]).unwrap();
        e.free_curves[1].active = true;
        e.free_curves[1].insert([0.6, 0.42]).unwrap();
        let linear = cache.get(&e).unwrap();
        assert_eq!(&*linear, &build_curve_tables(&e).unwrap());
        e.ev = 2.;
        e.warmth = -0.3;
        assert!(std::sync::Arc::ptr_eq(&linear, &cache.get(&e).unwrap()));
        e.smooth_curves = true;
        let smooth = cache.get(&e).unwrap();
        assert!(!std::sync::Arc::ptr_eq(&linear, &smooth));
        assert_eq!(&*smooth, &build_curve_tables(&e).unwrap());
        for field in 0..4 {
            let mut changed = e;
            match field {
                0 => changed.levels[0] = 0.1,
                1 => changed.tone_ends[1] = -0.1,
                2 => changed.curves[3][1] = 0.05,
                _ => changed.free_curves[0].nodes[0][1] = 0.3,
            }
            assert_eq!(
                &*cache.get(&changed).unwrap(),
                &build_curve_tables(&changed).unwrap()
            );
            assert_eq!(&*smooth, &build_curve_tables(&e).unwrap());
        }
        assert!(!std::sync::Arc::ptr_eq(&smooth, &cache.get(&e).unwrap()));
        assert!(cache.get(&Edits::default()).is_none());
    }

    #[test]
    fn concurrent_curve_renderers_cannot_receive_another_recipe_table() {
        let cache = CurveCache::default();
        std::thread::scope(|scope| {
            for i in 0..4 {
                let cache = &cache;
                scope.spawn(move || {
                    let mut e = Edits {
                        smooth_curves: i % 2 == 0,
                        ..Default::default()
                    };
                    e.free_curves[0].active = true;
                    e.free_curves[0]
                        .insert([0.5, 0.2 + 0.15 * i as f32])
                        .unwrap();
                    let expected = build_curve_tables(&e).unwrap();
                    for _ in 0..4 {
                        assert_eq!(&*cache.get(&e).unwrap(), &expected);
                    }
                });
            }
        });
    }
    #[test]
    fn legacy_curve_order_and_rounding_survive_partial_transfer() {
        use crate::catalog::PasteFields;
        let mut e = Edits::default();
        for (i, c) in e.free_curves[..2].iter_mut().enumerate() {
            c.active = true;
            c.insert([0.5, [0.625, 0.25][i]]).unwrap();
        }
        let legacy = toml::to_string(&e).unwrap();
        assert!(!legacy.contains("smooth_curves"));
        let old: Edits = toml::from_str(&legacy).unwrap();
        let linear = curve_tables(&old).unwrap();
        for code in 0..=u16::MAX {
            let first = (free_curve_value(f32::from(code) / 65535., &old.free_curves[0]) * 65535.)
                .round() as u16;
            let red = (free_curve_value(f32::from(first) / 65535., &old.free_curves[1]) * 65535.)
                .round() as u16;
            assert_eq!(linear[0][usize::from(code)], red);
        }
        e.smooth_curves = true;
        let saved: Edits = toml::from_str(&toml::to_string(&e).unwrap()).unwrap();
        let pasted = PasteFields {
            curves: true,
            ..Default::default()
        }
        .apply(Edits::default(), saved);
        assert_eq!(e, pasted);
        let smooth = curve_tables(&pasted).unwrap();
        assert_ne!(smooth[0][32768], linear[0][32768]);
        // Red maps 1/2 to 1/4; the master then maps 1/4 to 43/128.
        assert!((i32::from(smooth[0][32768]) - 22016).abs() <= 1);
        assert_eq!(
            Edits {
                disabled_groups: 8,
                ..e
            }
            .effective(),
            Edits::default()
        );
    }

    #[test]
    fn color_curve_gray_and_geometry() {
        let lut = curve_tables(&Edits {
            curves: [[0., 0., 0.], [0., -0.2, 0.], [0.; 3], [0.; 3]],
            ..Default::default()
        })
        .unwrap();
        assert!(lut[0][32768] < 24000);
        assert_eq!(lut[1][32768], 32768);
        let g = gray_balance([100, 128, 140], 0., 0.).unwrap();
        assert!(g.0 > 0.);
        assert!(gray_balance([0, 99, 128], 0., 0.).is_none());
        let l = LinearRgb {
            orientation: image::metadata::Orientation::NoTransforms,
            width: 4,
            height: 2,
            pixels: vec![[0.5; 3]; 8].into(),
        };
        let raw = l.render(0.).unwrap();
        let changed = l
            .render_edits(&Edits {
                turns: 1,
                ev: 1.,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(changed.dimensions(), (2, 4));
        assert_ne!(changed.as_raw(), raw.as_raw());
        let bypass = l
            .render_edits(&Edits {
                turns: 1,
                ev: 1.,
                bypass: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(bypass, raw);
    }
    #[test]
    fn extra_independent_tones_and_saturation() {
        let raw = [10000, 40000, 55000];
        let zero = Edits::default();
        assert_eq!(extra_tone(raw, &zero), raw);
        let b = extra_tone(
            raw,
            &Edits {
                saturation: -1.,
                ..zero
            },
        );
        assert_eq!(b[0], b[1]);
        assert_eq!(b[1], b[2]);
        assert!(
            extra_tone(
                [16384; 3],
                &Edits {
                    shadows: 1.,
                    ..zero
                }
            )[0] > 16384
        );
        assert!(
            extra_tone(
                [49152; 3],
                &Edits {
                    highlights: -1.,
                    ..zero
                }
            )[0] < 49152
        );
        assert!(
            extra_tone(
                [16384; 3],
                &Edits {
                    contrast: 1.,
                    ..zero
                }
            )[0] < 16384
        );
    }
    #[test]
    fn gain_precedes_transfer_and_does_not_accumulate() {
        let linear = LinearRgb {
            orientation: image::metadata::Orientation::NoTransforms,
            width: 1,
            height: 1,
            pixels: vec![[0.25, 0.5, 0.0]].into(),
        };
        assert_eq!(linear.render(1.).unwrap().as_raw(), &[48192, 65535, 0]);
        assert_eq!(linear.render(0.).unwrap().as_raw(), &[35199, 48192, 0]);
        assert!(linear.render(f32::NAN).is_err());
    }

    #[test]
    fn corrections_and_oriented_crop() {
        let d = LinearRgb {
            orientation: image::metadata::Orientation::Rotate90,
            width: 4,
            height: 2,
            pixels: vec![[0.1; 3]; 8].into(),
        };
        let e = Edits {
            warmth: 0.5,
            tint: 0.1,
            mid: 0.4,
            crop: [0., 0.25, 0., 0.25],
            ..Default::default()
        };
        let a = d.render_edits(&e).unwrap();
        assert_eq!(a.dimensions(), (2, 2));
        let [r, g, b] = a[(0, 0)].0;
        assert!(r > g && g > b);
        assert!(g > d.render(0.).unwrap()[(0, 0)].0[1]);
        assert_eq!(d.preview(10).render_edits(&e).unwrap(), a);
        assert!(
            d.render_edits(&Edits {
                crop: [f32::NAN; 4],
                ..e
            })
            .is_err()
        );
    }
    #[test]
    fn portrait_matches_preview_and_export() {
        let linear = LinearRgb {
            orientation: image::metadata::Orientation::Rotate270,
            width: 2,
            height: 1,
            pixels: vec![[1., 0., 0.], [0., 1., 0.]].into(),
        };
        let full = linear.render(0.).unwrap();
        assert_eq!(full.dimensions(), (1, 2));
        assert_eq!(full[(0, 0)].0, [0, 65535, 0]);
        assert_eq!(linear.preview(2048).render(0.).unwrap(), full);
    }

    #[test]
    fn planckian_wb_conserves_luminance_and_direction() {
        let neutral = linear_gains(&Edits {
            wb_kelvin: 5500,
            ..Default::default()
        });
        assert!((neutral[0] - 1.0).abs() < 1e-4);
        assert!((neutral[1] - 1.0).abs() < 1e-4);
        assert!((neutral[2] - 1.0).abs() < 1e-4);
        for k in [2500, 3200, 4200, 5500, 6500, 8000, 10000] {
            let g = linear_gains(&Edits {
                wb_kelvin: k,
                ..Default::default()
            });
            let luma = 0.2126 * g[0] + 0.7152 * g[1] + 0.0722 * g[2];
            assert!((luma - 1.0).abs() < 1e-4, "luma drift at {k}K: {luma}");
        }
        let warm = linear_gains(&Edits {
            wb_kelvin: 7500,
            ..Default::default()
        });
        let cool = linear_gains(&Edits {
            wb_kelvin: 3200,
            ..Default::default()
        });
        assert!(warm[0] > warm[2], "7500K should warm up: {warm:?}");
        assert!(cool[2] > cool[0], "3200K should cool down: {cool:?}");
    }

    #[test]
    fn linear_highlight_recovery_preserves_headroom_order_and_identity() {
        let over = [1.4, 1.2, 1.0];
        assert_eq!(recover_highlights(over, 0.0), over);
        let a = recover_highlights([1.15, 1.05, 0.95], 0.8);
        let b = recover_highlights([2.2, 2.0, 1.8], 0.8);
        assert!(a[0] < 1.0 && b[0] < 1.0, "must stay below display clip");
        assert!(
            b[0] > a[0],
            "must preserve highlight gradation: {a:?} vs {b:?}"
        );
        let mid = [0.25, 0.25, 0.25];
        assert_eq!(recover_highlights(mid, 1.0), mid);
    }

    #[test]
    fn skin_tone_preserves_luminance_and_softness_protects_edges() {
        let base = [45000u16, 30000, 23000];
        let mut img = Rgb16::from_pixel(5, 5, image::Rgb(base));
        skin_adjust(
            &mut img,
            &Edits {
                skin_tone: 0.6,
                ..Default::default()
            },
        );
        let out = img[(2, 2)].0;
        let l0 =
            0.299 * f32::from(base[0]) + 0.587 * f32::from(base[1]) + 0.114 * f32::from(base[2]);
        let l1 = 0.299 * f32::from(out[0]) + 0.587 * f32::from(out[1]) + 0.114 * f32::from(out[2]);
        assert!(out[0] > base[0] && out[2] < base[2]);
        assert!(
            (l1 - l0).abs() < 3.0,
            "skin luminance drifted: {l0} -> {l1}"
        );
    }
}

#[cfg(all(test, target_os = "macos", target_arch = "aarch64"))]
mod apple_tests;

#[cfg(test)]
mod windows_core_audit_regressions {
    use super::*;
    fn reference_display(
        linear: &LinearRgb,
        edit: &Edits,
    ) -> (u32, u32, Vec<[u8; 3]>, [[u32; 256]; 3]) {
        use rayon::prelude::*;
        let rgb = linear.render_edits(edit).unwrap();
        let pixels: Vec<[u8; 3]> = rgb
            .as_raw()
            .as_chunks::<3>()
            .0
            .par_iter()
            .with_min_len(16384)
            .map(|p| p.map(|x| ((u32::from(x) + 128) / 257) as u8))
            .collect();
        let bins = pixels
            .par_chunks(65536)
            .map(|chunk| {
                let mut hist = [[0u32; 256]; 3];
                for p in chunk {
                    for c in 0..3 {
                        hist[c][p[c] as usize] += 1;
                    }
                }
                hist
            })
            .reduce(
                || [[0; 256]; 3],
                |mut a, b| {
                    for c in 0..3 {
                        for n in 0..256 {
                            a[c][n] += b[c][n];
                        }
                    }
                    a
                },
            );
        (rgb.width(), rgb.height(), pixels, bins)
    }
    fn linear_fixture(w: u32, h: u32, o: image::metadata::Orientation) -> LinearRgb {
        LinearRgb {
            orientation: o,
            width: w,
            height: h,
            pixels: LinearPixels::Vec(
                (0..w * h)
                    .map(|i| {
                        let x = i.wrapping_mul(2654435761);
                        [
                            f32::from(x as u16) / 39000. - 0.1,
                            f32::from((x >> 16) as u16) / 65535.,
                            f32::from((x >> 8) as u16) / 51300.,
                        ]
                    })
                    .collect(),
            ),
        }
    }
    #[test]
    fn rgb8_display_fusion_matches_every_orientation_and_histogram() {
        use image::metadata::Orientation as O;
        for (w, h) in [(37, 51), (521, 509)] {
            for o in [
                O::NoTransforms,
                O::Rotate90,
                O::Rotate180,
                O::Rotate270,
                O::FlipHorizontal,
                O::FlipVertical,
                O::Rotate90FlipH,
                O::Rotate270FlipH,
            ] {
                let linear = linear_fixture(w, h, o);
                for turns in 0..4 {
                    let edit = Edits {
                        ev: 0.65,
                        warmth: 0.28,
                        wb_kelvin: 4650,
                        tint: -0.15,
                        turns,
                        ..Default::default()
                    };
                    let fused = linear.display_rgb8(&edit, 2048).unwrap();
                    assert_eq!(
                        fused,
                        reference_display(&linear, &edit),
                        "orientation {o:?}, turns {turns}, {w}x{h}"
                    );
                }
                assert!(
                    linear
                        .display_rgb8(
                            &Edits {
                                contrast: 0.2,
                                ..Default::default()
                            },
                            2048
                        )
                        .is_none()
                );
                assert!(
                    linear
                        .display_rgb8(
                            &Edits {
                                crop: [0.1, 0.1, 0.1, 0.1],
                                ..Default::default()
                            },
                            2048
                        )
                        .is_none()
                );
                assert!(
                    linear
                        .display_rgb8(
                            &Edits {
                                ai_denoise: 30,
                                ..Default::default()
                            },
                            2048
                        )
                        .is_none()
                );
                assert!(
                    linear
                        .display_rgb8(&Edits::default(), w.min(h) - 1)
                        .is_none()
                );
            }
        }
    }
    #[test]
    #[ignore = "release benchmark; optional public NEF in NEFKON_BENCH_NEF"]
    fn benchmark_rgb8_display_fusion() -> Result<()> {
        let synthetic = linear_fixture(2048, 1365, image::metadata::Orientation::NoTransforms);
        let edit = Edits {
            ev: 0.42,
            warmth: 0.15,
            tint: -0.13,
            wb_kelvin: 5800,
            ..Default::default()
        };
        let trials = |linear: &LinearRgb, label: &str| {
            let reference = reference_display(linear, &edit);
            assert_eq!(linear.display_rgb8(&edit, 2048).unwrap(), reference);
            let mut a = Vec::new();
            let mut b = Vec::new();
            for _ in 0..5 {
                let t = std::time::Instant::now();
                std::hint::black_box(reference_display(linear, &edit));
                a.push(t.elapsed().as_secs_f64() * 1000.);
                let t = std::time::Instant::now();
                std::hint::black_box(linear.display_rgb8(&edit, 2048).unwrap());
                b.push(t.elapsed().as_secs_f64() * 1000.);
            }
            a.sort_by(f64::total_cmp);
            b.sort_by(f64::total_cmp);
            println!(
                "{label} RGB16 + quantize + bins median {:.3}ms; fused RGB8 + bins {:.3}ms",
                a[2], b[2]
            );
        };
        trials(&synthetic, "synthetic 2048x1365");
        if let Some(path) = std::env::var_os("NEFKON_BENCH_NEF") {
            let (linear, _, _) = crate::decode::prepare_preview(std::path::Path::new(&path), 2048)?
                .ok_or("public NEF streaming preview unavailable")?;
            trials(&linear, "public Nikon Z30 RAW preview");
        }
        Ok(())
    }
    #[test]
    fn parallel_local_points_keep_overlap_order() {
        let mut edit = Edits::default();
        edit.local[0] = crate::catalog::LocalPoint {
            active: true,
            position: [0.45, 0.4],
            radius: 0.5,
            ev: 0.75,
            saturation: 0.3,
        };
        edit.local[1] = crate::catalog::LocalPoint {
            active: true,
            position: [0.55, 0.45],
            radius: 0.5,
            ev: -0.5,
            saturation: -0.15,
        };
        let mut expected = Rgb16::from_fn(512, 512, |x, y| {
            image::Rgb([
                (x * 173 + y * 239) as u16,
                (x * 127 + y * 31) as u16,
                (x * 79 + y * 97) as u16,
            ])
        });
        let mut actual = expected.clone();
        reference_local_color(&mut expected, &edit);
        local_color(&mut actual, &edit);
        assert_eq!(actual, expected);
    }
    fn reference_local_color(img: &mut Rgb16, e: &Edits) {
        let (w, h) = img.dimensions();
        for p in e
            .local
            .iter()
            .filter(|p| p.active && (p.ev != 0. || p.saturation != 0.))
        {
            let cx = p.position[0] * w.saturating_sub(1) as f32;
            let cy = p.position[1] * h.saturating_sub(1) as f32;
            let radius = p.radius * w.min(h) as f32;
            let x0 = (cx - radius).floor().max(0.) as u32;
            let x1 = ((cx + radius).ceil() as u32).min(w - 1);
            let y0 = (cy - radius).floor().max(0.) as u32;
            let y1 = ((cy + radius).ceil() as u32).min(h - 1);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt() / radius;
                    if d >= 1. {
                        continue;
                    }
                    let k = 1. - d * d * (3. - 2. * d);
                    let gain = (p.ev * k / 2.2).exp2();
                    let rgb = &mut img[(x, y)];
                    let mut out = rgb.0.map(|v| v as f32 / 65535. * gain);
                    let l = 0.2126 * out[0] + 0.7152 * out[1] + 0.0722 * out[2];
                    out = out.map(|v| l + (v - l) * (1. + p.saturation * k));
                    *rgb = image::Rgb(out.map(|v| (v.clamp(0., 1.) * 65535.).round() as u16));
                }
            }
        }
    }
    #[test]
    fn delivery_lanczos_matches_pinned_image_crate_pixel_for_pixel() {
        let img = fixture();
        for (w, h) in [
            (77, 103),
            (300, 200),
            (1, 1),
            (1, 187),
            (256, 1),
            (350, 257),
        ] {
            let expected =
                image::imageops::resize(&img, w, h, image::imageops::FilterType::Lanczos3);
            let actual = resize_delivery_rgb16(&img, w, h).unwrap();
            assert_eq!(actual, expected, "resize {w}x{h}");
            assert_eq!(actual.color_space(), img.color_space());
        }
    }
    #[test]
    #[ignore = "release timing on a synthetic 12MP RGB16 image"]
    fn benchmark_delivery_lanczos_exact() {
        let img = Rgb16::from_fn(4000, 3000, |x, y| {
            image::Rgb([
                (x * 173 + y * 239) as u16,
                (x * 127 + y * 31) as u16,
                (x * 79 + y * 97) as u16,
            ])
        });
        let t = std::time::Instant::now();
        let expected =
            image::imageops::resize(&img, 1200, 900, image::imageops::FilterType::Lanczos3);
        let legacy = t.elapsed();
        let t = std::time::Instant::now();
        let actual = resize_delivery_rgb16(&img, 1200, 900).unwrap();
        let optimized = t.elapsed();
        assert_eq!(actual, expected);
        println!(
            "12MP->1.08MP Lanczos3: image={:.1}ms parallel={:.1}ms",
            legacy.as_secs_f64() * 1000.,
            optimized.as_secs_f64() * 1000.
        );
    }
    #[test]
    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    fn tile_orientations_match_scalar_for_every_pixel() {
        use image::metadata::Orientation as O;
        let (w, h) = (73usize, 91usize);
        let linear: Vec<_> = (0..w * h)
            .map(|i| {
                [
                    ((i * 17) % 65521) as f32 / 65535.,
                    ((i * 31) % 65519) as f32 / 65535.,
                    ((i * 47) % 65513) as f32 / 65535.,
                ]
            })
            .collect();
        let gains = [1.3, 0.8, 0.99];
        let table = transfer::table();
        let scalar = Rgb16::from_fn(w as u32, h as u32, |x, y| {
            let p = linear[y as usize * w + x as usize];
            image::Rgb(std::array::from_fn(|c| {
                transfer::encode(table, p[c] * gains[c])
            }))
        });
        for orientation in [
            O::NoTransforms,
            O::FlipHorizontal,
            O::Rotate180,
            O::FlipVertical,
            O::Rotate90FlipH,
            O::Rotate90,
            O::Rotate270FlipH,
            O::Rotate270,
        ] {
            let mut expected = image::DynamicImage::ImageRgb16(scalar.clone());
            expected.apply_orientation(orientation);
            assert_eq!(
                fused_simple_rgb16(&linear, w, h, gains, table, orientation)
                    .unwrap()
                    .unwrap(),
                expected.into_rgb16(),
                "orientation {orientation:?}"
            );
        }
        let mut invalid = linear.clone();
        invalid[17][1] = f32::NAN;
        assert!(fused_simple_rgb16(&invalid, w, h, gains, table, O::NoTransforms).is_err());
        assert!(fused_simple_rgb16(&invalid, w, h, gains, table, O::Rotate90).is_err());
    }
    fn fixture() -> Rgb16 {
        Rgb16::from_fn(351, 257, |x, y| {
            image::Rgb([
                (x * 173 + y * 239) as u16,
                (x * 127 + y * 31) as u16,
                (x * 79 + y * 97) as u16,
            ])
        })
    }
    #[test]
    fn bounded_clone_snapshot_preserves_overlapping_operations() {
        let mut edit = Edits::default();
        for size in [0.035, 0.5] {
            for (i, patch) in edit.patches.iter_mut().enumerate() {
                let x = (i % 3) as f32 * 0.5;
                let y = (i / 3) as f32 * 0.5;
                *patch = crate::catalog::ClonePatch {
                    active: true,
                    source: [x, y],
                    target: [1. - x, 1. - y],
                    radius: size,
                };
            }
            let mut expected = fixture();
            let mut actual = expected.clone();
            reference_clone_patches(&mut expected, &edit);
            clone_patches(&mut actual, &edit);
            assert_eq!(actual, expected);
        }
    }
    #[test]
    fn post_effects_parallel_and_prepared_tone_are_code_exact() {
        let edit = Edits {
            skin_softness: 0.48,
            skin_tone: 0.55,
            vignette: -0.5,
            grain: 0.6,
            grain_seed: 174,
            distortion: 0.15,
            perspective: [0.12, -0.08],
            straighten: 3.2,
            contrast: 0.4,
            brightness: 0.48,
            shadows: 0.32,
            highlights: -0.23,
            color_boost: 0.31,
            hue: 27.,
            dehaze: 0.17,
            saturation: -0.13,
            ..Default::default()
        };
        let mut expected = fixture();
        let mut actual = expected.clone();
        reference_skin_adjust(&mut expected, &edit);
        skin_adjust(&mut actual, &edit);
        assert_eq!(actual, expected);
        reference_vignette(&mut expected, &edit);
        vignette(&mut actual, &edit);
        assert_eq!(actual, expected);
        reference_film_grain(&mut expected, &edit);
        film_grain(&mut actual, &edit);
        assert_eq!(actual, expected);
        assert_eq!(
            warp_geometry(&actual, &edit),
            reference_warp_geometry(&expected, &edit)
        );
        assert_eq!(
            straighten(&actual, edit.straighten),
            reference_straighten(&expected, edit.straighten)
        );
        for style in 0..4 {
            let edit = Edits { style, ..edit };
            let constants = ToneConstants::new(&edit);
            for rgb in fixture().pixels().step_by(11) {
                assert_eq!(
                    extra_tone_prepared(rgb.0, &edit, constants),
                    reference_extra_tone(rgb.0, &edit)
                );
            }
        }
    }
    fn reference_clone_patches(img: &mut Rgb16, e: &Edits) {
        if !e.patches.iter().any(|p| p.active) {
            return;
        }
        let original = img.clone();
        let (w, h) = img.dimensions();
        if w == 0 || h == 0 {
            return;
        }
        for p in e.patches.iter().filter(|p| p.active) {
            let tx = p.target[0] * w.saturating_sub(1) as f32;
            let ty = p.target[1] * h.saturating_sub(1) as f32;
            let sx = p.source[0] * w.saturating_sub(1) as f32;
            let sy = p.source[1] * h.saturating_sub(1) as f32;
            let rad = p.radius * w.min(h) as f32;
            let x0 = (tx - rad).floor().max(0.) as u32;
            let x1 = ((tx + rad).ceil() as u32).min(w - 1);
            let y0 = (ty - rad).floor().max(0.) as u32;
            let y1 = ((ty + rad).ceil() as u32).min(h - 1);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let dx = x as f32 - tx;
                    let dy = y as f32 - ty;
                    let d = (dx * dx + dy * dy).sqrt() / rad;
                    if d >= 1. {
                        continue;
                    }
                    let xx = (sx + dx).round();
                    let yy = (sy + dy).round();
                    if xx < 0. || xx >= w as f32 || yy < 0. || yy >= h as f32 {
                        continue;
                    }
                    let k = 1. - d * d * (3. - 2. * d);
                    let old = img[(x, y)];
                    let sample = original[(xx as u32, yy as u32)];
                    img[(x, y)] = image::Rgb(std::array::from_fn(|i| {
                        (old[i] as f32 * (1. - k) + sample[i] as f32 * k).round() as u16
                    }));
                }
            }
        }
    }
    fn reference_skin_adjust(img: &mut Rgb16, e: &Edits) {
        if e.skin_softness == 0. && e.skin_tone == 0. {
            return;
        }
        let smooth = if e.skin_softness > 0. {
            let blur = if img.len() >= 3 * 65536 && img.width() >= 32 && img.height() >= 32 {
                apple_detail::filter(img, 2.5, None)
            } else {
                image::imageops::blur(img, 2.5)
            };
            Some(blur)
        } else {
            None
        };
        for (x, y, p) in img.enumerate_pixels_mut() {
            let [r, g, b] = p.0.map(|v| v as f32 / 65535.);
            let yv = 0.299 * r + 0.587 * g + 0.114 * b;
            let cb = 0.5 - 0.168736 * r - 0.331264 * g + 0.5 * b;
            let cr = 0.5 + 0.5 * r - 0.418688 * g - 0.081312 * b;
            // C1 smoothstep skin locus (no hard discontinuities at cheek/shadow borders).
            let w = smoothstep(0.06, 0.16, yv)
                * smoothstep(0.0, 0.05, r - g)
                * smoothstep(0.28, 0.38, cb)
                * (1. - smoothstep(0.50, 0.60, cb))
                * smoothstep(0.49, 0.55, cr)
                * (1. - smoothstep(0.64, 0.72, cr));
            if w <= 1e-4 {
                continue;
            }
            let mut out = p.0.map(f32::from);
            if let Some(s) = &smooth {
                let q = s[(x, y)].0.map(f32::from);
                // Protect fine high-contrast edges (eyelashes, lips) from blurring.
                let diff = ((out[0] - q[0]).abs() + (out[1] - q[1]).abs() + (out[2] - q[2]).abs())
                    / (3. * 65535.);
                let edge_keep = 1. / (1. + (diff * 14.).powi(2));
                let k = e.skin_softness * w * 0.68 * edge_keep;
                for i in 0..3 {
                    out[i] = out[i] * (1. - k) + q[i] * k;
                }
            }
            if e.skin_tone != 0. {
                // Luminance-preserving warm/rose shift in opponent space.
                let shift =
                    e.skin_tone * w * 0.10 * (0.299 * out[0] + 0.587 * out[1] + 0.114 * out[2]);
                let dr = shift;
                let db = -shift * 1.15;
                let dg = -(0.299 * dr + 0.114 * db) / 0.587;
                out[0] += dr;
                out[1] += dg;
                out[2] += db;
            }
            p.0 = out.map(|v| v.clamp(0., 65535.).round() as u16);
        }
    }
    fn reference_vignette(img: &mut Rgb16, e: &Edits) {
        if e.vignette == 0. {
            return;
        }
        let (w, h) = img.dimensions();
        for (x, y, p) in img.enumerate_pixels_mut() {
            let nx = 2. * x as f32 / w.max(1) as f32 - 1.;
            let ny = 2. * y as f32 / h.max(1) as f32 - 1.;
            let gain = (e.vignette * (nx * nx + ny * ny) / 2.).exp2();
            for v in &mut p.0 {
                *v = (*v as f32 * gain).clamp(0., 65535.).round() as u16;
            }
        }
    }
    fn reference_warp_geometry(img: &Rgb16, e: &Edits) -> Rgb16 {
        let (w, h) = img.dimensions();
        Rgb16::from_fn(w, h, |x, y| {
            let [u, v] = crate::photo::manual_geometry(
                [
                    x as f32 / w.saturating_sub(1).max(1) as f32,
                    y as f32 / h.saturating_sub(1).max(1) as f32,
                ],
                e,
                true,
            );
            if !(0.0..=1.).contains(&u) || !(0.0..=1.).contains(&v) {
                return image::Rgb([0; 3]);
            }
            let ix = u * w.saturating_sub(1) as f32;
            let iy = v * h.saturating_sub(1) as f32;
            let x0 = ix.floor() as u32;
            let x1 = (x0 + 1).min(w - 1);
            let y0 = iy.floor() as u32;
            let y1 = (y0 + 1).min(h - 1);
            let fx = ix - x0 as f32;
            let fy = iy - y0 as f32;
            image::Rgb(std::array::from_fn(|i| {
                let a = img[(x0, y0)][i] as f32 * (1. - fx) + img[(x1, y0)][i] as f32 * fx;
                let b = img[(x0, y1)][i] as f32 * (1. - fx) + img[(x1, y1)][i] as f32 * fx;
                (a * (1. - fy) + b * fy).round() as u16
            }))
        })
    }
    fn reference_film_grain(img: &mut Rgb16, e: &Edits) {
        if e.grain == 0. {
            return;
        }
        for (x, y, p) in img.enumerate_pixels_mut() {
            let mut h = x.wrapping_mul(0x9e3779b9) ^ y.wrapping_mul(0x85ebca6b) ^ e.grain_seed;
            h ^= h >> 16;
            h = h.wrapping_mul(0x7feb352d);
            h ^= h >> 15;
            h = h.wrapping_mul(0x846ca68b);
            h ^= h >> 16;
            let noise = (h as f32 / u32::MAX as f32 - 0.5) * 5000. * e.grain;
            for c in &mut p.0 {
                *c = (*c as f32 + noise).clamp(0., 65535.).round() as u16;
            }
        }
    }
    fn reference_straighten(img: &Rgb16, angle: f32) -> Rgb16 {
        if angle == 0. {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (s, c) = angle.to_radians().sin_cos();
        let cx = (w as f32 - 1.) / 2.;
        let cy = (h as f32 - 1.) / 2.;
        Rgb16::from_fn(w, h, |x, y| {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let ix = c * dx + s * dy + cx;
            let iy = -s * dx + c * dy + cy;
            if ix < 0. || iy < 0. || ix > w as f32 - 1. || iy > h as f32 - 1. {
                return image::Rgb([0; 3]);
            }
            let x0 = ix.floor() as u32;
            let y0 = iy.floor() as u32;
            let x1 = (x0 + 1).min(w - 1);
            let y1 = (y0 + 1).min(h - 1);
            let fx = ix - x0 as f32;
            let fy = iy - y0 as f32;
            image::Rgb(std::array::from_fn(|i| {
                let a = img[(x0, y0)][i] as f32 * (1. - fx) + img[(x1, y0)][i] as f32 * fx;
                let b = img[(x0, y1)][i] as f32 * (1. - fx) + img[(x1, y1)][i] as f32 * fx;
                (a * (1. - fy) + b * fy).round() as u16
            }))
        })
    }
    fn reference_extra_tone(rgb: [u16; 3], e: &Edits) -> [u16; 3] {
        if neutral_tone(e) {
            return rgb;
        }
        let mut c = rgb.map(|v| {
            let x = v as f32 / 65535.;
            if e.negative { 1. - x } else { x }
        });
        let contrast = e.contrast
            + match e.style {
                1 => -0.16,
                2 => 0.20,
                _ => 0.,
            };
        // Smooth C2 shadow/highlight weights peaking at ~0.25 and ~0.75, zero at endpoints.
        let tone_curve = |x: f32| -> f32 {
            let one_m = 1. - x;
            let low = (9.481_482 * x * one_m * one_m * one_m).min(1.);
            let high = (9.481_482 * one_m * x * x * x).min(1.);
            let y = x
                + 0.20 * (e.shadows * low + e.highlights * high)
                + e.brightness * 0.20 * 4. * x * one_m
                + e.dynamic_tone * 0.20 * (low - high);
            let y = if e.dehaze == 0. {
                y
            } else {
                (y - e.dehaze * 0.07) / (1. - e.dehaze * 0.07)
            };
            ((y - 0.5) * (contrast * 0.65).exp2() + 0.5).clamp(0., 1.)
        };
        let l0 = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let has_local_tone =
            e.shadows != 0. || e.highlights != 0. || e.dynamic_tone != 0. || e.brightness != 0.;
        if has_local_tone && l0 > 1e-5 {
            let l1 = tone_curve(l0);
            let per_ch = c.map(tone_curve);
            let ratio = (l1 / l0).clamp(0.25, 4.0);
            // Preserve hue by scaling proportionally to luminance change, blended
            // gently with per-channel shaping so deep shadows/highlights stay smooth.
            let preserve = c.map(|v| (v * ratio).clamp(0., 1.));
            c = std::array::from_fn(|i| 0.65 * preserve[i] + 0.35 * per_ch[i]);
        } else {
            c = c.map(tone_curve);
        }
        let [r, g, b] = c;
        let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let spread = r.max(g).max(b) - r.min(g).min(b);
        let k = if e.style == 3 {
            0.
        } else {
            1. + e.saturation
                + e.color_boost * (1. - spread) * 0.5
                + if e.style == 2 { 0.22 } else { 0. }
        };
        let mut out = [r, g, b].map(|x| (l + k * (x - l)).clamp(0., 1.));
        if e.hue != 0. {
            // Generic rotation in an opponent-color plane, not Nikon LCH.
            let [r, g, b] = out;
            let y = (r + g + b) / 3.;
            let u = (r - g) * 0.70710677;
            let v = (r + g - 2. * b) * 0.4082483;
            let (s, c) = e.hue.to_radians().sin_cos();
            let uu = c * u - s * v;
            let vv = s * u + c * v;
            out = [
                y + uu * 0.70710677 + vv * 0.4082483,
                y - uu * 0.70710677 + vv * 0.4082483,
                y - vv * 0.8164966,
            ];
        }
        out.map(|x| (x.clamp(0., 1.) * 65535.).round() as u16)
    }
}

#[cfg(test)]
#[test]
fn calibration_preview_compaction_preserves_exact_samples() {
    LinearRgb::verify_sample_compaction();
}

#[cfg(test)]
#[test]
fn invalid_hidden_raster_edits_fail_instead_of_using_identity_shortcut() {
    let img =
        image::DynamicImage::ImageRgb16(Rgb16::from_pixel(1, 1, image::Rgb([1234, 2345, 3456])));
    let invalid = Edits {
        bypass: true,
        ev: f32::NAN,
        ..Default::default()
    };
    assert_eq!(invalid.effective().appearance(), Edits::default());
    assert!(adjust_rgb(img.clone(), &invalid).is_err());
    let invalid = Edits {
        disabled_groups: 4,
        ev: 1000.,
        ..Default::default()
    };
    assert!(adjust_rgb(img.clone(), &invalid).is_err());
    let valid = Edits {
        bypass: true,
        ev: 0.5,
        ..Default::default()
    };
    assert_eq!(adjust_rgb(img.clone(), &valid).unwrap(), img);
}

#[cfg(test)]
#[test]
fn independent_look_outputs_are_distinct_and_monochrome_neutral() {
    use std::collections::HashSet;
    let inputs = [
        [14000, 40000, 50000],
        [38000, 22000, 19000],
        [1200, 8000, 2300],
        [60000, 55000, 40000],
    ];
    let mut signatures = HashSet::new();
    for look in crate::looks::LOOKS {
        let edit = Edits {
            style: look.id,
            ..Default::default()
        };
        edit.validate().unwrap();
        let values: Vec<_> = inputs.iter().map(|&rgb| extra_tone(rgb, &edit)).collect();
        assert!(
            signatures.insert(values.clone()),
            "duplicate look {}",
            look.name_en
        );
        for value in values {
            if look.monochrome {
                assert_eq!(value[0], value[1]);
                assert_eq!(value[1], value[2]);
            }
        }
        let grey = extra_tone([35000; 3], &edit);
        assert_eq!(grey, [grey[0]; 3]);
        assert_eq!(edit.effective().style, look.id);
        assert_eq!(
            Edits {
                disabled_groups: 1,
                ..edit
            }
            .effective()
            .style,
            0
        );
    }
    assert!(
        Edits {
            style: crate::looks::MAX_STYLE + 1,
            ..Default::default()
        }
        .validate()
        .is_err()
    );
}

#[test]
fn fused_mask_view_matches_individual_outputs() -> Result<()> {
    use crate::{
        mask_assets::MaskAssets,
        masks::{MaskOp, MaskShape},
    };
    let assets = MaskAssets::default();
    let mut e = Edits::default();
    let layer = e.masks.add_layer().unwrap();
    e.masks
        .push_component(
            layer,
            MaskOp::Add,
            MaskShape::Linear {
                start: [0.12, 0.24],
                end: [0.7, 0.8],
            },
        )
        .unwrap();
    e.masks
        .push_component(
            layer,
            MaskOp::Subtract,
            MaskShape::Color {
                target: [0.6, 0.25, 0.3],
                tolerance: 0.21,
                feather: 0.35,
            },
        )
        .unwrap();
    let dormant = e;
    e.masks.layers[layer].adjustments.ev = 0.85;
    let global = Edits {
        contrast: 0.13,
        warmth: -0.2,
        ev: 0.35,
        ..e
    };
    let rotated = Edits {
        turns: 1,
        crop: [0.13, 0.1, 0., 0.2],
        ..global
    };
    let disabled = Edits {
        disabled_groups: 32,
        ..e
    };
    for (w, h, edit) in [
        (211, 337, dormant),
        (162, 93, e),
        (355, 151, global),
        (129, 253, rotated),
        (93, 177, disabled),
        (39, 9, e),
    ] {
        let rgb = Rgb16::from_fn(w, h, |x, y| {
            image::Rgb([
                (x * 911 + y * 397) as u16,
                (x * y * 83) as u16,
                ((x + y) * 251) as u16,
            ])
        });
        let input = || image::DynamicImage::ImageRgb16(rgb.clone());
        let expected = adjust_rgb(input(), &edit)?.into_rgb16();
        let alpha = adjust_rgb_mask_preview(input(), &edit, layer)?;
        let base = adjust_rgb_mask_base_preview(input(), &edit)?;
        let thumbnail = |img: Rgb16| {
            if img.width().max(img.height()) <= 63 {
                img
            } else {
                image::DynamicImage::ImageRgb16(img)
                    .thumbnail(63, 63)
                    .into_rgb16()
            }
        };
        let mut planes = vec![];
        let view = MaskView {
            layer,
            sample_base: true,
            overlay_edge: 63,
            cancelled: &|| false,
            emit: &mut |layer, img| planes.push((layer, img.clone())),
        };
        let out = adjust_rgb_mask_view(rgb.clone(), &edit, &assets, view)?;
        assert!(out == expected);
        assert_eq!(planes.len(), 2);
        assert_eq!(planes[0].0, Some(layer));
        assert!(thumbnail(planes.remove(0).1) == thumbnail(alpha));
        assert!(planes[0].0.is_none() && planes[0].1 == base);
        let cancelled = MaskView {
            layer,
            sample_base: false,
            overlay_edge: 63,
            cancelled: &|| true,
            emit: &mut |_, _| panic!("stale overlay"),
        };
        assert!(adjust_rgb_mask_view(rgb, &edit, &assets, cancelled).is_err());
    }
    Ok(())
}


#[cfg(test)]
mod tone_lookup_tests {
    use super::*;

    fn run_raster(source: &image::DynamicImage, edit: &Edits, old: bool) -> image::DynamicImage {
        let prev = TONE_LOOKUP_DISABLED.with(|flag| flag.replace(old));
        let result = adjust_rgb(source.clone(), edit).unwrap();
        TONE_LOOKUP_DISABLED.with(|flag| flag.set(prev));
        result
    }

    #[test]
    fn tonal_lookup_full_domain_and_render_match_scalar() {
        let source = image::DynamicImage::ImageRgb16(Rgb16::from_fn(1040, 1024, |x, y| {
            image::Rgb([
                (x * 1181 + y * 331) as u16,
                (x * 511 + y * 565) as u16,
                (x * y * 333) as u16,
            ])
        }));
        for edit in [
            Edits {
                shadows: 0.42,
                highlights: -0.35,
                brightness: 0.25,
                contrast: 0.2,
                ..Edits::default()
            },
            Edits {
                negative: true,
                dynamic_tone: 0.75,
                dehaze: 0.13,
                saturation: 0.27,
                ..Edits::default()
            },
            Edits {
                style: 2,
                shadows: -0.13,
                highlights: 0.61,
                color_boost: 0.2,
                ..Edits::default()
            },
            Edits {
                monochrome: true,
                brightness: -0.18,
                bw_mix: [0.1, 0.2, 0., -0.3, 0., 0.25, 0., 0.],
                ..Edits::default()
            },
        ] {
            let c = ToneConstants::new(&edit);
            let lut = c.channel_lookup(&edit, 1024 * 1024).unwrap();
            assert_eq!(lut.len(), 65536);
            for v in 0..=u16::MAX {
                assert_eq!(
                    lut[usize::from(v)].to_bits(),
                    c.curve(encoded_component(v, edit.negative), &edit)
                        .to_bits()
                );
            }
            assert_eq!(
                run_raster(&source, &edit, true),
                run_raster(&source, &edit, false)
            );
        }
        let edit = Edits {
            shadows: 0.4,
            ..Edits::default()
        };
        assert!(
            ToneConstants::new(&edit)
                .channel_lookup(&edit, 1024 * 1024 - 1)
                .is_none()
        );
        let edit = Edits {
            contrast: 0.35,
            ..Edits::default()
        };
        assert!(
            ToneConstants::new(&edit)
                .channel_lookup(&edit, 20_000_000)
                .is_none()
        );
    }

    #[test]
    #[ignore = "actual JPEG/NEF and release-mode tonal path benchmark"]
    fn benchmark_tonal_lookup_real() {
        use crate::engine::{Mode, Quality, Registry};
        use sha2::{Digest, Sha256};
        use std::{path::PathBuf, time::Instant};
        let path =
            PathBuf::from(std::env::var_os("NEFKON_TONE_BENCH_PATH").expect("local sample copy"));
        let edit = Edits {
            ev: 0.2,
            contrast: 0.19,
            shadows: 0.44,
            highlights: -0.35,
            dynamic_tone: 0.32,
            color_boost: 0.18,
            ..Edits::default()
        };
        let registry = Registry::default();
        let raw = crate::decode::is_raw(&path);
        let data = if raw {
            Some(
                registry
                    .select(Mode::Independent, &path, &edit)
                    .unwrap()
                    .prepare_for_view(&path, Quality::Preview(2048))
                    .unwrap(),
            )
        } else {
            None
        };
        let raster = if raw {
            None
        } else {
            Some(crate::decode::raster(&path, None).unwrap().0)
        };
        let mut times = [Vec::new(), Vec::new()];
        let mut sha = None;
        let mut size = None;
        for n in 0..14 {
            for which in [n % 2, 1 - n % 2] {
                TONE_LOOKUP_DISABLED.with(|flag| flag.set(which == 0));
                let now = Instant::now();
                let out = if let Some(data) = data.as_ref() {
                    image::DynamicImage::ImageRgb16(data.render(&edit).unwrap())
                } else {
                    adjust_rgb(raster.as_ref().unwrap().clone(), &edit).unwrap()
                };
                let ms = now.elapsed().as_secs_f64() * 1000.;
                TONE_LOOKUP_DISABLED.with(|flag| flag.set(false));
                if n >= 2 {
                    times[which].push(ms);
                }
                let current = format!("{:x}", Sha256::digest(out.as_bytes()));
                if let Some(prior) = sha.as_ref() {
                    assert_eq!(&current, prior);
                } else {
                    sha = Some(current);
                }
                size = Some((out.width(), out.height()));
            }
        }
        for t in &mut times {
            t.sort_by(f64::total_cmp);
        }
        println!(
            "tone-lookup {:?} size={:?} n={} scalar_ms={:.3} lookup_ms={:.3} sha={:?}",
            path.file_name(),
            size,
            times[0].len(),
            times[0][times[0].len() / 2],
            times[1][times[1].len() / 2],
            sha
        );
    }
}
