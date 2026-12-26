//! RGB16 Gaussian passes for Apple Silicon. Each worker owns an output
//! stripe and a small float tile instead of two full-frame float images.
//! Use the same symmetric kernel, clamped edges, FMA order and intermediate
//! rounding as image 0.25.10 on arm64.
use super::Rgb16;
use rayon::prelude::*;

fn kernel(sigma: f32) -> Vec<f32> {
    let radius = ((((sigma - 0.8) / 0.3 + 1.) * 2. + 1.).max(3.) as usize) / 2;
    let scale = 1. / ((2. * std::f32::consts::PI).sqrt() * sigma);
    let mut taps: Vec<f32> = (0..=2 * radius)
        .map(|i| {
            let t = (i as f32 - radius as f32) / sigma;
            (-0.5 * t.powf(2.)).exp() * scale
        })
        .collect();
    let norm = 1. / taps.iter().sum::<f32>();
    taps.truncate(radius + 1);
    taps.iter_mut().for_each(|v| *v *= norm);
    taps
}

// Contiguous loops provide vectors of independent samples for ARM NEON.
// Accumulate outside-in to preserve rounding at every tap.
#[inline]
fn convolve(input: &[f32], step: usize, weights: &[f32], out: &mut [f32]) {
    let r = weights.len() - 1;
    let n = out.len();
    let center = &input[r * step..][..n];
    for (y, &x) in out.iter_mut().zip(center) {
        *y = x * weights[r];
    }
    for (i, &k) in weights[..r].iter().enumerate() {
        let left = &input[i * step..][..n];
        let right = &input[(2 * r - i) * step..][..n];
        for ((y, &a), &b) in out.iter_mut().zip(left).zip(right) {
            *y = (a + b).mul_add(k, *y);
        }
    }
}

// None returns only the blur for the skin mask. Otherwise combine the
// vertical pass with the signed sharpening or denoising adjustment.
pub(super) fn filter(img: &Rgb16, sigma: f32, mix: Option<f32>) -> Rgb16 {
    const ROWS: usize = 96;
    const COLS: usize = 512;
    let (w, h) = img.dimensions();
    let mut dst = Rgb16::new(w, h);
    let (w, h) = (w as usize, h as usize);
    let weights = kernel(sigma);
    let r = weights.len() - 1;
    let stride = w * 3;
    dst.as_mut()
        .par_chunks_mut(ROWS * stride)
        .enumerate()
        .for_each_init(
            || {
                (
                    vec![0.; (COLS + 2 * r) * 3],
                    vec![0.; (ROWS + 2 * r) * COLS * 3],
                    vec![0.; COLS * 3],
                )
            },
            |(line, tile, blur), (band, rows)| {
                let top = band * ROWS;
                let height = rows.len() / stride;
                for x in (0..w).step_by(COLS) {
                    let n = 3 * COLS.min(w - x);
                    let left = (r.saturating_sub(x)) * 3;
                    let begin = x.saturating_sub(r) * 3;
                    let end = (x * 3 + n + 3 * r).min(stride);
                    let right = left + end - begin;
                    for i in 0..height + 2 * r {
                        let y = (top + i).saturating_sub(r).min(h - 1);
                        let src = &img.as_raw()[y * stride..][..stride];
                        for (v, &s) in line[left..right].iter_mut().zip(&src[begin..end]) {
                            *v = s as f32;
                        }
                        for p in line[..left].as_chunks_mut::<3>().0 {
                            p.copy_from_slice(&[src[0] as f32, src[1] as f32, src[2] as f32]);
                        }
                        for p in line[right..n + 6 * r].as_chunks_mut::<3>().0 {
                            p.copy_from_slice(&[
                                src[stride - 3] as f32,
                                src[stride - 2] as f32,
                                src[stride - 1] as f32,
                            ]);
                        }
                        convolve(line, 3, &weights, &mut tile[i * n..][..n]);
                    }
                    for i in 0..height {
                        let out = &mut rows[i * stride + 3 * x..][..n];
                        let orig = &img.as_raw()[(top + i) * stride + 3 * x..][..n];
                        convolve(&tile[i * n..], n, &weights, &mut blur[..n]);
                        if let Some(k) = mix {
                            for ((d, &s), &b) in out.iter_mut().zip(orig).zip(&blur[..n]) {
                                let v = s as f32;
                                *d = (v + k * (v - b.round())).clamp(0., 65535.).round() as u16;
                            }
                        } else {
                            for (d, &b) in out.iter_mut().zip(&blur[..n]) {
                                *d = b.round() as u16;
                            }
                        }
                    }
                }
            },
        );
    dst
}

#[cfg(test)]
mod tests {
    use super::*;
    fn check(w: u32, h: u32, sigma: f32, k: Option<f32>) {
        let img = Rgb16::from_fn(w, h, |x, y| {
            let i = (y * w + x).wrapping_mul(2654435761);
            image::Rgb([i as u16, (i >> 16) as u16, if x < 10 { 65535 } else { 0 }])
        });
        let now = std::time::Instant::now();
        let mut expected = image::imageops::blur(&img, sigma);
        if let Some(amount) = k {
            for (d, &p) in expected.as_mut().iter_mut().zip(img.as_raw()) {
                let old = p as f32;
                *d = (old + amount * (old - *d as f32)).clamp(0., 65535.).round() as u16;
            }
        }
        let elapsed = now.elapsed();
        let now = std::time::Instant::now();
        let got = filter(&img, sigma, k);
        println!(
            "detail {w}x{h} sigma {sigma} original={elapsed:?} tiled={:?}",
            now.elapsed()
        );
        let diff = got
            .as_raw()
            .iter()
            .zip(expected.as_raw())
            .position(|(a, b)| a != b);
        assert_eq!(diff, None, "{w}x{h} sigma {sigma} mix {k:?}");
    }
    #[test]
    fn matches_blur_at_edges_and_tile_boundaries() {
        for sigma in [0.8, 1.25, 2.4, 2.5, 4.] {
            for mix in [None, Some(-0.41), Some(1.27)] {
                check(519, 201, sigma, mix);
            }
        }
    }
    #[test]
    #[ignore = "release detail performance"]
    fn detail_latency() {
        for (w, h) in [(1856, 1238), (5568, 3712)] {
            for sigma in [1.25, 4.] {
                check(w, h, sigma, Some(0.7));
            }
        }
    }
}
