use crate::{Result, Rgb16, render};
use image::{DynamicImage, ImageDecoder, ImageReader, metadata::Orientation};
use rayon::prelude::*;
use std::path::Path;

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

#[derive(Debug, PartialEq)]
pub struct Mismatch {
    pub x: u32,
    pub y: u32,
    pub expected: [u16; 3],
    pub actual: [u16; 3],
}

#[derive(Default, Debug)]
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
#[derive(Debug)]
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

/// Perceptual color error summary for a tonal or skin region.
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
    pub shadows: RegionError,
    pub midtones: RegionError,
    pub highlights: RegionError,
    pub skin: RegionError,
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
/// including tonal (shadows/midtones/highlights) and skin-tone breakdowns.
pub fn perceptual_statistics(expected: &Rgb16, actual: &Rgb16) -> Result<PerceptualStatistics> {
    if expected.dimensions() != actual.dimensions() || expected.is_empty() {
        return Err("dimensions differ or image is empty".into());
    }
    let a = expected.as_raw().as_chunks::<3>().0;
    let b = actual.as_raw().as_chunks::<3>().0;
    let n = a.len() as u64;
    // Histogram of ΔE00 in 0.01-unit bins up to 100.00 (10,001 bins) for exact quantiles.
    const BINS: usize = 10_001;
    struct Acc {
        sum_de76: f64,
        sum_de00: f64,
        max_de00: f64,
        sum_dl: f64,
        sum_dc: f64,
        reg_n: [u64; 4],
        reg_de: [f64; 4],
        reg_dl: [f64; 4],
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
                reg_n: [0; 4],
                reg_de: [0.0; 4],
                reg_dl: [0.0; 4],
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
                    let dc = f64::from(lb[1].hypot(lb[2]) - la[1].hypot(la[2]));
                    s.sum_de76 += de76;
                    s.sum_de00 += de00;
                    if de00 > s.max_de00 {
                        s.max_de00 = de00;
                    }
                    s.sum_dl += dl;
                    s.sum_dc += dc;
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
                reg_n: [0; 4],
                reg_de: [0.0; 4],
                reg_dl: [0.0; 4],
                bins: vec![0u64; BINS],
            },
            |mut x, y| {
                x.sum_de76 += y.sum_de76;
                x.sum_de00 += y.sum_de00;
                x.max_de00 = x.max_de00.max(y.max_de00);
                x.sum_dl += y.sum_dl;
                x.sum_dc += y.sum_dc;
                for i in 0..4 {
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
        shadows: region(0),
        midtones: region(1),
        highlights: region(2),
        skin: region(3),
    })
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
}
