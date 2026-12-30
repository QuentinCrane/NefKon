use crate::{Result, Rgb16, render};
use image::{
    DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageReader, RgbImage,
    codecs::png::PngEncoder, metadata::Orientation,
};
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    fmt::Write as _,
    fs::{self, File},
    io::{BufWriter, Write},
    path::Path,
};

// Do not size the metadata budget from pixel dimensions. On small images the
// image decoder can silently return None for an ICC larger than that allowance.
pub(crate) fn tiff_bytes(
    mut ifd: tiff::decoder::IfdDecoder<'_>,
    tag: tiff::tags::Tag,
    limit: usize,
) -> Result<Option<Vec<u8>>> {
    use tiff::tags::Type;
    let Some(entry) = ifd.find_entry(tag) else {
        return Ok(None);
    };
    let size = usize::try_from(entry.count())?;
    if size == 0 || size > limit || !matches!(entry.field_type(), Type::BYTE | Type::UNDEFINED) {
        return Err(format!("invalid TIFF {tag:?} type or length: {size}").into());
    }
    let mut bytes = vec![0; size];
    if ifd.find_tag_bytes(tag, &mut bytes, 0)? != Some(size) {
        return Err("truncated TIFF metadata".into());
    }
    Ok(Some(bytes))
}

pub struct Reference {
    pub compression: u16,
    pub pixels: Rgb16,
    pub icc: Option<Vec<u8>>,
    pub orientation: Orientation,
}

impl Reference {
    pub fn open(path: &Path) -> Result<Self> {
        let reader = ImageReader::open(path)?.with_guessed_format()?;
        if reader.format() != Some(image::ImageFormat::Tiff) {
            return Err("reference must be TIFF".into());
        }
        use tiff::{decoder::Decoder, tags::Tag};
        let mut tags = Decoder::new(std::io::BufReader::new(std::fs::File::open(path)?))?;
        if tags.get_tag_u16_vec(Tag::BitsPerSample)? != [16, 16, 16]
            || tags.get_tag_u32(Tag::PhotometricInterpretation)? != 2
            || tags.get_tag_u32(Tag::SamplesPerPixel)? != 3
        {
            return Err("expected 3-channel 16-bit RGB TIFF tags".into());
        }
        let compression = tags
            .find_tag_unsigned::<u16>(Tag::Compression)?
            .unwrap_or(1);
        let mut decoder = reader.into_decoder()?;
        let orientation = decoder.orientation()?;
        let icc = tiff_bytes(tags.image_ifd(), Tag::IccProfile, 16 * 1024 * 1024)?;
        if decoder.color_type() != image::ColorType::Rgb16 {
            return Err(format!("expected RGB16, found {:?}", decoder.color_type()).into());
        }
        let DynamicImage::ImageRgb16(pixels) = DynamicImage::from_decoder(decoder)? else {
            return Err("decoder changed precision".into());
        };
        Ok(Self {
            compression,
            pixels,
            icc,
            orientation,
        })
    }

    pub fn from_rgb16(pixels: Rgb16, icc: Option<Vec<u8>>) -> Self {
        Self {
            compression: 1,
            pixels,
            icc,
            orientation: Orientation::NoTransforms,
        }
    }

    /// Display dimensions after applying the TIFF's EXIF orientation tag.
    pub fn oriented_dimensions(&self) -> (u32, u32) {
        let (w, h) = self.pixels.dimensions();
        match self.orientation {
            Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH => (h, w),
            _ => (w, h),
        }
    }

    /// Return a `Reference` with pixels rotated/flipped into upright (`NoTransforms`) layout.
    pub fn into_normalized(self) -> Self {
        if self.orientation == Orientation::NoTransforms {
            return self;
        }
        Self {
            compression: self.compression,
            pixels: normalize_orientation(self.pixels, self.orientation),
            icc: self.icc,
            orientation: Orientation::NoTransforms,
        }
    }

    pub fn summary(&self) -> String {
        format!(
            "RGB16 {}x{} orientation={:?} compression={} ICC={} bytes",
            self.pixels.width(),
            self.pixels.height(),
            self.orientation,
            self.compression,
            self.icc.as_ref().map_or(0, Vec::len)
        )
    }
}

/// Apply an EXIF orientation transform to an RGB16 buffer so pixels are upright.
pub fn normalize_orientation(pixels: Rgb16, orientation: Orientation) -> Rgb16 {
    if orientation == Orientation::NoTransforms {
        return pixels;
    }
    let mut img = DynamicImage::ImageRgb16(pixels);
    img.apply_orientation(orientation);
    img.into_rgb16()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mismatch {
    pub x: u32,
    pub y: u32,
    pub expected: [u16; 3],
    pub actual: [u16; 3],
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    pub changed_pixels: u64,
    pub max_delta: u16,
    pub first: Option<Mismatch>,
}

pub fn compare(expected: &Rgb16, actual: &Rgb16) -> Result<Difference> {
    if expected.dimensions() != actual.dimensions() || expected.is_empty() {
        return Err("dimensions differ or image is empty".into());
    }
    let mut diff = Difference::default();
    for ((x, y, a), b) in expected.enumerate_pixels().zip(actual.pixels()) {
        if a != b {
            diff.changed_pixels += 1;
            diff.first.get_or_insert(Mismatch {
                x,
                y,
                expected: a.0,
                actual: b.0,
            });
            for (u, v) in a.0.into_iter().zip(b.0) {
                diff.max_delta = diff.max_delta.max(u.abs_diff(v));
            }
        }
    }
    Ok(diff)
}

/// Encoded RGB sample diagnostics only (not colorimetric/perceptual uncertainty).
#[derive(Debug, Clone)]
pub struct Statistics {
    pub pixels: u64,
    pub channels: [ChannelError; 3],
    pub pixel_max_p50: u16,
    pub pixel_max_p95: u16,
    pub pixel_max_p99: u16,
}
#[derive(Debug, Default, Copy, Clone)]
pub struct ChannelError {
    pub mean_signed: f64,
    pub mae: f64,
    pub rmse: f64,
    pub equal_samples: u64,
}
pub fn statistics(expected: &Rgb16, actual: &Rgb16) -> Result<Statistics> {
    if expected.dimensions() != actual.dimensions() || expected.is_empty() {
        return Err("dimensions differ or image is empty".into());
    }
    let mut sums = [0i64; 3];
    let mut abs = [0u64; 3];
    let mut sq = [0f64; 3];
    let mut equal = [0u64; 3];
    let mut bins = vec![0u64; 65536];
    let n = u64::from(expected.width()) * u64::from(expected.height());
    for (a, b) in expected.pixels().zip(actual.pixels()) {
        let mut max = 0usize;
        for c in 0..3 {
            let d = i64::from(b[c]) - i64::from(a[c]);
            let dabs = d.unsigned_abs();
            sums[c] += d;
            abs[c] += dabs;
            sq[c] += (d as f64) * (d as f64);
            equal[c] += u64::from(d == 0);
            max = max.max(dabs as usize);
        }
        bins[max] += 1;
    }
    let pct = |q: f64| {
        let target = (n as f64 * q).ceil() as u64;
        let mut sum = 0;
        for (i, v) in bins.iter().enumerate() {
            sum += v;
            if sum >= target {
                return i as u16;
            }
        }
        u16::MAX
    };
    Ok(Statistics {
        pixels: n,
        channels: std::array::from_fn(|c| ChannelError {
            mean_signed: sums[c] as f64 / n as f64,
            mae: abs[c] as f64 / n as f64,
            rmse: (sq[c] / n as f64).sqrt(),
            equal_samples: equal[c],
        }),
        pixel_max_p50: pct(0.5),
        pixel_max_p95: pct(0.95),
        pixel_max_p99: pct(0.99),
    })
}

/// Peak Signal-to-Noise Ratio (dB) and MSE for 16-bit RGB images (peak = 65535).
/// Zero MSE returns `f64::INFINITY`.
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Psnr {
    pub rgb_db: f64,
    pub channels_db: [f64; 3],
    pub mse_rgb: f64,
    pub mse_channels: [f64; 3],
}

#[inline]
fn mse_to_psnr_db(mse: f64) -> f64 {
    if mse <= 0.0 {
        f64::INFINITY
    } else {
        const PEAK_SQ: f64 = 65535.0 * 65535.0;
        10.0 * (PEAK_SQ / mse).log10()
    }
}

/// Compute overall RGB and per-channel R, G, B PSNR in dB for two 16-bit RGB images.
/// Uses exact integer accumulation (`u128`) so zero MSE deterministically yields `f64::INFINITY`.
pub fn psnr(expected: &Rgb16, actual: &Rgb16) -> Result<Psnr> {
    if expected.dimensions() != actual.dimensions() || expected.is_empty() {
        return Err("dimensions differ or image is empty".into());
    }
    let a = expected.as_raw().as_chunks::<3>().0;
    let b = actual.as_raw().as_chunks::<3>().0;
    let sum_sq = a
        .par_chunks(16_384)
        .zip(b.par_chunks(16_384))
        .map(|(ca, cb)| {
            let mut acc = [0u128; 3];
            for (&pa, &pb) in ca.iter().zip(cb) {
                for c in 0..3 {
                    let d = u128::from(pa[c].abs_diff(pb[c]));
                    acc[c] += d * d;
                }
            }
            acc
        })
        .reduce(
            || [0u128; 3],
            |x, y| [x[0] + y[0], x[1] + y[1], x[2] + y[2]],
        );
    let n = a.len() as f64;
    let mse_channels = [
        sum_sq[0] as f64 / n,
        sum_sq[1] as f64 / n,
        sum_sq[2] as f64 / n,
    ];
    let total_sq = sum_sq[0] + sum_sq[1] + sum_sq[2];
    let mse_rgb = total_sq as f64 / (3.0 * n);
    Ok(Psnr {
        rgb_db: mse_to_psnr_db(mse_rgb),
        channels_db: mse_channels.map(mse_to_psnr_db),
        mse_rgb,
        mse_channels,
    })
}

const SSIM_WINDOW: usize = 11;
const SSIM_C1: f64 = 0.01 * 0.01;
const SSIM_C2: f64 = 0.03 * 0.03;

fn gaussian_kernel_11() -> [f64; SSIM_WINDOW] {
    let sigma = 1.5_f64;
    let mut k = [0.0_f64; SSIM_WINDOW];
    let mut sum = 0.0;
    for (i, slot) in k.iter_mut().enumerate() {
        let d = i as f64 - 5.0;
        let v = (-0.5 * (d / sigma).powi(2)).exp();
        *slot = v;
        sum += v;
    }
    for v in &mut k {
        *v /= sum;
    }
    // Pin center weight so symmetric taps sum to exact 1.0 in f64.
    k[5] = 1.0 - 2.0 * (k[0] + k[1] + k[2] + k[3] + k[4]);
    k
}

#[inline]
fn srgb16_luma(rgb: [u16; 3]) -> f64 {
    const INV_65535: f64 = 1.0 / 65535.0;
    (0.2126 * f64::from(rgb[0]) + 0.7152 * f64::from(rgb[1]) + 0.0722 * f64::from(rgb[2]))
        * INV_65535
}

#[inline]
fn ssim_from_moments(mu_x: f64, mu_y: f64, ex2: f64, ey2: f64, exy: f64) -> f64 {
    let raw_vx = ex2 - mu_x * mu_x;
    let raw_vy = ey2 - mu_y * mu_y;
    let raw_cov = exy - mu_x * mu_y;
    let var_x = raw_vx.max(0.0);
    let var_y = raw_vy.max(0.0);
    let cov_xy = if var_x == 0.0 || var_y == 0.0 {
        0.0
    } else if raw_vx == raw_vy && raw_cov == raw_vx {
        var_x
    } else {
        let limit = (var_x * var_y).sqrt();
        raw_cov.clamp(-limit, limit)
    };
    let num = (2.0 * mu_x * mu_y + SSIM_C1) * (2.0 * cov_xy + SSIM_C2);
    let den = (mu_x * mu_x + mu_y * mu_y + SSIM_C1) * (var_x + var_y + SSIM_C2);
    if num == den {
        1.0
    } else {
        (num / den).clamp(-1.0, 1.0)
    }
}

/// Windowed luminance SSIM (Wang et al. 2004) over Rec.709/sRGB luma normalized to `L = 1.0`
/// with `C1 = (0.01 * L)^2`, `C2 = (0.03 * L)^2`.
///
/// Uses a separable 11×11 circular-symmetric Gaussian window (`sigma = 1.5`) over all valid
/// interior windows when both dimensions are at least 11 pixels, and falls back to a single
/// uniform window over all pixels for smaller images. Identical images return exact `1.0`.
pub fn ssim(expected: &Rgb16, actual: &Rgb16) -> Result<f64> {
    if expected.dimensions() != actual.dimensions() || expected.is_empty() {
        return Err("dimensions differ or image is empty".into());
    }
    let w = expected.width() as usize;
    let h = expected.height() as usize;
    let a = expected.as_raw().as_chunks::<3>().0;
    let b = actual.as_raw().as_chunks::<3>().0;
    if w < SSIM_WINDOW || h < SSIM_WINDOW {
        let mut sx = 0.0;
        let mut sy = 0.0;
        let mut sx2 = 0.0;
        let mut sy2 = 0.0;
        let mut sxy = 0.0;
        for (&pa, &pb) in a.iter().zip(b) {
            let lx = srgb16_luma(pa);
            let ly = srgb16_luma(pb);
            sx += lx;
            sy += ly;
            sx2 += lx * lx;
            sy2 += ly * ly;
            sxy += lx * ly;
        }
        let n = a.len() as f64;
        return Ok(ssim_from_moments(sx / n, sy / n, sx2 / n, sy2 / n, sxy / n));
    }

    let k = gaussian_kernel_11();
    let out_w = w - (SSIM_WINDOW - 1);
    let out_h = h - (SSIM_WINDOW - 1);
    let strip_rows = 64usize;
    let num_strips = out_h.div_ceil(strip_rows);

    let fill_horiz = |row_y: usize, lum: &mut [(f64, f64)], dst: &mut [[f64; 5]]| {
        let off = row_y * w;
        let ra = &a[off..off + w];
        let rb = &b[off..off + w];
        for ((slot, &pa), &pb) in lum.iter_mut().zip(ra).zip(rb) {
            *slot = (srgb16_luma(pa), srgb16_luma(pb));
        }
        for (rx, out) in dst.iter_mut().enumerate() {
            let mut hx = 0.0;
            let mut hy = 0.0;
            let mut hx2 = 0.0;
            let mut hy2 = 0.0;
            let mut hxy = 0.0;
            for (&wt, &(lx, ly)) in k.iter().zip(&lum[rx..rx + SSIM_WINDOW]) {
                hx += wt * lx;
                hy += wt * ly;
                hx2 += wt * (lx * lx);
                hy2 += wt * (ly * ly);
                hxy += wt * (lx * ly);
            }
            *out = [hx, hy, hx2, hy2, hxy];
        }
    };

    // Collect per-strip sums in deterministic strip order so parallel reduction
    // never introduces scheduling-dependent floating-point drift.
    let strip_sums: Vec<f64> = (0..num_strips)
        .into_par_iter()
        .map(|strip| {
            let ry_start = strip * strip_rows;
            let ry_end = (ry_start + strip_rows).min(out_h);
            let mut lum = vec![(0.0_f64, 0.0_f64); w];
            let mut ring = vec![vec![[0.0_f64; 5]; out_w]; SSIM_WINDOW];
            let mut vert = vec![[0.0_f64; 5]; out_w];
            for (slot, row_slot) in ring.iter_mut().enumerate().take(SSIM_WINDOW - 1) {
                fill_horiz(ry_start + slot, &mut lum, row_slot);
            }
            let mut sum = 0.0_f64;
            for ry in ry_start..ry_end {
                let local = ry - ry_start;
                let newest = (local + SSIM_WINDOW - 1) % SSIM_WINDOW;
                fill_horiz(ry + SSIM_WINDOW - 1, &mut lum, &mut ring[newest]);
                let base = local % SSIM_WINDOW;
                vert.fill([0.0; 5]);
                for (ky, &wt) in k.iter().enumerate() {
                    let row = &ring[(base + ky) % SSIM_WINDOW];
                    for (acc, v) in vert.iter_mut().zip(row) {
                        acc[0] += wt * v[0];
                        acc[1] += wt * v[1];
                        acc[2] += wt * v[2];
                        acc[3] += wt * v[3];
                        acc[4] += wt * v[4];
                    }
                }
                for v in &vert {
                    sum += ssim_from_moments(v[0], v[1], v[2], v[3], v[4]);
                }
            }
            sum
        })
        .collect();

    let total: f64 = strip_sums.into_iter().sum();
    let total_windows = (out_w as u64 * out_h as u64) as f64;
    Ok(total / total_windows)
}

/// Perceptual color error summary for a tonal, chroma, or skin region.
#[derive(Debug, Default, Copy, Clone)]
pub struct RegionError {
    pub pixels: u64,
    pub mean_de00: f64,
    pub mean_dl: f64,
}

/// CIE Lab / CIEDE2000 perceptual comparison between two sRGB RGB16 images.
#[derive(Debug, Clone)]
pub struct PerceptualStatistics {
    pub pixels: u64,
    pub mean_de76: f64,
    pub mean_de00: f64,
    pub p50_de00: f64,
    pub p95_de00: f64,
    pub p99_de00: f64,
    pub max_de00: f64,
    pub mean_dl: f64,
    pub mean_dc: f64,
    pub pct_de00_gt_2: f64,
    pub pct_de00_gt_5: f64,
    pub shadows: RegionError,
    pub midtones: RegionError,
    pub highlights: RegionError,
    pub skin: RegionError,
    pub neutral_gray: RegionError,
    pub saturated: RegionError,
}

/// Convert sRGB-encoded RGB16 pixel to CIE L*a*b* (D65 illuminant).
#[inline]
pub fn rgb16_to_lab(rgb: [u16; 3]) -> [f32; 3] {
    let table = render::linear_table();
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
    [116. * fy - 16., 500. * (fx - fy), 200. * (fy - fz)]
}

/// Exact CIEDE2000 perceptual color difference (Sharma, Wu & Dalal 2005).
#[inline]
pub fn ciede2000(lab1: [f32; 3], lab2: [f32; 3]) -> f64 {
    let [l1, a1, b1] = lab1.map(f64::from);
    let [l2, a2, b2] = lab2.map(f64::from);
    let c1 = a1.hypot(b1);
    let c2 = a2.hypot(b2);
    let c_bar = 0.5 * (c1 + c2);
    let c_bar7 = c_bar.powi(7);
    let g = 0.5 * (1.0 - (c_bar7 / (c_bar7 + 25.0_f64.powi(7))).sqrt());
    let a1p = (1.0 + g) * a1;
    let a2p = (1.0 + g) * a2;
    let c1p = a1p.hypot(b1);
    let c2p = a2p.hypot(b2);
    let hue = |b: f64, ap: f64| {
        if b == 0.0 && ap == 0.0 {
            0.0
        } else {
            let deg = b.atan2(ap).to_degrees();
            if deg < 0.0 { deg + 360.0 } else { deg }
        }
    };
    let h1p = hue(b1, a1p);
    let h2p = hue(b2, a2p);
    let dlp = l2 - l1;
    let dcp = c2p - c1p;
    let dhp = if c1p * c2p == 0.0 {
        0.0
    } else {
        let mut d = h2p - h1p;
        if d > 180.0 {
            d -= 360.0;
        } else if d < -180.0 {
            d += 360.0;
        }
        d
    };
    let big_dhp = 2.0 * (c1p * c2p).sqrt() * (0.5 * dhp).to_radians().sin();
    let l_barp = 0.5 * (l1 + l2);
    let c_barp = 0.5 * (c1p + c2p);
    let h_barp = if c1p * c2p == 0.0 {
        h1p + h2p
    } else if (h1p - h2p).abs() <= 180.0 {
        0.5 * (h1p + h2p)
    } else if h1p + h2p < 360.0 {
        0.5 * (h1p + h2p + 360.0)
    } else {
        0.5 * (h1p + h2p - 360.0)
    };
    let t = 1.0 - 0.17 * (h_barp - 30.0).to_radians().cos()
        + 0.24 * (2.0 * h_barp).to_radians().cos()
        + 0.32 * (3.0 * h_barp + 6.0).to_radians().cos()
        - 0.20 * (4.0 * h_barp - 63.0).to_radians().cos();
    let d_theta = 30.0 * (-((h_barp - 275.0) / 25.0).powi(2)).exp();
    let c_barp7 = c_barp.powi(7);
    let r_c = 2.0 * (c_barp7 / (c_barp7 + 25.0_f64.powi(7))).sqrt();
    let lm50 = (l_barp - 50.0).powi(2);
    let s_l = 1.0 + (0.015 * lm50) / (20.0 + lm50).sqrt();
    let s_c = 1.0 + 0.045 * c_barp;
    let s_h = 1.0 + 0.015 * c_barp * t;
    let r_t = -(2.0 * d_theta).to_radians().sin() * r_c;
    let tl = dlp / s_l;
    let tc = dcp / s_c;
    let th = big_dhp / s_h;
    (tl * tl + tc * tc + th * th + r_t * tc * th)
        .max(0.0)
        .sqrt()
}

#[inline]
fn is_skin_lab(lab: [f32; 3]) -> bool {
    let [l, a, b] = lab;
    if !(35.0..=85.0).contains(&l) || !(5.0..=28.0).contains(&a) || !(8.0..=35.0).contains(&b) {
        return false;
    }
    let hue = b.atan2(a).to_degrees();
    (20.0..=75.0).contains(&hue)
}

/// Parallel CIE76 and CIEDE2000 perceptual comparison across two RGB16 images,
/// including tonal (shadows/midtones/highlights), chroma (neutral gray/saturated),
/// skin-tone breakdowns, and `% pixels with ΔE00 > 2.0 / 5.0`.
pub fn perceptual_statistics(expected: &Rgb16, actual: &Rgb16) -> Result<PerceptualStatistics> {
    if expected.dimensions() != actual.dimensions() || expected.is_empty() {
        return Err("dimensions differ or image is empty".into());
    }
    let a = expected.as_raw().as_chunks::<3>().0;
    let b = actual.as_raw().as_chunks::<3>().0;
    let n = a.len() as u64;
    // Histogram of ΔE00 in 0.01-unit bins up to 100.00 (10,001 bins) for exact quantiles.
    const BINS: usize = 10_001;
    const REGIONS: usize = 6;
    struct Acc {
        sum_de76: f64,
        sum_de00: f64,
        max_de00: f64,
        sum_dl: f64,
        sum_dc: f64,
        gt_2: u64,
        gt_5: u64,
        reg_n: [u64; REGIONS],
        reg_de: [f64; REGIONS],
        reg_dl: [f64; REGIONS],
        bins: Vec<u64>,
    }
    let acc = a
        .par_chunks(16384)
        .zip(b.par_chunks(16384))
        .fold(
            || Acc {
                sum_de76: 0.0,
                sum_de00: 0.0,
                max_de00: 0.0,
                sum_dl: 0.0,
                sum_dc: 0.0,
                gt_2: 0,
                gt_5: 0,
                reg_n: [0; REGIONS],
                reg_de: [0.0; REGIONS],
                reg_dl: [0.0; REGIONS],
                bins: vec![0u64; BINS],
            },
            |mut s, (ca, cb)| {
                for (&pa, &pb) in ca.iter().zip(cb) {
                    let la = rgb16_to_lab(pa);
                    let lb = rgb16_to_lab(pb);
                    let dl = f64::from(lb[0] - la[0]);
                    let da = f64::from(lb[1] - la[1]);
                    let db = f64::from(lb[2] - la[2]);
                    let de76 = (dl * dl + da * da + db * db).sqrt();
                    let de00 = ciede2000(la, lb);
                    let ca_ab = la[1].hypot(la[2]);
                    let cb_ab = lb[1].hypot(lb[2]);
                    let dc = f64::from(cb_ab - ca_ab);
                    s.sum_de76 += de76;
                    s.sum_de00 += de00;
                    if de00 > s.max_de00 {
                        s.max_de00 = de00;
                    }
                    s.sum_dl += dl;
                    s.sum_dc += dc;
                    s.gt_2 += u64::from(de00 > 2.0);
                    s.gt_5 += u64::from(de00 > 5.0);
                    let bin = ((de00 * 100.0).round() as usize).min(BINS - 1);
                    s.bins[bin] += 1;
                    let tone_idx = if la[0] < 25.0 {
                        0
                    } else if la[0] <= 75.0 {
                        1
                    } else {
                        2
                    };
                    s.reg_n[tone_idx] += 1;
                    s.reg_de[tone_idx] += de00;
                    s.reg_dl[tone_idx] += dl;
                    if is_skin_lab(la) {
                        s.reg_n[3] += 1;
                        s.reg_de[3] += de00;
                        s.reg_dl[3] += dl;
                    }
                    if ca_ab < 10.0 {
                        s.reg_n[4] += 1;
                        s.reg_de[4] += de00;
                        s.reg_dl[4] += dl;
                    } else if ca_ab >= 35.0 {
                        s.reg_n[5] += 1;
                        s.reg_de[5] += de00;
                        s.reg_dl[5] += dl;
                    }
                }
                s
            },
        )
        .reduce(
            || Acc {
                sum_de76: 0.0,
                sum_de00: 0.0,
                max_de00: 0.0,
                sum_dl: 0.0,
                sum_dc: 0.0,
                gt_2: 0,
                gt_5: 0,
                reg_n: [0; REGIONS],
                reg_de: [0.0; REGIONS],
                reg_dl: [0.0; REGIONS],
                bins: vec![0u64; BINS],
            },
            |mut x, y| {
                x.sum_de76 += y.sum_de76;
                x.sum_de00 += y.sum_de00;
                x.max_de00 = x.max_de00.max(y.max_de00);
                x.sum_dl += y.sum_dl;
                x.sum_dc += y.sum_dc;
                x.gt_2 += y.gt_2;
                x.gt_5 += y.gt_5;
                for i in 0..REGIONS {
                    x.reg_n[i] += y.reg_n[i];
                    x.reg_de[i] += y.reg_de[i];
                    x.reg_dl[i] += y.reg_dl[i];
                }
                for (bx, by) in x.bins.iter_mut().zip(y.bins) {
                    *bx += by;
                }
                x
            },
        );
    let pct = |q: f64| {
        let target = (n as f64 * q).ceil() as u64;
        let mut sum = 0;
        for (i, &v) in acc.bins.iter().enumerate() {
            sum += v;
            if sum >= target {
                return i as f64 / 100.0;
            }
        }
        100.0
    };
    let region = |i: usize| {
        let count = acc.reg_n[i];
        if count == 0 {
            RegionError::default()
        } else {
            RegionError {
                pixels: count,
                mean_de00: acc.reg_de[i] / count as f64,
                mean_dl: acc.reg_dl[i] / count as f64,
            }
        }
    };
    Ok(PerceptualStatistics {
        pixels: n,
        mean_de76: acc.sum_de76 / n as f64,
        mean_de00: acc.sum_de00 / n as f64,
        p50_de00: pct(0.50),
        p95_de00: pct(0.95),
        p99_de00: pct(0.99),
        max_de00: acc.max_de00,
        mean_dl: acc.sum_dl / n as f64,
        mean_dc: acc.sum_dc / n as f64,
        pct_de00_gt_2: (acc.gt_2 as f64 * 100.0) / n as f64,
        pct_de00_gt_5: (acc.gt_5 as f64 * 100.0) / n as f64,
        shadows: region(0),
        midtones: region(1),
        highlights: region(2),
        skin: region(3),
        neutral_gray: region(4),
        saturated: region(5),
    })
}

/// Alignment and color-space metadata comparison between expected and actual references.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlignmentReport {
    pub dimensions_match: bool,
    pub oriented_dimensions_match: bool,
    pub orientation_match: bool,
    pub orientation_normalized: bool,
    pub icc_match: bool,
    pub expected_dimensions: (u32, u32),
    pub actual_dimensions: (u32, u32),
    pub expected_orientation: Orientation,
    pub actual_orientation: Orientation,
    pub expected_icc_bytes: usize,
    pub actual_icc_bytes: usize,
    pub expected_icc_sha256: Option<String>,
    pub actual_icc_sha256: Option<String>,
    pub expected_summary: String,
    pub actual_summary: String,
}

fn icc_sha256(icc: Option<&[u8]>) -> Option<String> {
    icc.filter(|bytes| !bytes.is_empty())
        .map(|bytes| format!("{:x}", Sha256::digest(bytes)))
}

impl AlignmentReport {
    /// Inspect stored dimensions, EXIF orientations, and embedded ICC profiles of two references.
    /// `icc_match` requires both references to carry identical non-empty ICC profiles.
    pub fn compare(expected: &Reference, actual: &Reference) -> Self {
        let expected_dimensions = expected.pixels.dimensions();
        let actual_dimensions = actual.pixels.dimensions();
        let icc_match =
            expected.icc.as_ref().is_some_and(|v| !v.is_empty()) && expected.icc == actual.icc;
        Self {
            dimensions_match: expected_dimensions == actual_dimensions,
            oriented_dimensions_match: expected.oriented_dimensions()
                == actual.oriented_dimensions(),
            orientation_match: expected.orientation == actual.orientation,
            orientation_normalized: false,
            icc_match,
            expected_dimensions,
            actual_dimensions,
            expected_orientation: expected.orientation,
            actual_orientation: actual.orientation,
            expected_icc_bytes: expected.icc.as_ref().map_or(0, Vec::len),
            actual_icc_bytes: actual.icc.as_ref().map_or(0, Vec::len),
            expected_icc_sha256: icc_sha256(expected.icc.as_deref()),
            actual_icc_sha256: icc_sha256(actual.icc.as_deref()),
            expected_summary: expected.summary(),
            actual_summary: actual.summary(),
        }
    }
}

/// Verify dimensions and align EXIF orientations between two references before pixel comparison.
///
/// When both references share the same EXIF orientation, pixels are borrowed with zero copies.
/// When orientations differ, non-upright buffers are normalized via [`normalize_orientation`]
/// while `alignment.orientation_match` remains `false` and `alignment.orientation_normalized`
/// is set to `true`.
pub fn align_references<'a>(
    expected: &'a Reference,
    actual: &'a Reference,
) -> Result<(AlignmentReport, Cow<'a, Rgb16>, Cow<'a, Rgb16>)> {
    let mut alignment = AlignmentReport::compare(expected, actual);
    if expected.pixels.is_empty() || actual.pixels.is_empty() {
        return Err("dimensions differ or image is empty".into());
    }
    if expected.orientation == actual.orientation {
        if !alignment.dimensions_match {
            return Err(format!(
                "dimensions differ: expected {}x{}, actual {}x{}",
                alignment.expected_dimensions.0,
                alignment.expected_dimensions.1,
                alignment.actual_dimensions.0,
                alignment.actual_dimensions.1,
            )
            .into());
        }
        return Ok((
            alignment,
            Cow::Borrowed(&expected.pixels),
            Cow::Borrowed(&actual.pixels),
        ));
    }
    if !alignment.oriented_dimensions_match {
        let (ew, eh) = expected.oriented_dimensions();
        let (aw, ah) = actual.oriented_dimensions();
        return Err(format!(
            "dimensions differ even after orientation alignment: expected oriented {ew}x{eh} ({:?}), actual oriented {aw}x{ah} ({:?})",
            expected.orientation, actual.orientation
        )
        .into());
    }
    alignment.orientation_normalized = true;
    let exp_aligned = if expected.orientation == Orientation::NoTransforms {
        Cow::Borrowed(&expected.pixels)
    } else {
        Cow::Owned(normalize_orientation(
            expected.pixels.clone(),
            expected.orientation,
        ))
    };
    let act_aligned = if actual.orientation == Orientation::NoTransforms {
        Cow::Borrowed(&actual.pixels)
    } else {
        Cow::Owned(normalize_orientation(
            actual.pixels.clone(),
            actual.orientation,
        ))
    };
    Ok((alignment, exp_aligned, act_aligned))
}

/// Map a per-pixel CIEDE2000 value to a false-color RGB8 value:
/// - `0.0`: deep blue `[0, 0, 140]`
/// - `1.0`: cyan `[0, 255, 255]`
/// - `2.0`: green `[0, 255, 0]`
/// - `5.0`: yellow `[255, 255, 0]`
/// - `10.0`: red `[255, 0, 0]`
/// - `>= 20.0`: magenta `[255, 0, 255]`
#[inline]
pub fn de00_heatmap_rgb(de00: f64) -> [u8; 3] {
    const STOPS: [(f64, [f64; 3]); 6] = [
        (0.0, [0.0, 0.0, 140.0]),
        (1.0, [0.0, 255.0, 255.0]),
        (2.0, [0.0, 255.0, 0.0]),
        (5.0, [255.0, 255.0, 0.0]),
        (10.0, [255.0, 0.0, 0.0]),
        (20.0, [255.0, 0.0, 255.0]),
    ];
    if de00.is_nan() || de00 <= STOPS[0].0 {
        return [0, 0, 140];
    }
    if de00 >= STOPS[STOPS.len() - 1].0 {
        return [255, 0, 255];
    }
    for pair in STOPS.windows(2) {
        let (x0, c0) = pair[0];
        let (x1, c1) = pair[1];
        if de00 <= x1 {
            let t = (de00 - x0) / (x1 - x0);
            return [
                (c0[0] + (c1[0] - c0[0]) * t).round().clamp(0.0, 255.0) as u8,
                (c0[1] + (c1[1] - c0[1]) * t).round().clamp(0.0, 255.0) as u8,
                (c0[2] + (c1[2] - c0[2]) * t).round().clamp(0.0, 255.0) as u8,
            ];
        }
    }
    [255, 0, 255]
}

/// Build an RGB8 false-color CIEDE2000 heatmap image comparing `expected` and `actual`.
pub fn de00_heatmap_image(expected: &Rgb16, actual: &Rgb16) -> Result<RgbImage> {
    if expected.dimensions() != actual.dimensions() || expected.is_empty() {
        return Err("dimensions differ or image is empty".into());
    }
    let (w, h) = expected.dimensions();
    let a = expected.as_raw().as_chunks::<3>().0;
    let b = actual.as_raw().as_chunks::<3>().0;
    let mut rgb = vec![0u8; a.len() * 3];
    rgb.par_chunks_mut(16_384 * 3)
        .zip(a.par_chunks(16_384))
        .zip(b.par_chunks(16_384))
        .for_each(|((out, ca), cb)| {
            for ((dst, &pa), &pb) in out.as_chunks_mut::<3>().0.iter_mut().zip(ca).zip(cb) {
                let de00 = ciede2000(rgb16_to_lab(pa), rgb16_to_lab(pb));
                *dst = de00_heatmap_rgb(de00);
            }
        });
    RgbImage::from_raw(w, h, rgb).ok_or_else(|| "failed to construct RGB8 heatmap buffer".into())
}

/// Write a per-pixel CIEDE2000 false-color RGB8 PNG heatmap to `path`.
pub fn write_de00_heatmap(expected: &Rgb16, actual: &Rgb16, path: &Path) -> Result<()> {
    let img = de00_heatmap_image(expected, actual)?;
    let mut writer = BufWriter::new(File::create(path)?);
    PngEncoder::new(&mut writer).write_image(
        img.as_raw(),
        img.width(),
        img.height(),
        ExtendedColorType::Rgb8,
    )?;
    writer.flush()?;
    Ok(())
}

/// Complete quantitative quality comparison report between an expected reference and an actual image.
#[derive(Debug, Clone)]
pub struct QaReport {
    pub expected_label: String,
    pub actual_label: String,
    pub width: u32,
    pub height: u32,
    pub alignment: AlignmentReport,
    pub difference: Difference,
    pub rgb16: Statistics,
    pub psnr: Psnr,
    pub ssim: f64,
    pub ssim_window: &'static str,
    pub perceptual: PerceptualStatistics,
}

/// Evaluate all quantitative metrics on already-aligned RGB16 buffers with pre-computed metadata.
pub fn evaluate_aligned(
    alignment: AlignmentReport,
    expected: &Rgb16,
    actual: &Rgb16,
    expected_label: impl Into<String>,
    actual_label: impl Into<String>,
) -> Result<QaReport> {
    if expected.dimensions() != actual.dimensions() || expected.is_empty() {
        return Err("dimensions differ or image is empty".into());
    }
    let (width, height) = expected.dimensions();
    let difference = compare(expected, actual)?;
    let rgb16 = statistics(expected, actual)?;
    let psnr_stats = psnr(expected, actual)?;
    let ssim_val = ssim(expected, actual)?;
    let perceptual = perceptual_statistics(expected, actual)?;
    let ssim_window = if (width as usize) >= SSIM_WINDOW && (height as usize) >= SSIM_WINDOW {
        "11x11_gaussian_sigma_1.5"
    } else {
        "global_uniform_small_image"
    };
    Ok(QaReport {
        expected_label: expected_label.into(),
        actual_label: actual_label.into(),
        width,
        height,
        alignment,
        difference,
        rgb16,
        psnr: psnr_stats,
        ssim: ssim_val,
        ssim_window,
        perceptual,
    })
}

/// Align two `Reference` images and compute the complete quantitative QA report.
pub fn evaluate_references(
    expected: &Reference,
    actual: &Reference,
    expected_label: impl Into<String>,
    actual_label: impl Into<String>,
) -> Result<QaReport> {
    let (alignment, exp_aligned, act_aligned) = align_references(expected, actual)?;
    evaluate_aligned(
        alignment,
        &exp_aligned,
        &act_aligned,
        expected_label,
        actual_label,
    )
}

/// Convenience helper to compute a full `QaReport` directly from two RGB16 buffers.
pub fn evaluate_rgb16(expected: &Rgb16, actual: &Rgb16) -> Result<QaReport> {
    let exp_ref = Reference::from_rgb16(expected.clone(), None);
    let act_ref = Reference::from_rgb16(actual.clone(), None);
    let alignment = AlignmentReport::compare(&exp_ref, &act_ref);
    evaluate_aligned(alignment, expected, actual, "expected", "actual")
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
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

fn json_opt_str(value: Option<&str>) -> String {
    match value {
        Some(s) => json_escape(s),
        None => "null".to_owned(),
    }
}

fn json_f64(value: f64) -> String {
    if !value.is_finite() {
        return "null".to_owned();
    }
    let normalized = if value == 0.0 { 0.0 } else { value };
    format!("{normalized:.6}")
}

fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        let mut out = String::with_capacity(s.len() + 2);
        out.push('"');
        for ch in s.chars() {
            if ch == '"' {
                out.push_str("\"\"");
            } else {
                out.push(ch);
            }
        }
        out.push('"');
        out
    } else {
        s.to_owned()
    }
}

fn csv_f64(value: f64) -> String {
    if value.is_infinite() {
        if value.is_sign_positive() {
            "inf".to_owned()
        } else {
            "-inf".to_owned()
        }
    } else if value.is_nan() {
        "nan".to_owned()
    } else {
        let normalized = if value == 0.0 { 0.0 } else { value };
        format!("{normalized:.6}")
    }
}

fn fmt_db(value: f64) -> String {
    if value.is_infinite() && value.is_sign_positive() {
        "inf dB".to_owned()
    } else {
        format!("{value:.3} dB")
    }
}

impl QaReport {
    /// Serialize the report as strictly valid RFC-8259 JSON.
    /// Non-finite PSNR values (e.g. `f64::INFINITY` on zero MSE) serialize as `null`,
    /// accompanied by `"rgb_infinite": true`.
    pub fn to_json(&self) -> String {
        let mut out = String::with_capacity(2048);
        let mean_mae = self.rgb16.channels.iter().map(|c| c.mae).sum::<f64>() / 3.0;
        let first_mismatch = match &self.difference.first {
            None => "null".to_owned(),
            Some(m) => format!(
                "{{\"x\": {}, \"y\": {}, \"expected\": [{}, {}, {}], \"actual\": [{}, {}, {}]}}",
                m.x,
                m.y,
                m.expected[0],
                m.expected[1],
                m.expected[2],
                m.actual[0],
                m.actual[1],
                m.actual[2],
            ),
        };
        let region_json = |r: RegionError| {
            format!(
                "{{\"pixels\": {}, \"mean_de00\": {}, \"mean_dl\": {}}}",
                r.pixels,
                json_f64(r.mean_de00),
                json_f64(r.mean_dl),
            )
        };
        let channel_names = ["R", "G", "B"];
        let _ = writeln!(out, "{{");
        let _ = writeln!(out, "  \"schema_version\": 1,");
        let _ = writeln!(
            out,
            "  \"expected_label\": {},",
            json_escape(&self.expected_label)
        );
        let _ = writeln!(
            out,
            "  \"actual_label\": {},",
            json_escape(&self.actual_label)
        );
        let _ = writeln!(out, "  \"width\": {},", self.width);
        let _ = writeln!(out, "  \"height\": {},", self.height);
        let _ = writeln!(out, "  \"alignment\": {{");
        let _ = writeln!(
            out,
            "    \"dimensions_match\": {},",
            self.alignment.dimensions_match
        );
        let _ = writeln!(
            out,
            "    \"oriented_dimensions_match\": {},",
            self.alignment.oriented_dimensions_match
        );
        let _ = writeln!(
            out,
            "    \"orientation_match\": {},",
            self.alignment.orientation_match
        );
        let _ = writeln!(
            out,
            "    \"orientation_normalized\": {},",
            self.alignment.orientation_normalized
        );
        let _ = writeln!(out, "    \"icc_match\": {},", self.alignment.icc_match);
        let _ = writeln!(
            out,
            "    \"expected_dimensions\": [{}, {}],",
            self.alignment.expected_dimensions.0, self.alignment.expected_dimensions.1
        );
        let _ = writeln!(
            out,
            "    \"actual_dimensions\": [{}, {}],",
            self.alignment.actual_dimensions.0, self.alignment.actual_dimensions.1
        );
        let _ = writeln!(
            out,
            "    \"expected_orientation\": {},",
            json_escape(&format!("{:?}", self.alignment.expected_orientation))
        );
        let _ = writeln!(
            out,
            "    \"actual_orientation\": {},",
            json_escape(&format!("{:?}", self.alignment.actual_orientation))
        );
        let _ = writeln!(
            out,
            "    \"expected_icc_bytes\": {},",
            self.alignment.expected_icc_bytes
        );
        let _ = writeln!(
            out,
            "    \"actual_icc_bytes\": {},",
            self.alignment.actual_icc_bytes
        );
        let _ = writeln!(
            out,
            "    \"expected_icc_sha256\": {},",
            json_opt_str(self.alignment.expected_icc_sha256.as_deref())
        );
        let _ = writeln!(
            out,
            "    \"actual_icc_sha256\": {},",
            json_opt_str(self.alignment.actual_icc_sha256.as_deref())
        );
        let _ = writeln!(
            out,
            "    \"expected_summary\": {},",
            json_escape(&self.alignment.expected_summary)
        );
        let _ = writeln!(
            out,
            "    \"actual_summary\": {}",
            json_escape(&self.alignment.actual_summary)
        );
        let _ = writeln!(out, "  }},");
        let _ = writeln!(out, "  \"difference\": {{");
        let _ = writeln!(
            out,
            "    \"changed_pixels\": {},",
            self.difference.changed_pixels
        );
        let _ = writeln!(out, "    \"max_delta\": {},", self.difference.max_delta);
        let _ = writeln!(out, "    \"first_mismatch\": {first_mismatch}");
        let _ = writeln!(out, "  }},");
        let _ = writeln!(out, "  \"rgb16\": {{");
        let _ = writeln!(out, "    \"pixels\": {},", self.rgb16.pixels);
        let _ = writeln!(out, "    \"mean_mae\": {},", json_f64(mean_mae));
        let _ = writeln!(out, "    \"pixel_max_p50\": {},", self.rgb16.pixel_max_p50);
        let _ = writeln!(out, "    \"pixel_max_p95\": {},", self.rgb16.pixel_max_p95);
        let _ = writeln!(out, "    \"pixel_max_p99\": {},", self.rgb16.pixel_max_p99);
        let _ = writeln!(out, "    \"channels\": [");
        for (i, (name, ch)) in channel_names
            .iter()
            .zip(self.rgb16.channels.iter())
            .enumerate()
        {
            let comma = if i + 1 < 3 { "," } else { "" };
            let _ = writeln!(
                out,
                "      {{\"channel\": \"{name}\", \"mean_signed\": {}, \"mae\": {}, \"rmse\": {}, \"equal_samples\": {}}}{comma}",
                json_f64(ch.mean_signed),
                json_f64(ch.mae),
                json_f64(ch.rmse),
                ch.equal_samples
            );
        }
        let _ = writeln!(out, "    ]");
        let _ = writeln!(out, "  }},");
        let _ = writeln!(out, "  \"psnr\": {{");
        let _ = writeln!(out, "    \"rgb_db\": {},", json_f64(self.psnr.rgb_db));
        let _ = writeln!(
            out,
            "    \"rgb_infinite\": {},",
            self.psnr.rgb_db.is_infinite() && self.psnr.rgb_db.is_sign_positive()
        );
        let _ = writeln!(
            out,
            "    \"channels_db\": [{}, {}, {}],",
            json_f64(self.psnr.channels_db[0]),
            json_f64(self.psnr.channels_db[1]),
            json_f64(self.psnr.channels_db[2]),
        );
        let _ = writeln!(out, "    \"mse_rgb\": {},", json_f64(self.psnr.mse_rgb));
        let _ = writeln!(
            out,
            "    \"mse_channels\": [{}, {}, {}]",
            json_f64(self.psnr.mse_channels[0]),
            json_f64(self.psnr.mse_channels[1]),
            json_f64(self.psnr.mse_channels[2]),
        );
        let _ = writeln!(out, "  }},");
        let _ = writeln!(out, "  \"ssim\": {{");
        let _ = writeln!(out, "    \"luminance\": {},", json_f64(self.ssim));
        let _ = writeln!(out, "    \"window\": {}", json_escape(self.ssim_window));
        let _ = writeln!(out, "  }},");
        let _ = writeln!(out, "  \"perceptual\": {{");
        let _ = writeln!(out, "    \"pixels\": {},", self.perceptual.pixels);
        let _ = writeln!(
            out,
            "    \"mean_de76\": {},",
            json_f64(self.perceptual.mean_de76)
        );
        let _ = writeln!(
            out,
            "    \"mean_de00\": {},",
            json_f64(self.perceptual.mean_de00)
        );
        let _ = writeln!(
            out,
            "    \"p50_de00\": {},",
            json_f64(self.perceptual.p50_de00)
        );
        let _ = writeln!(
            out,
            "    \"p95_de00\": {},",
            json_f64(self.perceptual.p95_de00)
        );
        let _ = writeln!(
            out,
            "    \"p99_de00\": {},",
            json_f64(self.perceptual.p99_de00)
        );
        let _ = writeln!(
            out,
            "    \"max_de00\": {},",
            json_f64(self.perceptual.max_de00)
        );
        let _ = writeln!(
            out,
            "    \"mean_dl\": {},",
            json_f64(self.perceptual.mean_dl)
        );
        let _ = writeln!(
            out,
            "    \"mean_dc\": {},",
            json_f64(self.perceptual.mean_dc)
        );
        let _ = writeln!(
            out,
            "    \"pct_de00_gt_2\": {},",
            json_f64(self.perceptual.pct_de00_gt_2)
        );
        let _ = writeln!(
            out,
            "    \"pct_de00_gt_5\": {},",
            json_f64(self.perceptual.pct_de00_gt_5)
        );
        let _ = writeln!(out, "    \"regions\": {{");
        let _ = writeln!(
            out,
            "      \"shadows\": {},",
            region_json(self.perceptual.shadows)
        );
        let _ = writeln!(
            out,
            "      \"midtones\": {},",
            region_json(self.perceptual.midtones)
        );
        let _ = writeln!(
            out,
            "      \"highlights\": {},",
            region_json(self.perceptual.highlights)
        );
        let _ = writeln!(
            out,
            "      \"skin\": {},",
            region_json(self.perceptual.skin)
        );
        let _ = writeln!(
            out,
            "      \"neutral_gray\": {},",
            region_json(self.perceptual.neutral_gray)
        );
        let _ = writeln!(
            out,
            "      \"saturated\": {}",
            region_json(self.perceptual.saturated)
        );
        let _ = writeln!(out, "    }}");
        let _ = writeln!(out, "  }}");
        let _ = writeln!(out, "}}");
        out
    }

    pub fn write_json(&self, path: &Path) -> Result<()> {
        fs::write(path, self.to_json())?;
        Ok(())
    }

    pub fn csv_header() -> &'static str {
        concat!(
            "expected,actual,width,height,",
            "dimensions_match,oriented_dimensions_match,orientation_match,orientation_normalized,icc_match,",
            "expected_orientation,actual_orientation,expected_icc_bytes,actual_icc_bytes,",
            "changed_pixels,max_delta,",
            "rgb16_mean_mae,rgb16_r_mae,rgb16_g_mae,rgb16_b_mae,",
            "rgb16_r_rmse,rgb16_g_rmse,rgb16_b_rmse,",
            "rgb16_p50,rgb16_p95,rgb16_p99,",
            "psnr_rgb_db,psnr_r_db,psnr_g_db,psnr_b_db,ssim,",
            "mean_de76,mean_de00,p50_de00,p95_de00,p99_de00,max_de00,",
            "mean_dl,mean_dc,pct_de00_gt_2,pct_de00_gt_5,",
            "shadows_pixels,shadows_mean_de00,shadows_mean_dl,",
            "midtones_pixels,midtones_mean_de00,midtones_mean_dl,",
            "highlights_pixels,highlights_mean_de00,highlights_mean_dl,",
            "skin_pixels,skin_mean_de00,skin_mean_dl,",
            "neutral_gray_pixels,neutral_gray_mean_de00,neutral_gray_mean_dl,",
            "saturated_pixels,saturated_mean_de00,saturated_mean_dl"
        )
    }

    pub fn to_csv_row(&self) -> String {
        let mean_mae = self.rgb16.channels.iter().map(|c| c.mae).sum::<f64>() / 3.0;
        let fields: [String; 58] = [
            csv_escape(&self.expected_label),
            csv_escape(&self.actual_label),
            self.width.to_string(),
            self.height.to_string(),
            self.alignment.dimensions_match.to_string(),
            self.alignment.oriented_dimensions_match.to_string(),
            self.alignment.orientation_match.to_string(),
            self.alignment.orientation_normalized.to_string(),
            self.alignment.icc_match.to_string(),
            csv_escape(&format!("{:?}", self.alignment.expected_orientation)),
            csv_escape(&format!("{:?}", self.alignment.actual_orientation)),
            self.alignment.expected_icc_bytes.to_string(),
            self.alignment.actual_icc_bytes.to_string(),
            self.difference.changed_pixels.to_string(),
            self.difference.max_delta.to_string(),
            csv_f64(mean_mae),
            csv_f64(self.rgb16.channels[0].mae),
            csv_f64(self.rgb16.channels[1].mae),
            csv_f64(self.rgb16.channels[2].mae),
            csv_f64(self.rgb16.channels[0].rmse),
            csv_f64(self.rgb16.channels[1].rmse),
            csv_f64(self.rgb16.channels[2].rmse),
            self.rgb16.pixel_max_p50.to_string(),
            self.rgb16.pixel_max_p95.to_string(),
            self.rgb16.pixel_max_p99.to_string(),
            csv_f64(self.psnr.rgb_db),
            csv_f64(self.psnr.channels_db[0]),
            csv_f64(self.psnr.channels_db[1]),
            csv_f64(self.psnr.channels_db[2]),
            csv_f64(self.ssim),
            csv_f64(self.perceptual.mean_de76),
            csv_f64(self.perceptual.mean_de00),
            csv_f64(self.perceptual.p50_de00),
            csv_f64(self.perceptual.p95_de00),
            csv_f64(self.perceptual.p99_de00),
            csv_f64(self.perceptual.max_de00),
            csv_f64(self.perceptual.mean_dl),
            csv_f64(self.perceptual.mean_dc),
            csv_f64(self.perceptual.pct_de00_gt_2),
            csv_f64(self.perceptual.pct_de00_gt_5),
            self.perceptual.shadows.pixels.to_string(),
            csv_f64(self.perceptual.shadows.mean_de00),
            csv_f64(self.perceptual.shadows.mean_dl),
            self.perceptual.midtones.pixels.to_string(),
            csv_f64(self.perceptual.midtones.mean_de00),
            csv_f64(self.perceptual.midtones.mean_dl),
            self.perceptual.highlights.pixels.to_string(),
            csv_f64(self.perceptual.highlights.mean_de00),
            csv_f64(self.perceptual.highlights.mean_dl),
            self.perceptual.skin.pixels.to_string(),
            csv_f64(self.perceptual.skin.mean_de00),
            csv_f64(self.perceptual.skin.mean_dl),
            self.perceptual.neutral_gray.pixels.to_string(),
            csv_f64(self.perceptual.neutral_gray.mean_de00),
            csv_f64(self.perceptual.neutral_gray.mean_dl),
            self.perceptual.saturated.pixels.to_string(),
            csv_f64(self.perceptual.saturated.mean_de00),
            csv_f64(self.perceptual.saturated.mean_dl),
        ];
        fields.join(",")
    }

    pub fn to_csv(&self) -> String {
        format!("{}\n{}\n", Self::csv_header(), self.to_csv_row())
    }

    pub fn write_csv(&self, path: &Path) -> Result<()> {
        fs::write(path, self.to_csv())?;
        Ok(())
    }

    /// Format a concise, human-readable multi-line quantitative QA summary.
    pub fn format_summary(&self) -> String {
        let mut out = String::with_capacity(1024);
        let mean_mae = self.rgb16.channels.iter().map(|c| c.mae).sum::<f64>() / 3.0;
        let _ = writeln!(
            out,
            "expected={} [{}]",
            self.expected_label, self.alignment.expected_summary
        );
        let _ = writeln!(
            out,
            "actual={} [{}]",
            self.actual_label, self.alignment.actual_summary
        );
        let _ = writeln!(
            out,
            "alignment: dimensions_match={} oriented_dimensions_match={} orientation_match={} orientation_normalized={} icc_match={}",
            self.alignment.dimensions_match,
            self.alignment.oriented_dimensions_match,
            self.alignment.orientation_match,
            self.alignment.orientation_normalized,
            self.alignment.icc_match,
        );
        let _ = writeln!(
            out,
            "rgb16: {}x{} changed_pixels={} max_delta={} mae={mean_mae:.2} (R={:.2} G={:.2} B={:.2}) p50={} p95={} p99={}",
            self.width,
            self.height,
            self.difference.changed_pixels,
            self.difference.max_delta,
            self.rgb16.channels[0].mae,
            self.rgb16.channels[1].mae,
            self.rgb16.channels[2].mae,
            self.rgb16.pixel_max_p50,
            self.rgb16.pixel_max_p95,
            self.rgb16.pixel_max_p99,
        );
        let _ = writeln!(
            out,
            "signal: psnr_rgb={} (R={} G={} B={}) ssim={:.6} ({})",
            fmt_db(self.psnr.rgb_db),
            fmt_db(self.psnr.channels_db[0]),
            fmt_db(self.psnr.channels_db[1]),
            fmt_db(self.psnr.channels_db[2]),
            self.ssim,
            self.ssim_window,
        );
        let _ = writeln!(
            out,
            "perceptual: mean_de76={:.3} mean_de00={:.3} p50={:.2} p95={:.2} p99={:.2} max={:.2} mean_dL={:+.3} mean_dC={:+.3} gt2={:.2}% gt5={:.2}%",
            self.perceptual.mean_de76,
            self.perceptual.mean_de00,
            self.perceptual.p50_de00,
            self.perceptual.p95_de00,
            self.perceptual.p99_de00,
            self.perceptual.max_de00,
            self.perceptual.mean_dl,
            self.perceptual.mean_dc,
            self.perceptual.pct_de00_gt_2,
            self.perceptual.pct_de00_gt_5,
        );
        let _ = writeln!(
            out,
            "regions: shadows(n={}, de00={:.3}, dL={:+.3}) midtones(n={}, de00={:.3}, dL={:+.3}) highlights(n={}, de00={:.3}, dL={:+.3}) skin(n={}, de00={:.3}, dL={:+.3}) neutral_gray(n={}, de00={:.3}, dL={:+.3}) saturated(n={}, de00={:.3}, dL={:+.3})",
            self.perceptual.shadows.pixels,
            self.perceptual.shadows.mean_de00,
            self.perceptual.shadows.mean_dl,
            self.perceptual.midtones.pixels,
            self.perceptual.midtones.mean_de00,
            self.perceptual.midtones.mean_dl,
            self.perceptual.highlights.pixels,
            self.perceptual.highlights.mean_de00,
            self.perceptual.highlights.mean_dl,
            self.perceptual.skin.pixels,
            self.perceptual.skin.mean_de00,
            self.perceptual.skin.mean_dl,
            self.perceptual.neutral_gray.pixels,
            self.perceptual.neutral_gray.mean_de00,
            self.perceptual.neutral_gray.mean_dl,
            self.perceptual.saturated.pixels,
            self.perceptual.saturated.mean_de00,
            self.perceptual.saturated.mean_dl,
        );
        out
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statistics_sign_and_quantiles() {
        let a = Rgb16::from_pixel(2, 1, image::Rgb([10, 20, 30]));
        let mut b = a.clone();
        b[(1, 0)] = image::Rgb([6, 22, 30]);
        let s = statistics(&a, &b).unwrap();
        assert_eq!(s.channels[0].mean_signed, -2.);
        assert_eq!(s.channels[0].mae, 2.);
        assert_eq!(s.channels[0].rmse, 8f64.sqrt());
        assert_eq!(s.channels[2].equal_samples, 2);
        assert_eq!(s.pixel_max_p50, 0);
        assert_eq!(s.pixel_max_p95, 4);
    }
    #[test]
    fn detects_low_bit_in_final_channel() {
        let a = Rgb16::from_pixel(3, 2, image::Rgb([0, 1, 65535]));
        let mut b = a.clone();
        assert_eq!(compare(&a, &b).unwrap().changed_pixels, 0);
        b[(2, 1)].0[2] -= 1;
        let d = compare(&a, &b).unwrap();
        assert_eq!((d.changed_pixels, d.max_delta), (1, 1));
        assert_eq!(
            d.first,
            Some(Mismatch {
                x: 2,
                y: 1,
                expected: [0, 1, 65535],
                actual: [0, 1, 65534]
            })
        );
        assert!(compare(&a, &Rgb16::new(2, 3)).is_err());
    }

    #[test]
    fn ciede2000_matches_sharma_wu_dalal_reference_pairs() {
        // Sharma, Wu & Dalal (2005) Table 1 reference test pairs.
        for (a, b, expected) in [
            ([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425),
            ([50.0, 3.1571, -77.2803], [50.0, 0.0, -82.7485], 2.8615),
            ([50.0, 2.8361, -74.0200], [50.0, 0.0, -82.7485], 3.4412),
            ([50.0, -1.3802, -84.2814], [50.0, 0.0, -82.7485], 1.0000),
            ([50.0, 0.0, 0.0], [50.0, -1.0, 2.0], 2.3669),
            (
                [60.2574, -34.0099, 36.2677],
                [60.4626, -34.1751, 39.4387],
                1.2644,
            ),
            (
                [63.0109, -31.0961, -5.8663],
                [62.8187, -29.7946, -4.0864],
                1.2630,
            ),
            ([5.0, 0.0, 0.0], [5.0, 0.0, 0.0], 0.0),
        ] {
            let got = ciede2000(a, b);
            assert!(
                (got - expected).abs() < 0.0005,
                "ciede2000({a:?}, {b:?}) = {got:.6}, expected {expected:.4}"
            );
        }
        let img = Rgb16::from_pixel(4, 2, image::Rgb([46000, 31000, 24000]));
        let zero = perceptual_statistics(&img, &img).unwrap();
        assert_eq!(zero.mean_de00, 0.0);
        assert_eq!(zero.skin.pixels, 8);
    }

    #[test]
    fn counts_pixels_not_channels() {
        let d = compare(
            &Rgb16::new(1, 1),
            &Rgb16::from_pixel(1, 1, image::Rgb([1, 65535, 3])),
        )
        .unwrap();
        assert_eq!((d.changed_pixels, d.max_delta), (1, 65535));
    }

    // Minimal strict RFC-8259 JSON validator used only in tests (no extra crate deps).
    fn validate_rfc8259_json(input: &str) -> std::result::Result<(), String> {
        struct Parser<'a> {
            bytes: &'a [u8],
            pos: usize,
        }
        impl<'a> Parser<'a> {
            fn skip_ws(&mut self) {
                while self.pos < self.bytes.len()
                    && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\r' | b'\n')
                {
                    self.pos += 1;
                }
            }
            fn peek(&self) -> Option<u8> {
                self.bytes.get(self.pos).copied()
            }
            fn expect(&mut self, b: u8) -> std::result::Result<(), String> {
                if self.peek() == Some(b) {
                    self.pos += 1;
                    Ok(())
                } else {
                    Err(format!("expected '{}' at byte {}", b as char, self.pos))
                }
            }
            fn parse_value(&mut self) -> std::result::Result<(), String> {
                self.skip_ws();
                match self.peek() {
                    Some(b'{') => self.parse_object(),
                    Some(b'[') => self.parse_array(),
                    Some(b'"') => self.parse_string(),
                    Some(b't') => self.parse_literal(b"true"),
                    Some(b'f') => self.parse_literal(b"false"),
                    Some(b'n') => self.parse_literal(b"null"),
                    Some(b'-' | b'0'..=b'9') => self.parse_number(),
                    other => Err(format!("unexpected byte {other:?} at {}", self.pos)),
                }
            }
            fn parse_literal(&mut self, lit: &[u8]) -> std::result::Result<(), String> {
                if self.bytes[self.pos..].starts_with(lit) {
                    self.pos += lit.len();
                    Ok(())
                } else {
                    Err(format!("invalid literal at {}", self.pos))
                }
            }
            fn parse_string(&mut self) -> std::result::Result<(), String> {
                self.expect(b'"')?;
                while self.pos < self.bytes.len() {
                    let b = self.bytes[self.pos];
                    self.pos += 1;
                    match b {
                        b'"' => return Ok(()),
                        b'\\' => {
                            let esc = *self
                                .bytes
                                .get(self.pos)
                                .ok_or_else(|| "truncated escape".to_owned())?;
                            self.pos += 1;
                            match esc {
                                b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => {}
                                b'u' => {
                                    for _ in 0..4 {
                                        let h = *self
                                            .bytes
                                            .get(self.pos)
                                            .ok_or_else(|| "truncated \\u escape".to_owned())?;
                                        if !h.is_ascii_hexdigit() {
                                            return Err(format!("bad hex digit at {}", self.pos));
                                        }
                                        self.pos += 1;
                                    }
                                }
                                _ => return Err(format!("invalid escape at {}", self.pos - 1)),
                            }
                        }
                        c if c < 0x20 => {
                            return Err(format!("unescaped control byte 0x{c:02x}"));
                        }
                        _ => {}
                    }
                }
                Err("unterminated string".to_owned())
            }
            fn parse_number(&mut self) -> std::result::Result<(), String> {
                if self.peek() == Some(b'-') {
                    self.pos += 1;
                }
                match self.peek() {
                    Some(b'0') => self.pos += 1,
                    Some(b'1'..=b'9') => {
                        self.pos += 1;
                        while matches!(self.peek(), Some(b'0'..=b'9')) {
                            self.pos += 1;
                        }
                    }
                    _ => return Err(format!("invalid number at {}", self.pos)),
                }
                if self.peek() == Some(b'.') {
                    self.pos += 1;
                    if !matches!(self.peek(), Some(b'0'..=b'9')) {
                        return Err(format!("missing fraction digits at {}", self.pos));
                    }
                    while matches!(self.peek(), Some(b'0'..=b'9')) {
                        self.pos += 1;
                    }
                }
                if matches!(self.peek(), Some(b'e' | b'E')) {
                    self.pos += 1;
                    if matches!(self.peek(), Some(b'+' | b'-')) {
                        self.pos += 1;
                    }
                    if !matches!(self.peek(), Some(b'0'..=b'9')) {
                        return Err(format!("missing exponent digits at {}", self.pos));
                    }
                    while matches!(self.peek(), Some(b'0'..=b'9')) {
                        self.pos += 1;
                    }
                }
                Ok(())
            }
            fn parse_array(&mut self) -> std::result::Result<(), String> {
                self.expect(b'[')?;
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    self.parse_value()?;
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b']') => {
                            self.pos += 1;
                            return Ok(());
                        }
                        _ => return Err(format!("expected ',' or ']' at {}", self.pos)),
                    }
                }
            }
            fn parse_object(&mut self) -> std::result::Result<(), String> {
                self.expect(b'{')?;
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    self.skip_ws();
                    self.parse_string()?;
                    self.skip_ws();
                    self.expect(b':')?;
                    self.parse_value()?;
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b'}') => {
                            self.pos += 1;
                            return Ok(());
                        }
                        _ => return Err(format!("expected ',' or '}}' at {}", self.pos)),
                    }
                }
            }
        }
        let mut parser = Parser {
            bytes: input.as_bytes(),
            pos: 0,
        };
        parser.parse_value()?;
        parser.skip_ws();
        if parser.pos != parser.bytes.len() {
            return Err(format!("trailing bytes starting at {}", parser.pos));
        }
        Ok(())
    }

    // Minimal RFC-4180 single-line CSV field parser for test assertions.
    fn parse_csv_line(line: &str) -> Vec<String> {
        let mut fields = Vec::new();
        let mut chars = line.chars().peekable();
        loop {
            if chars.peek() == Some(&'"') {
                chars.next();
                let mut field = String::new();
                while let Some(c) = chars.next() {
                    if c == '"' {
                        if chars.peek() == Some(&'"') {
                            chars.next();
                            field.push('"');
                        } else {
                            break;
                        }
                    } else {
                        field.push(c);
                    }
                }
                fields.push(field);
                if chars.peek() == Some(&',') {
                    chars.next();
                } else {
                    break;
                }
            } else {
                let mut field = String::new();
                while let Some(&c) = chars.peek() {
                    if c == ',' {
                        break;
                    }
                    field.push(c);
                    chars.next();
                }
                fields.push(field);
                if chars.peek() == Some(&',') {
                    chars.next();
                } else {
                    break;
                }
            }
        }
        fields
    }

    #[test]
    fn identical_images_yield_infinite_psnr_exact_one_ssim_and_zero_de00() {
        // Test both textured windowed (>= 11x11) and small (< 11x11) identical images.
        let large = Rgb16::from_fn(24, 20, |x, y| {
            let r = ((x * 2700 + y * 500) % 65536) as u16;
            let g = ((x * 1100 + y * 2900) % 65536) as u16;
            let b = ((x * 3300 + y * 1700) % 65536) as u16;
            image::Rgb([r, g, b])
        });
        let p = psnr(&large, &large).unwrap();
        assert_eq!(p.rgb_db, f64::INFINITY);
        assert_eq!(p.channels_db, [f64::INFINITY; 3]);
        assert_eq!(p.mse_rgb, 0.0);
        assert_eq!(p.mse_channels, [0.0; 3]);

        let s_large = ssim(&large, &large).unwrap();
        assert_eq!(s_large, 1.0);

        let small = Rgb16::from_fn(5, 4, |x, y| {
            image::Rgb([
                (x * 12000) as u16,
                (y * 15000) as u16,
                ((x + y) * 7000) as u16,
            ])
        });
        assert_eq!(ssim(&small, &small).unwrap(), 1.0);

        let perc = perceptual_statistics(&large, &large).unwrap();
        assert_eq!(perc.mean_de00, 0.0);
        assert_eq!(perc.max_de00, 0.0);
        assert_eq!(perc.pct_de00_gt_2, 0.0);
        assert_eq!(perc.pct_de00_gt_5, 0.0);
    }

    #[test]
    fn psnr_matches_analytical_distortions() {
        // 1. Constant single-channel offset d=100 in R only:
        //    R MSE = 100^2, G/B MSE = 0 -> G/B PSNR = inf, RGB MSE = 100^2 / 3.
        let a = Rgb16::from_pixel(16, 16, image::Rgb([30000, 30000, 30000]));
        let b = Rgb16::from_pixel(16, 16, image::Rgb([30100, 30000, 30000]));
        let p = psnr(&a, &b).unwrap();
        let expected_r = 20.0 * (65535.0_f64 / 100.0).log10();
        let expected_rgb = 10.0 * (3.0 * 65535.0_f64 * 65535.0 / 10000.0).log10();
        assert!((p.channels_db[0] - expected_r).abs() < 1e-10);
        assert_eq!(p.channels_db[1], f64::INFINITY);
        assert_eq!(p.channels_db[2], f64::INFINITY);
        assert!((p.rgb_db - expected_rgb).abs() < 1e-10);

        // 2. Maximum possible distortion (black vs white): MSE = 65535^2 -> PSNR = 0.0 dB.
        let black = Rgb16::from_pixel(8, 8, image::Rgb([0, 0, 0]));
        let white = Rgb16::from_pixel(8, 8, image::Rgb([65535, 65535, 65535]));
        let zero_db = psnr(&black, &white).unwrap();
        assert_eq!(zero_db.rgb_db, 0.0);
        assert_eq!(zero_db.channels_db, [0.0; 3]);
    }

    #[test]
    fn ssim_matches_wang_2004_analytical_cases() {
        // 1. Constant luminance shift on 16x16 (>= 11x11 windowed path):
        //    var_x = var_y = cov_xy = 0 -> SSIM = (2*x*y + C1) / (x^2 + y^2 + C1).
        let x_u16 = 20000u16;
        let y_u16 = 40000u16;
        let img_a = Rgb16::from_pixel(16, 16, image::Rgb([x_u16; 3]));
        let img_b = Rgb16::from_pixel(16, 16, image::Rgb([y_u16; 3]));
        let x = f64::from(x_u16) / 65535.0;
        let y = f64::from(y_u16) / 65535.0;
        let expected_const = (2.0 * x * y + SSIM_C1) / (x * x + y * y + SSIM_C1);
        let got_const = ssim(&img_a, &img_b).unwrap();
        assert!(
            (got_const - expected_const).abs() < 1e-12,
            "got {got_const}, expected {expected_const}"
        );

        // 2. Mean-preserving contrast scaling & contrast inversion on a patterned 24x24 image:
        let pattern = Rgb16::from_fn(24, 24, |px, py| {
            let v = if (px + py) % 2 == 0 { 48000 } else { 16000 };
            image::Rgb([v; 3])
        });
        let half_contrast = Rgb16::from_fn(24, 24, |px, py| {
            let v = if (px + py) % 2 == 0 { 40000 } else { 24000 };
            image::Rgb([v; 3])
        });
        let inverted = Rgb16::from_fn(24, 24, |px, py| {
            let v = if (px + py) % 2 == 0 { 16000 } else { 48000 };
            image::Rgb([v; 3])
        });
        let s_half = ssim(&pattern, &half_contrast).unwrap();
        let s_inv = ssim(&pattern, &inverted).unwrap();
        assert!(s_half > 0.7 && s_half < 0.9, "s_half={s_half}");
        assert!(
            s_inv < 0.0,
            "inverted checkerboard should have negative SSIM, got {s_inv}"
        );
        assert!(s_half > s_inv);
    }

    #[test]
    fn regional_perceptual_stats_cover_tonal_skin_neutral_saturated_and_thresholds() {
        // 6 distinct 1-pixel categories (width=6, height=1):
        // 0: shadow + neutral gray (L* < 25, C*_ab < 10), identical -> dE00 = 0
        // 1: midtone + neutral gray (25 <= L* <= 75, C*_ab < 10), shifted -> dE00 in (2, 5)
        // 2: highlight + neutral gray (L* > 75, C*_ab < 10), shifted -> dE00 > 5
        // 3: skin tone (midtone, is_skin_lab=true), shifted slightly -> dE00 < 2
        // 4: saturated red (midtone, C*_ab >= 35), strongly shifted -> dE00 > 5
        // 5: saturated blue (midtone, C*_ab >= 35), moderately shifted -> dE00 in (2, 5)
        let exp_pixels: [[u16; 3]; 6] = [
            [8000, 8000, 8000],
            [32768, 32768, 32768],
            [58000, 58000, 58000],
            [46000, 31000, 24000],
            [60000, 8000, 8000],
            [8000, 14000, 58000],
        ];
        let act_pixels: [[u16; 3]; 6] = [
            [8000, 8000, 8000],
            [35500, 35500, 35500],
            [51000, 51000, 51000],
            [46500, 31200, 24100],
            [48000, 18000, 18000],
            [8000, 18000, 52000],
        ];

        // Verify per-pixel classification & exact dE00 expectations directly.
        let mut expected_gt2 = 0u64;
        let mut expected_gt5 = 0u64;
        let mut expected_skin = 0u64;
        let mut expected_neutral = 0u64;
        let mut expected_sat = 0u64;
        for (&p0, &p1) in exp_pixels.iter().zip(&act_pixels) {
            let l0 = rgb16_to_lab(p0);
            let l1 = rgb16_to_lab(p1);
            let de = ciede2000(l0, l1);
            let c0 = l0[1].hypot(l0[2]);
            expected_gt2 += u64::from(de > 2.0);
            expected_gt5 += u64::from(de > 5.0);
            expected_skin += u64::from(is_skin_lab(l0));
            expected_neutral += u64::from(c0 < 10.0);
            expected_sat += u64::from(c0 >= 35.0);
        }
        assert_eq!(expected_skin, 1);
        assert_eq!(expected_neutral, 3);
        assert_eq!(expected_sat, 2);
        assert!(expected_gt2 >= 3 && expected_gt5 >= 2 && expected_gt2 > expected_gt5);

        let expected = Rgb16::from_fn(6, 1, |x, _| image::Rgb(exp_pixels[x as usize]));
        let actual = Rgb16::from_fn(6, 1, |x, _| image::Rgb(act_pixels[x as usize]));
        let stats = perceptual_statistics(&expected, &actual).unwrap();

        assert_eq!(stats.pixels, 6);
        assert_eq!(stats.shadows.pixels, 1);
        assert_eq!(stats.shadows.mean_de00, 0.0);
        assert_eq!(stats.highlights.pixels, 1);
        assert!(stats.highlights.mean_de00 > 5.0);
        assert_eq!(stats.midtones.pixels, 4);
        assert_eq!(stats.skin.pixels, 1);
        assert!(stats.skin.mean_de00 > 0.0 && stats.skin.mean_de00 < 2.0);
        assert_eq!(stats.neutral_gray.pixels, 3);
        assert!(stats.neutral_gray.mean_de00 > 0.0);
        assert_eq!(stats.saturated.pixels, 2);
        assert!(stats.saturated.mean_de00 > 2.0);
        assert!((stats.pct_de00_gt_2 - (expected_gt2 as f64 * 100.0 / 6.0)).abs() < 1e-10);
        assert!((stats.pct_de00_gt_5 - (expected_gt5 as f64 * 100.0 / 6.0)).abs() < 1e-10);
    }

    #[test]
    fn alignment_metadata_and_orientation_normalization() {
        // 4x3 upright reference with unique pixel values per coordinate.
        let upright = Rgb16::from_fn(4, 3, |x, y| {
            image::Rgb([
                (x * 10000) as u16,
                (y * 20000) as u16,
                ((x + y) * 5000) as u16,
            ])
        });
        // Rotate270 of upright produces a 3x4 stored buffer whose EXIF Rotate90 restores upright!
        let stored_rot90 = normalize_orientation(upright.clone(), Orientation::Rotate270);
        assert_eq!(stored_rot90.dimensions(), (3, 4));
        assert_eq!(
            normalize_orientation(stored_rot90.clone(), Orientation::Rotate90),
            upright
        );

        let icc_a = vec![1u8, 2, 3, 4];
        let icc_b = vec![9u8, 8, 7, 6];
        let exp_ref = Reference {
            compression: 5,
            pixels: stored_rot90,
            icc: Some(icc_a.clone()),
            orientation: Orientation::Rotate90,
        };
        let act_ref = Reference {
            compression: 5,
            pixels: upright.clone(),
            icc: Some(icc_a.clone()),
            orientation: Orientation::NoTransforms,
        };

        let report = evaluate_references(&exp_ref, &act_ref, "nx.tif", "nefkon.tif").unwrap();
        assert!(!report.alignment.dimensions_match);
        assert!(report.alignment.oriented_dimensions_match);
        assert!(!report.alignment.orientation_match);
        assert!(report.alignment.orientation_normalized);
        assert!(report.alignment.icc_match);
        assert_eq!(report.alignment.expected_dimensions, (3, 4));
        assert_eq!(report.alignment.actual_dimensions, (4, 3));
        assert_eq!(report.alignment.expected_icc_bytes, 4);
        assert_eq!(report.alignment.actual_icc_bytes, 4);
        assert_eq!(
            report.alignment.expected_icc_sha256,
            report.alignment.actual_icc_sha256
        );
        assert!(report.alignment.expected_summary.contains("3x4"));
        assert!(report.alignment.actual_summary.contains("4x3"));
        assert_eq!(report.difference.changed_pixels, 0);
        assert_eq!(report.psnr.rgb_db, f64::INFINITY);
        assert_eq!(report.ssim, 1.0);
        assert_eq!(report.perceptual.mean_de00, 0.0);

        // ICC mismatch and missing ICC must both report icc_match = false.
        let diff_icc = Reference::from_rgb16(upright.clone(), Some(icc_b));
        assert!(!AlignmentReport::compare(&act_ref, &diff_icc).icc_match);
        let no_icc_a = Reference::from_rgb16(upright.clone(), None);
        let no_icc_b = Reference::from_rgb16(upright, None);
        assert!(!AlignmentReport::compare(&no_icc_a, &no_icc_b).icc_match);

        // into_normalized converts to NoTransforms idempotently.
        let norm = exp_ref.into_normalized();
        assert_eq!(norm.orientation, Orientation::NoTransforms);
        assert_eq!(norm.pixels.dimensions(), (4, 3));
    }

    #[test]
    fn heatmap_color_stops_and_png_round_trip() {
        assert_eq!(de00_heatmap_rgb(0.0), [0, 0, 140]);
        assert_eq!(de00_heatmap_rgb(1.0), [0, 255, 255]);
        assert_eq!(de00_heatmap_rgb(2.0), [0, 255, 0]);
        assert_eq!(de00_heatmap_rgb(5.0), [255, 255, 0]);
        assert_eq!(de00_heatmap_rgb(10.0), [255, 0, 0]);
        assert_eq!(de00_heatmap_rgb(25.0), [255, 0, 255]);
        assert_eq!(de00_heatmap_rgb(f64::NAN), [0, 0, 140]);

        let expected = Rgb16::from_fn(4, 2, |x, _| {
            if x < 2 {
                image::Rgb([32000, 32000, 32000])
            } else {
                image::Rgb([0, 0, 0])
            }
        });
        let actual = Rgb16::from_fn(4, 2, |x, _| {
            if x < 2 {
                image::Rgb([32000, 32000, 32000])
            } else {
                image::Rgb([65535, 65535, 65535])
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("de00_heatmap.png");
        write_de00_heatmap(&expected, &actual, &path).unwrap();

        let reader = ImageReader::open(&path)
            .unwrap()
            .with_guessed_format()
            .unwrap();
        assert_eq!(reader.format(), Some(image::ImageFormat::Png));
        let decoded = reader.decode().unwrap();
        assert_eq!(decoded.color(), image::ColorType::Rgb8);
        let rgb8 = decoded.into_rgb8();
        assert_eq!(rgb8.dimensions(), (4, 2));
        // Left half identical (dE00 = 0 -> deep blue), right half black-vs-white (dE00 = 100 -> magenta).
        assert_eq!(rgb8[(0, 0)].0, [0, 0, 140]);
        assert_eq!(rgb8[(1, 1)].0, [0, 0, 140]);
        assert_eq!(rgb8[(2, 0)].0, [255, 0, 255]);
        assert_eq!(rgb8[(3, 1)].0, [255, 0, 255]);
    }

    #[test]
    fn json_and_csv_serialization_validity() {
        // 1. Identical images (infinite PSNR must emit valid RFC-8259 JSON `null`, never `inf`).
        let base = Rgb16::from_pixel(12, 12, image::Rgb([30000, 30000, 30000]));
        let icc = vec![0x61, 0x63, 0x73, 0x70];
        let ref_a = Reference::from_rgb16(base.clone(), Some(icc.clone()));
        let ref_b = Reference::from_rgb16(base.clone(), Some(icc));
        let tricky_expected = "dir/with \"quotes\", comma\\and\ttab.tif";
        let tricky_actual = "out/line1\nline2.tif";
        let identical =
            evaluate_references(&ref_a, &ref_b, tricky_expected, tricky_actual).unwrap();

        let json_ident = identical.to_json();
        validate_rfc8259_json(&json_ident)
            .unwrap_or_else(|e| panic!("invalid JSON for identical report: {e}\n{json_ident}"));
        assert!(json_ident.contains("\"rgb_db\": null"));
        assert!(json_ident.contains("\"rgb_infinite\": true"));
        assert!(json_ident.contains("\"first_mismatch\": null"));

        let csv_ident = identical.to_csv();
        let header_cols = parse_csv_line(QaReport::csv_header());
        let row_cols = parse_csv_line(&identical.to_csv_row());
        assert_eq!(header_cols.len(), row_cols.len());
        assert_eq!(row_cols[0], tricky_expected);
        assert_eq!(row_cols[1], tricky_actual);
        let psnr_idx = header_cols.iter().position(|c| c == "psnr_rgb_db").unwrap();
        assert_eq!(row_cols[psnr_idx], "inf");
        assert!(csv_ident.ends_with('\n'));

        // 2. Distorted images (finite PSNR + non-null first_mismatch + write_json/write_csv).
        let mut distorted_px = base;
        distorted_px[(3, 4)] = image::Rgb([45000, 20000, 15000]);
        let ref_c = Reference::from_rgb16(distorted_px, None);
        let distorted = evaluate_references(&ref_a, &ref_c, "ref.tif", "test.tif").unwrap();

        let dir = tempfile::tempdir().unwrap();
        let json_path = dir.path().join("report.json");
        let csv_path = dir.path().join("report.csv");
        distorted.write_json(&json_path).unwrap();
        distorted.write_csv(&csv_path).unwrap();

        let json_disk = fs::read_to_string(&json_path).unwrap();
        validate_rfc8259_json(&json_disk)
            .unwrap_or_else(|e| panic!("invalid JSON on disk: {e}\n{json_disk}"));
        assert!(json_disk.contains("\"rgb_infinite\": false"));
        assert!(json_disk.contains("\"x\": 3, \"y\": 4"));

        let csv_disk = fs::read_to_string(&csv_path).unwrap();
        let lines: Vec<&str> = csv_disk.lines().collect();
        assert_eq!(lines.len(), 2);
        let disk_header = parse_csv_line(lines[0]);
        let disk_row = parse_csv_line(lines[1]);
        assert_eq!(disk_header.len(), disk_row.len());
        let psnr_val: f64 = disk_row[psnr_idx].parse().unwrap();
        assert!(psnr_val.is_finite() && psnr_val > 0.0);
    }

    #[test]
    fn rejects_mismatched_dimensions_and_empty_images() {
        let a = Rgb16::from_pixel(4, 3, image::Rgb([1000, 2000, 3000]));
        let b = Rgb16::from_pixel(3, 4, image::Rgb([1000, 2000, 3000]));
        let empty = Rgb16::new(0, 0);
        let empty_w = Rgb16::new(0, 4);
        let empty_h = Rgb16::new(4, 0);

        let dir = tempfile::tempdir().unwrap();
        let hm_path = dir.path().join("never.png");

        for (x, y) in [
            (&a, &b),
            (&empty, &empty),
            (&empty_w, &empty_w),
            (&empty_h, &empty_h),
            (&a, &empty),
        ] {
            assert!(compare(x, y).is_err());
            assert!(statistics(x, y).is_err());
            assert!(psnr(x, y).is_err());
            assert!(ssim(x, y).is_err());
            assert!(perceptual_statistics(x, y).is_err());
            assert!(de00_heatmap_image(x, y).is_err());
            assert!(write_de00_heatmap(x, y, &hm_path).is_err());
            assert!(evaluate_rgb16(x, y).is_err());
        }
        assert!(!hm_path.exists());

        let ra = Reference::from_rgb16(a, None);
        let rb = Reference::from_rgb16(b, None);
        assert!(align_references(&ra, &rb).is_err());
        assert!(evaluate_references(&ra, &rb, "a", "b").is_err());
    }

    #[test]
    fn tiff_reference_round_trip_and_all_eight_orientations() {
        let dir = tempfile::tempdir().unwrap();
        let expected_path = dir.path().join("expected.tif");
        let actual_path = dir.path().join("actual.tif");
        let img_a = Rgb16::from_fn(16, 12, |x, y| {
            image::Rgb([
                (x * 4000) as u16,
                (y * 5000) as u16,
                ((x + y) * 2000) as u16,
            ])
        });
        let mut img_b = img_a.clone();
        img_b[(8, 6)] = image::Rgb([60000, 10000, 10000]);
        let icc = moxcms::ColorProfile::new_srgb().encode().unwrap();
        crate::output::export(&expected_path, img_a.clone(), Some(icc.clone())).unwrap();
        crate::output::export(&actual_path, img_b, Some(icc)).unwrap();

        let ref_a = Reference::open(&expected_path).unwrap();
        let ref_b = Reference::open(&actual_path).unwrap();
        let report = evaluate_references(&ref_a, &ref_b, "expected.tif", "actual.tif").unwrap();
        assert!(report.alignment.dimensions_match);
        assert!(report.alignment.orientation_match);
        assert!(!report.alignment.orientation_normalized);
        assert!(report.alignment.icc_match);
        assert_eq!(report.difference.changed_pixels, 1);
        assert!(report.psnr.rgb_db.is_finite());
        assert!(report.ssim < 1.0 && report.ssim > 0.9);
        assert_eq!(report.ssim_window, "11x11_gaussian_sigma_1.5");

        // Verify all 8 EXIF orientations round-trip cleanly with their inverse orientation.
        let pairs = [
            (Orientation::NoTransforms, Orientation::NoTransforms),
            (Orientation::FlipHorizontal, Orientation::FlipHorizontal),
            (Orientation::Rotate180, Orientation::Rotate180),
            (Orientation::FlipVertical, Orientation::FlipVertical),
            (Orientation::Rotate90FlipH, Orientation::Rotate90FlipH),
            (Orientation::Rotate90, Orientation::Rotate270),
            (Orientation::Rotate270FlipH, Orientation::Rotate270FlipH),
            (Orientation::Rotate270, Orientation::Rotate90),
        ];
        for (fwd, inv) in pairs {
            let stored = normalize_orientation(img_a.clone(), inv);
            let oriented_ref = Reference {
                compression: 1,
                pixels: stored,
                icc: None,
                orientation: fwd,
            };
            let upright_ref = Reference::from_rgb16(img_a.clone(), None);
            let rep =
                evaluate_references(&oriented_ref, &upright_ref, "stored", "upright").unwrap();
            assert_eq!(rep.difference.changed_pixels, 0, "failed for {fwd:?}");
            assert_eq!(rep.psnr.rgb_db, f64::INFINITY, "failed for {fwd:?}");
            assert_eq!(rep.ssim, 1.0, "failed for {fwd:?}");
        }
    }
}
