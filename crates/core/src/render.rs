use crate::{Result, Rgb16, catalog::Edits};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod apple_detail;
mod bayer;
mod chroma;
mod spline;
pub use spline::NaturalCurve;
#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(windows, target_arch = "x86_64")
))]
mod transfer;
pub(crate) use bayer::develop_owned;
use rawler::{
    RawImage,
    imgop::develop::{Intermediate, ProcessingStep, RawDevelop},
};

/// Floating point, after demosaicing and camera calibration, before display transfer.
pub struct LinearRgb {
    orientation: image::metadata::Orientation,
    width: u32,
    height: u32,
    pixels: Vec<[f32; 3]>,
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
        pixels: rgb.data,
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
    let e = edit.effective();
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
    )?;
    Ok(image::DynamicImage::ImageRgb16(out))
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
    Ok(image::imageops::resize(
        &img,
        scale(w),
        scale(h),
        image::imageops::FilterType::Lanczos3,
    ))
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
    Ok(image::imageops::resize(
        &img,
        scale(w),
        scale(h),
        image::imageops::FilterType::Lanczos3,
    ))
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

/// Independent display-referred tonal shaping. Not a Nikon curve or recovered sensor highlights.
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
fn extra_tone(rgb: [u16; 3], e: &Edits) -> [u16; 3] {
    if neutral_tone(e) {
        return rgb;
    }
    let shape = |c: u16| {
        let x = c as f32 / 65535.;
        let x = if e.negative { 1. - x } else { x };
        let low = if x <= 0.5 { 4. * x * (1. - 2. * x) } else { 0. };
        let h = 1. - x;
        let high = if h <= 0.5 { 4. * h * (1. - 2. * h) } else { 0. };
        let contrast = e.contrast
            + match e.style {
                1 => -0.16,
                2 => 0.20,
                _ => 0.,
            };
        let y = x
            + 0.18 * (e.shadows * low + e.highlights * high)
            + e.brightness * 0.20 * 4. * x * (1. - x)
            + e.dynamic_tone * 0.18 * (low - high);
        let y = if e.dehaze == 0. {
            y
        } else {
            (y - e.dehaze * 0.07) / (1. - e.dehaze * 0.07)
        };
        ((y - 0.5) * (contrast * 0.65).exp2() + 0.5).clamp(0., 1.)
    };
    let [r, g, b] = rgb.map(shape);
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
fn lch_adjust(rgb: [u16; 3], a: [f32; 3]) -> [u16; 3] {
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
    .map(srgb)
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
fn curve_tables(e: &Edits) -> Option<[Vec<u16>; 3]> {
    if e.levels == [0.; 2]
        && e.tone_ends == [0.; 2]
        && e.curves == [[0.; 3]; 4]
        && !e.free_curves.iter().any(|c| c.active)
    {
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
    for (sigma, amount, step) in [
        (1.25, e.denoise, Progress::Denoise),
        (1.25, e.sharpness, Progress::Sharpen),
        (2.4, e.mid_sharp * 0.55, Progress::Sharpen),
        (0.8, e.quick_sharp * 0.6, Progress::Sharpen),
        (4.0, e.clarity * 0.55, Progress::Clarity),
    ] {
        if amount == 0. {
            continue;
        }
        report(step);
        let sharpen = step != Progress::Denoise;
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        if img.len() >= 3 * 65536 && img.width() >= 32 && img.height() >= 32 {
            let k = if sharpen { amount } else { -amount.max(0.) };
            if k != 0. {
                img = apple_detail::filter(&img, sigma, Some(k));
            }
            continue;
        }
        let blur = image::imageops::blur(&img, sigma);
        for (p, b) in img.pixels_mut().zip(blur.pixels()) {
            for c in 0..3 {
                let old = p[c] as f32;
                let diffuse = b[c] as f32;
                let v = if sharpen {
                    old + amount * (old - diffuse)
                } else {
                    old + (diffuse - old) * amount.max(0.)
                };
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
    let e = edits.effective();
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
fn clone_patches(img: &mut Rgb16, e: &Edits) {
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
fn skin_adjust(img: &mut Rgb16, e: &Edits) {
    if e.skin_softness == 0. && e.skin_tone == 0. {
        return;
    }
    let smooth = if e.skin_softness > 0. {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        let blur = if img.len() >= 3 * 65536 && img.width() >= 32 && img.height() >= 32 {
            apple_detail::filter(img, 2.5, None)
        } else {
            image::imageops::blur(img, 2.5)
        };
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        let blur = image::imageops::blur(img, 2.5);
        Some(blur)
    } else {
        None
    };
    for (x, y, p) in img.enumerate_pixels_mut() {
        let [r, g, b] = p.0.map(|v| v as f32 / 65535.);
        let yv = 0.299 * r + 0.587 * g + 0.114 * b;
        let cb = 0.5 - 0.168736 * r - 0.331264 * g + 0.5 * b;
        let cr = 0.5 + 0.5 * r - 0.418688 * g - 0.081312 * b;
        if !(0.28..=0.6).contains(&cb) || !(0.48..=0.7).contains(&cr) || yv < 0.08 || r < g {
            continue;
        }
        let w = ((cr - 0.48) / 0.12).clamp(0., 1.)
            * ((0.68 - cr) / 0.1).clamp(0., 1.)
            * ((0.6 - cb) / 0.15).clamp(0., 1.);
        if let Some(s) = &smooth {
            let q = s[(x, y)];
            for i in 0..3 {
                let k = e.skin_softness * w * 0.7;
                p[i] = (p[i] as f32 * (1. - k) + q[i] as f32 * k).round() as u16;
            }
        }
        let gain = 1. + e.skin_tone * w * 0.15;
        p[0] = (p[0] as f32 * gain).clamp(0., 65535.).round() as u16;
        p[2] = (p[2] as f32 * (2. - gain)).clamp(0., 65535.).round() as u16;
    }
}
fn vignette(img: &mut Rgb16, e: &Edits) {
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
fn warp_geometry(img: &Rgb16, e: &Edits) -> Rgb16 {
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
fn film_grain(img: &mut Rgb16, e: &Edits) {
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
/// Clockwise rotation around frame center, same canvas size and black outside data.
fn straighten(img: &Rgb16, angle: f32) -> Rgb16 {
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
            pixels,
        }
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
        render_into(
            Rgb16::new(self.width, self.height),
            self.orientation,
            e,
            report,
            |i, _| self.pixels[i],
        )
    }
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

fn linear_gains(e: &Edits) -> [f32; 3] {
    let gain = e.ev.exp2();
    let warmth = e.warmth
        + if e.wb_kelvin == 0 {
            0.
        } else {
            ((1. / 5500. - 1. / e.wb_kelvin as f32) * 1.0e6 / 180.).clamp(-1., 1.)
        };
    [
        (warmth * 0.65 + e.tint * 0.2).exp2() * gain,
        (-e.tint * 0.4).exp2() * gain,
        (-warmth * 0.65 + e.tint * 0.2).exp2() * gain,
    ]
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub struct DisplayInput<'a> {
    pub linear: &'a [[f32; 3]],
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
        let e = e.effective().appearance();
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
        Some(DisplayInput {
            linear: &self.pixels,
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

fn render_into(
    mut pixels: Rgb16,
    orientation: image::metadata::Orientation,
    e: &Edits,
    report: &Reporter<'_>,
    sample: impl Fn(usize, [u16; 3]) -> [f32; 3] + Sync,
) -> Result<Rgb16> {
    e.validate()?;
    let (width, height) = pixels.dimensions();
    let mut effective = e.effective();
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
    let samples = &mut pixels.as_mut()[..len * 3];
    let simple = calibration.is_none()
        && tables.is_none()
        && e.mid == 0.
        && e.lch == [0.; 3]
        && neutral_tone(e);
    const BLOCK: usize = 16384;
    #[cfg(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(windows, target_arch = "x86_64")
    ))]
    let transfer = (len >= 1024 * 1024).then(transfer::table);
    let encode = |x| {
        #[cfg(any(
            all(target_os = "macos", target_arch = "aarch64"),
            all(windows, target_arch = "x86_64")
        ))]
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
            let mut out = std::array::from_fn(|i| encode(rgb[i] * gains[i] * radial_gain));
            if let Some((fit, lut)) = &calibration {
                out = fit.color(out.map(|v| lut[usize::from(v)]));
                if portrait_vivid {
                    out = portrait_to_vivid(out);
                }
            }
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
            out = lch_adjust(extra_tone(out, e), e.lch);
            if let Some(t) = &tables {
                for i in 0..3 {
                    out[i] = t[i][out[i] as usize];
                }
            }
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
    let mut img = detail(oriented, e, report);
    if e.grain != 0. {
        report(Progress::Grain);
    }
    film_grain(&mut img, e);
    report(Progress::Geometry);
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
            pixels: src
                .pixels()
                .map(|p| p.0.map(|v| table[usize::from(v)]))
                .collect(),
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
    fn independent_lch_clone_and_skin() {
        let rgb = [41000, 24000, 16000];
        assert_eq!(lch_adjust(rgb, [0.; 3]), rgb);
        assert_ne!(lch_adjust(rgb, [0.1, 0.2, 0.3]), rgb);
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
            pixels: vec![[0.5; 3]; 8],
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
            pixels: vec![[0.25, 0.5, 0.0]],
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
            pixels: vec![[0.1; 3]; 8],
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
            pixels: vec![[1., 0., 0.], [0., 1., 0.]],
        };
        let full = linear.render(0.).unwrap();
        assert_eq!(full.dimensions(), (1, 2));
        assert_eq!(full[(0, 0)].0, [0, 65535, 0]);
        assert_eq!(linear.preview(2048).render(0.).unwrap(), full);
    }
}

#[cfg(all(test, target_os = "macos", target_arch = "aarch64"))]
mod apple_tests;
