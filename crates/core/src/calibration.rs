//! Estimate a small, per-shot camera appearance model. The embedded preview
//! supplies measurements only. No pixels from it are used by the renderer.
use crate::{Result, Rgb16, decode, render};
use image::RgbImage;
use std::path::Path;

mod color;
pub use color::ColorRefinement;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraFit {
    pub tone: bool,
    pub geometry: bool,
    // OETF-domain knots x = i/32, with the white endpoint implicit.
    curve: [u16; 32],
    matrix: [[f32; 3]; 3],
    // Inverse radial polynomial in squared fraction of the half diagonal.
    radial: [f32; 3],
    horizontal: f32,
    pub corner_ev: f32,
    // Present only on newly estimated photos with a supported source look.
    // Older fits retain their original handling of the independent vivid style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vivid_from_portrait: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_refinement: Option<ColorRefinement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chroma: Option<ChromaNoise>,
}
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChromaNoise {
    pub enabled: bool,
    pub(crate) sigma: u16,
    pub(crate) edge: u32,
}
#[derive(Debug)]
pub struct Measurement {
    pub fit: CameraFit,
    pub matched: usize,
    pub held_out: usize,
    pub before: f32,
    pub after: f32,
}

impl CameraFit {
    pub fn valid(&self) -> bool {
        (-1.5..=1.5).contains(&self.corner_ev)
            && self.chroma.is_none_or(|c| {
                (256..=8192).contains(&c.sigma) && (256..=100_000).contains(&c.edge)
            })
            && (0.01..=0.99).contains(&self.horizontal)
            && self.curve[0] == 0
            && self.curve.windows(2).all(|p| p[0] < p[1])
            && self
                .matrix
                .iter()
                .flatten()
                .all(|v| (-2.0..=2.0).contains(v))
            && self.radial.iter().all(|v| v.is_finite() && v.abs() < 0.5)
            && (0..=64).all(|i| {
                let t = i as f32 / 64.;
                let [a, b, c] = self.radial;
                let scale = 1. - (a + t * (b + t * c));
                let derivative = 1. - (a + t * (3. * b + 5. * c * t));
                (0.80..=1.05).contains(&scale)
                    && (scale <= 1. || t < self.horizontal.min(1. - self.horizontal) * 0.85)
                    && (0.56..=1.35).contains(&derivative)
            })
    }
    pub fn has_radial(&self) -> bool {
        self.radial != [0.; 3]
    }
    fn scale(&self, t: f32) -> f32 {
        let [a, b, c] = self.radial;
        1. - (a + t * (b + c * t))
    }
    pub(crate) fn map(&self, point: [f32; 2], swapped: bool, inverse: bool) -> [f32; 2] {
        if !self.geometry || !self.has_radial() {
            return point;
        }
        let [x, y] = point.map(|v| 2. * v - 1.);
        let wx = if swapped {
            1. - self.horizontal
        } else {
            self.horizontal
        };
        let t = x * x * wx + y * y * (1. - wx);
        let mut s = self.scale(t.min(1.));
        if !inverse {
            // Solve r_source = r_display * scale(r_display^2).
            // Use a bounded monotone solve for overlays. The per-pixel
            // inverse sampling path evaluates the polynomial directly.
            if t > 0. {
                let mut lo = 0.;
                let mut hi = 1.26;
                for _ in 0..23 {
                    let factor = (lo + hi) * 0.5;
                    if factor * self.scale((t * factor * factor).min(1.)) < 1. {
                        lo = factor;
                    } else {
                        hi = factor;
                    }
                }
                s = (lo + hi) * 0.5;
            }
        }
        [0.5 + x * s * 0.5, 0.5 + y * s * 0.5]
    }
    fn knot(&self, index: usize) -> f32 {
        self.curve.get(index).copied().unwrap_or(u16::MAX) as f32
    }
    fn scalar(&self, x: u16) -> f32 {
        let u = x as f32 * (32. / 65535.);
        let i = u as usize;
        self.knot(i) + (u - i as f32) * (self.knot(i + 1) - self.knot(i))
    }
    pub(crate) fn lut(&self) -> Vec<f32> {
        (0..=u16::MAX).map(|x| self.scalar(x)).collect()
    }
    pub(crate) fn color(&self, v: [f32; 3]) -> [u16; 3] {
        let mut rgb = self.matrix.map(|row| dot(row, v));
        if let Some(refinement) = &self.color_refinement
            && refinement.enabled
        {
            refinement.apply(v, &mut rgb);
        }
        rgb.map(|value| value.round().clamp(0., 65535.) as u16)
    }
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

// Small weighted least-squares systems for geometry and colour. Pivoting and
// double precision help on narrow fields of view and near-neutral samples.
struct System<const N: usize = 3> {
    matrix: [[f64; N]; N],
    rhs: [f64; N],
}
impl<const N: usize> Default for System<N> {
    fn default() -> Self {
        Self {
            matrix: [[0.; N]; N],
            rhs: [0.; N],
        }
    }
}
impl<const N: usize> System<N> {
    fn add(&mut self, x: [f32; N], y: f32, weight: f32) {
        for (i, row) in self.matrix.iter_mut().enumerate() {
            let w = f64::from(x[i]) * f64::from(weight);
            for j in 0..N {
                row[j] += w * f64::from(x[j]);
            }
            self.rhs[i] += w * f64::from(y);
        }
    }
    fn solve(mut self) -> Option<[f32; N]> {
        for i in 0..N {
            let pivot = (i..N)
                .max_by(|&a, &b| self.matrix[a][i].abs().total_cmp(&self.matrix[b][i].abs()))?;
            self.matrix.swap(i, pivot);
            self.rhs.swap(i, pivot);
            let d = self.matrix[i][i];
            if !d.is_finite() || d.abs() < 1e-9 {
                return None;
            }
            let row = self.matrix[i].map(|v| v / d);
            self.rhs[i] /= d;
            for (j, other) in self.matrix.iter_mut().enumerate() {
                if j == i {
                    continue;
                }
                let factor = other[i];
                for (v, a) in other.iter_mut().zip(row) {
                    *v -= factor * a;
                }
                self.rhs[j] -= factor * self.rhs[i];
            }
            self.matrix[i] = row;
        }
        Some(self.rhs.map(|v| v as f32))
    }
}

struct Plane {
    w: usize,
    h: usize,
    data: Vec<f32>,
}
impl Plane {
    fn half(w: usize, h: usize, read: impl Fn(usize) -> f32) -> Self {
        let data = (0..h / 2)
            .flat_map(|y| (0..w / 2).map(move |x| y * 2 * w + x * 2))
            .map(|i| 0.25 * (read(i) + read(i + 1) + read(i + w) + read(i + w + 1)))
            .collect();
        Self {
            w: w / 2,
            h: h / 2,
            data,
        }
    }
    fn at(&self, x: usize, y: usize) -> f32 {
        self.data[y * self.w + x]
    }
    fn sample(&self, x: f32, y: f32) -> f32 {
        let (ix, iy) = (x as usize, y as usize);
        let (fx, fy) = (x - ix as f32, y - iy as f32);
        let top = (1. - fx) * self.at(ix, iy) + fx * self.at(ix + 1, iy);
        let bot = (1. - fx) * self.at(ix, iy + 1) + fx * self.at(ix + 1, iy + 1);
        top + (bot - top) * fy
    }
}
trait CalibrationPixels: Sync {
    fn dimensions(&self) -> (u32, u32);
    fn pixel(&self, x: u32, y: u32) -> [u16; 3];
    fn green_plane(&self) -> Result<Plane>;
}

impl CalibrationPixels for Rgb16 {
    fn dimensions(&self) -> (u32, u32) {
        self.dimensions()
    }
    fn pixel(&self, x: u32, y: u32) -> [u16; 3] {
        self[(x, y)].0
    }
    fn green_plane(&self) -> Result<Plane> {
        let (w, h) = self.dimensions();
        let input = self.as_raw();
        Ok(Plane::half(w as usize, h as usize, |i| {
            input[3 * i + 1] as f32 / 65535.
        }))
    }
}

#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), all(windows, target_arch = "x86_64")))]
impl CalibrationPixels for render::CalibrationView<'_> {
    fn dimensions(&self) -> (u32, u32) {
        self.dimensions()
    }
    fn pixel(&self, x: u32, y: u32) -> [u16; 3] {
        self.pixel(x, y)
    }
    fn green_plane(&self) -> Result<Plane> {
        let (w, h) = self.dimensions();
        Ok(Plane {
            w: w as usize / 2,
            h: h as usize / 2,
            data: self.green_half()?,
        })
    }
}

#[derive(Clone, Copy)]
struct Shift {
    r: f32,
    t: f32,
    delta: f32,
    score: f32,
}
impl Shift {
    fn terms(&self) -> [f32; 3] {
        [self.r, self.r * self.t, self.r * self.t * self.t]
    }
}
type GradientSample = (f32, f32, f32, f32);

#[cfg(any(test, not(all(target_os = "macos", target_arch = "aarch64"))))]
fn correlation_reference(a: &Plane, patch: &[GradientSample], ox: f32, oy: f32, norm: f32) -> f32 {
    let mut p = 0.;
    let mut q = 0.;
    for &(u, v, gx, gy) in patch {
        let (i, j) = (u - ox, v - oy);
        let ax = a.sample(i + 1., j) - a.sample(i - 1., j);
        let ay = a.sample(i, j + 1.) - a.sample(i, j - 1.);
        p += gx * ax + gy * ay;
        q += ax * ax + ay * ay;
    }
    p / (norm * q + 1e-12).sqrt()
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn correlation_reuse(a: &Plane, patch: &[GradientSample], ox: f32, oy: f32, norm: f32) -> f32 {
    let mut p = 0.;
    let mut q = 0.;
    // The 11x11 patch grid is spaced by two pixels: the right/bottom
    // sample of a point is the left/top sample of the next point. Reuse
    // only bit-identical coordinates; adding one after the offset can
    // round differently from subtracting one after offsetting the next
    // coordinate, particularly near float exponent boundaries.
    let mut previous_bottom = [(0u32, 0u32, 0f32); 11];
    debug_assert_eq!(patch.len(), 121);
    for (row, samples) in patch.as_chunks::<11>().0.iter().enumerate() {
        let mut previous_right = (0u32, 0u32, 0f32);
        for (col, &(u, v, gx, gy)) in samples.iter().enumerate() {
            let (i, j) = (u - ox, v - oy);
            let (left_x, right_x, top_y, bottom_y) = (i - 1., i + 1., j - 1., j + 1.);
            let right = a.sample(right_x, j);
            let left = if col > 0
                && (previous_right.0, previous_right.1) == (left_x.to_bits(), j.to_bits())
            {
                previous_right.2
            } else {
                a.sample(left_x, j)
            };
            previous_right = (right_x.to_bits(), j.to_bits(), right);
            let bottom = a.sample(i, bottom_y);
            let previous = previous_bottom[col];
            let top = if row > 0 && (previous.0, previous.1) == (i.to_bits(), top_y.to_bits()) {
                previous.2
            } else {
                a.sample(i, top_y)
            };
            previous_bottom[col] = (i.to_bits(), bottom_y.to_bits(), bottom);
            let ax = right - left;
            let ay = bottom - top;
            p += gx * ax + gy * ay;
            q += ax * ax + ay * ay;
        }
    }
    p / (norm * q + 1e-12).sqrt()
}

#[cfg(all(test, target_os = "macos", target_arch = "aarch64"))]
#[test]
fn correlation_reuse_preserves_every_score_bit_at_fractional_boundaries() {
    let (w, h) = (2080, 128);
    let plane = Plane {
        w,
        h,
        data: (0..w * h)
            .map(|i| ((i as u32).wrapping_mul(2654435761) % 65537) as f32 / 65537.)
            .collect(),
    };
    for x in [32, 64, 128, 256, 512, 1024, 2048] {
        let mut patch = Vec::new();
        let mut norm = 0.;
        for v in (40..=60).step_by(2) {
            for u in (x - 10..=x + 10).step_by(2) {
                let gx = plane.at(u + 1, v) - plane.at(u - 1, v);
                let gy = plane.at(u, v + 1) - plane.at(u, v - 1);
                norm += gx * gx + gy * gy;
                patch.push((u as f32, v as f32, gx, gy));
            }
        }
        for n in -100..=100 {
            let ox = n as f32 * 0.0811;
            let oy = n as f32 * 0.02713;
            let expected = correlation_reference(&plane, &patch, ox, oy, norm).to_bits();
            let actual = correlation_reuse(&plane, &patch, ox, oy, norm).to_bits();
            assert_eq!(expected, actual, "at x={x} ox={ox} oy={oy}");
        }
    }
}

fn shift(a: &Plane, b: &Plane, x: usize, y: usize) -> Option<Shift> {
    let dx = x as f32 - (a.w - 1) as f32 * 0.5;
    let dy = y as f32 - (a.h - 1) as f32 * 0.5;
    let r = dx.hypot(dy);
    let t = 4. * r * r / (a.w * a.w + a.h * a.h) as f32;
    if t < 0.018 {
        return None;
    }
    let mut patch = Vec::with_capacity(121);
    let mut norm = 0.;
    for v in (y - 10..=y + 10).step_by(2) {
        for u in (x - 10..=x + 10).step_by(2) {
            let gx = b.at(u + 1, v) - b.at(u - 1, v);
            let gy = b.at(u, v + 1) - b.at(u, v - 1);
            norm += gx * gx + gy * gy;
            patch.push((u as f32, v as f32, gx, gy));
        }
    }
    if norm < 0.008 {
        return None;
    }
    let score = |s: f32| {
        let (ox, oy) = (dx * s / r, dy * s / r);
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            correlation_reuse(a, &patch, ox, oy, norm)
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        {
            correlation_reference(a, &patch, ox, oy, norm)
        }
    };
    let limit = (r * 0.185).ceil().min(300.) as i32;
    let mut best = 0.;
    let mut delta = 0.;
    for i in -3..=limit {
        let s = score(i as f32);
        if s > best {
            best = s;
            delta = i as f32;
        }
    }
    if best < 0.58 || delta >= limit as f32 {
        return None;
    }
    let (left, right) = (score(delta - 0.6), score(delta + 0.6));
    let bend = 2. * best - left - right;
    if bend > 0.001 {
        delta += (0.3 * (right - left) / bend).clamp(-0.55, 0.55);
    }
    Some(Shift {
        r,
        t,
        delta,
        score: best,
    })
}
fn estimate_warp(a: &Plane, b: &Plane) -> ([f32; 3], usize) {
    let point = |index: usize| {
        let (i, j) = (index % 25, index / 25);
        let x = 18 + (a.w - 37) * i / 24;
        let y = 18 + (a.h - 37) * j / 16;
        shift(a, b, x, y)
    };
    // 425 independent correlation searches dominate the fitter. Preserve the
    // original order for the robust polynomial (including float accumulation).
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    let pts = {
        use rayon::prelude::*;
        (0..17 * 25)
            .into_par_iter()
            .map(point)
            .collect::<Vec<_>>()
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
    };
    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    let pts: Vec<_> = (0..17 * 25).filter_map(point).collect();
    let n = pts.len();
    if n < 25
        || pts.iter().filter(|p| p.t > 0.45).count() < 6
        || pts.iter().filter(|p| p.t < 0.25).count() < 5
    {
        return ([0.; 3], n);
    }
    let mut poly = [0.; 3];
    for k in 0..6 {
        let mut ls = System::default();
        for p in &pts {
            let err = (dot(poly, p.terms()) - p.delta).abs();
            let weight = if k == 0 {
                1.
            } else {
                (0.45 / err.max(0.45)).powi(2)
            };
            ls.add(p.terms(), p.delta, weight * p.score.powi(4));
        }
        poly = ls.solve().unwrap_or_default();
    }
    let agreed = pts
        .iter()
        .filter(|p| (dot(p.terms(), poly) - p.delta).abs() < 0.8)
        .count();
    let improvement = pts
        .iter()
        .map(|p| p.delta.abs().min(8.) - (dot(p.terms(), poly) - p.delta).abs().min(8.))
        .sum::<f32>()
        / n as f32;
    if agreed * 3 < n * 2 || improvement < 0.3 {
        ([0.; 3], n)
    } else {
        (poly, n)
    }
}

// Small area means suppress JPEG ringing, noise and residual subpixel shifts.
type Pair = ([u16; 3], [u16; 3], f32);
type PatchSets = (Vec<Pair>, Vec<Pair>, Vec<Pair>, Vec<Pair>);
fn patches(a: &impl CalibrationPixels, b: &RgbImage, fit: &CameraFit) -> PatchSets {
    let (w, h) = a.dimensions();
    let step = (w.max(h) / 340).max(6) as usize;
    let row = |y: u32, (train, tune, check, test): &mut PatchSets| {
        for x in (4..w - 4).step_by(step) {
            let mapped = fit.map(
                [x as f32 / (w - 1) as f32, y as f32 / (h - 1) as f32],
                false,
                true,
            );
            let u = ((mapped[0] * (w - 1) as f32).round() as u32).clamp(2, w - 3);
            let v = ((mapped[1] * (h - 1) as f32).round() as u32).clamp(2, h - 3);
            let mut source = [0u32; 3];
            let mut target = [0u32; 3];
            for j in 0..5 {
                for i in 0..5 {
                    let p = a.pixel(u + i - 2, v + j - 2);
                    let q = b[(x + i - 2, y + j - 2)];
                    for c in 0..3 {
                        source[c] += p[c] as u32;
                        target[c] += 257 * q[c] as u32;
                    }
                }
            }
            let pair = (
                source.map(|v| (v / 25) as u16),
                target.map(|v| (v / 25) as u16),
                ((2. * u as f32 - (w - 1) as f32).powi(2)
                    + (2. * v as f32 - (h - 1) as f32).powi(2))
                    / (((w - 1) as f32).powi(2) + ((h - 1) as f32).powi(2)),
            );
            // Reserve whole spatial tiles rather than scattered neighbouring pixels.
            // Split internal validation (`check`) spatially across the whole frame too
            // instead of chopping off the bottom 20% strip (sky vs foreground bias).
            match (x / 117 + 3 * (y / 117)) % 5 {
                0 => test.push(pair),
                1 => {
                    check.push(pair);
                    train.push(pair);
                }
                _ => {
                    tune.push(pair);
                    train.push(pair);
                }
            }
        }
    };
    // Measurement points are independent, but fitting sums depend on their
    // original row-major order. Collect indexed row results then concatenate
    // in that same order. Native Windows/shared scalar allocation is unchanged.
    let mut result = PatchSets::default();
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        use rayon::prelude::*;
        let ys: Vec<_> = (4..h - 4).step_by(step).collect();
        let rows: Vec<_> = ys
            .into_par_iter()
            .map(|y| {
                let mut chunk = PatchSets::default();
                row(y, &mut chunk);
                chunk
            })
            .collect();
        for (mut a, mut b, mut c, mut d) in rows {
            result.0.append(&mut a);
            result.1.append(&mut b);
            result.2.append(&mut c);
            result.3.append(&mut d);
        }
    }
    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    for y in (4..h - 4).step_by(step) {
        row(y, &mut result);
    }
    result
}
// Compare sensor brightness at equal preview levels. This factors out
// the unknown global camera tone curve before estimating radial falloff.
fn corner_gain(pairs: &[Pair]) -> f32 {
    let linear = render::linear_table();
    let mut bins = vec![Vec::new(); 256];
    for (src, dst, t) in pairs {
        let k = usize::from(dst[1] >> 8);
        if (24..224).contains(&k) && (1700..62000).contains(&src[1]) {
            bins[k].push((*t, linear[src[1] as usize].log2()));
        }
    }
    let mut slope = 0f32;
    for clip in [2., 0.35, 0.16, 0.08] {
        let (mut cross, mut spread) = (0., 0.);
        for bin in bins.iter().filter(|bin| bin.len() >= 30) {
            let n = bin.len() as f32;
            let center = bin.iter().map(|(t, v)| v + t * slope).sum::<f32>() / n;
            let (mut total, mut st, mut sv, mut stv, mut stt) = (0., 0., 0., 0., 0.);
            for &(t, v) in bin {
                let weight = clip / (v + t * slope - center).abs().max(clip);
                total += weight;
                st += t * weight;
                sv += v * weight;
                stv += t * v * weight;
                stt += t * t * weight;
            }
            cross += stv - st * sv / total;
            spread += stt - st * st / total;
        }
        if spread < 20. {
            return 0.;
        }
        slope = -cross / spread;
    }
    if (0.06..=1.5).contains(&slope.abs()) {
        slope
    } else {
        0.
    }
}
fn adjusted(p: [u16; 3], t: f32, ev: f32) -> [u16; 3] {
    if ev == 0. {
        return p;
    }
    let gain = (t * ev).exp2();
    let table = render::linear_table();
    p.map(|v| render::srgb(table[v as usize] * gain))
}
fn fit_tone(pairs: &[Pair], mut model: CameraFit, ev: f32) -> CameraFit {
    let samples: Vec<_> = pairs
        .iter()
        .map(|&(x, y, t)| (adjusted(x, t, ev), y, t))
        .collect();
    model.corner_ev = ev;
    model.curve = fit_curve(&samples);
    model.matrix = fit_color(&samples, &model, IDENTITY);
    model
}

/// Smooth perceptual sample weight emphasizing regions where CIEDE2000 and
/// human vision are most sensitive per sRGB code unit: dark shadows, near-neutral
/// grays, and skin tones.
#[inline]
pub(super) fn perceptual_weight(target: [u16; 3]) -> f32 {
    let [r, g, b] = target.map(|v| f32::from(v) * (1. / 65535.));
    let yv = 0.299 * r + 0.587 * g + 0.114 * b;
    let cb = 0.5 - 0.168736 * r - 0.331264 * g + 0.5 * b;
    let cr = 0.5 + 0.5 * r - 0.418688 * g - 0.081312 * b;
    let shadow = (1. - yv * 2.5).clamp(0., 1.);
    let chroma = r.max(g).max(b) - r.min(g).min(b);
    let neutral = (1. - chroma * 5.0).clamp(0., 1.);
    let smooth = |e0: f32, e1: f32, x: f32| {
        let t = ((x - e0) / (e1 - e0)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let skin = smooth(0.08, 0.18, yv)
        * (1. - smooth(0.82, 0.94, yv))
        * smooth(0.0, 0.05, r - g)
        * smooth(0.28, 0.38, cb)
        * (1. - smooth(0.50, 0.60, cb))
        * smooth(0.49, 0.55, cr)
        * (1. - smooth(0.64, 0.72, cr));
    1.0 + 0.28 * shadow * shadow + 0.18 * neutral + 0.45 * skin
}

/// True when a channel prediction has already saturated past a clipped preview
/// highlight (`>= 254/255`) or crushed pure black (`0`), so clamping to
/// `[0, 65535]` produces negligible actual error.
#[inline]
pub(super) fn is_censored_match(target: u16, predicted: f32) -> bool {
    (target >= 65278 && predicted >= f32::from(target)) || (target == 0 && predicted <= 0.)
}

// A channel median treats a colour shift as a change in brightness. Refine the
// curve against all three *output* channels after matrix mixing. Keep the old
// model as a prior in underexposed / clipped regions without measurements.
fn refine_tone(pairs: &[Pair], mut model: CameraFit) -> CameraFit {
    let samples: Vec<_> = pairs
        .iter()
        .map(|&(x, y, t)| (adjusted(x, t, model.corner_ev), y, t))
        .collect();
    let prior = model.curve;
    for clip in [1800., 900., 600., 450.] {
        let mut equations = [[0f64; 32]; 31];
        let mut total_w = 0f64;
        // The black and white endpoints are fixed. Each input contributes
        // to at most two neighbouring knots, even after colour mixing.
        for &(p, q, _) in &samples {
            let p_weight = perceptual_weight(q);
            total_w += f64::from(p_weight);
            let x = p.map(|v| model.scalar(v));
            let basis = p.map(|v| {
                let u = f32::from(v) * (32. / 65535.);
                let i = u as usize;
                let frac = u - i as f32;
                [(i, 1. - frac), (i + 1, frac)]
            });
            for (row, target) in model.matrix.iter().zip(q) {
                let predicted = dot(*row, x);
                if is_censored_match(target, predicted) {
                    continue;
                }
                let error = f32::from(target) - predicted;
                let weight = f64::from(p_weight * (clip / error.abs().max(clip)));
                let mut terms = [(0usize, 0f64); 6];
                let mut n = 0;
                for (channel, gain) in basis.iter().zip(row) {
                    for &(k, b) in channel {
                        if (1..32).contains(&k) {
                            terms[n] = (k - 1, f64::from(b * gain));
                            n += 1;
                        }
                    }
                }
                for &(i, a) in &terms[..n] {
                    for &(j, b) in &terms[..n] {
                        equations[i][j] += weight * a * b;
                    }
                    equations[i][31] += weight * a * f64::from(error);
                }
            }
        }
        let strength = total_w * 0.0002;
        for i in 0..31 {
            equations[i][i] += strength;
            equations[i][31] +=
                strength * (f64::from(prior[i + 1]) - f64::from(model.curve[i + 1]));
            let bend = model.knot(i) - 2. * model.knot(i + 1) + model.knot(i + 2);
            let stencil = [(i, 1.), (i + 1, -2.), (i + 2, 1.)];
            for (k, a) in stencil {
                if !(1..32).contains(&k) {
                    continue;
                }
                let w = 4. * strength * a;
                equations[k - 1][31] -= w * f64::from(bend);
                for (j, b) in stencil {
                    if (1..32).contains(&j) {
                        equations[k - 1][j - 1] += w * b;
                    }
                }
            }
        }
        // The ridge term above makes this system positive definite.
        for i in 0..31 {
            let pivot = equations[i];
            for row in &mut equations[i + 1..] {
                let gain = row[i] / pivot[i];
                for j in i..32 {
                    row[j] -= gain * pivot[j];
                }
            }
        }
        let mut delta = [0f64; 31];
        for i in (0..31).rev() {
            let mut d = equations[i][31];
            for j in i + 1..31 {
                d -= equations[i][j] * delta[j];
            }
            delta[i] = d / equations[i][i];
        }
        for i in 1..32 {
            let y = f64::from(model.curve[i]) + delta[i - 1];
            model.curve[i] =
                (y.round() as u16).clamp(model.curve[i - 1] + 64, 65535 - 64 * (32 - i) as u16);
        }
        model.matrix = fit_color(&samples, &model, IDENTITY);
    }
    model
}
fn residual(fit: &CameraFit, samples: &[Pair]) -> f64 {
    let mut error = 0.;
    for &(x, y, t) in samples {
        let predicted = fit.color(adjusted(x, t, fit.corner_ev).map(|v| fit.scalar(v)));
        for c in 0..3 {
            error += f64::from(y[c].abs_diff(predicted[c]));
        }
    }
    error
}

// Compare high-frequency colour variation in flat, aligned patches. The
// preview measures the noise floor only. Neither pixels nor masks are stored.
fn chroma_noise(a: &impl CalibrationPixels, b: &RgbImage, fit: &CameraFit) -> Option<ChromaNoise> {
    let (w, h) = a.dimensions();
    let mut raw = Vec::new();
    let mut preview = Vec::new();
    let lut = fit.lut();
    let step = (w.max(h) / 180).max(7) as usize;
    let measure = |u: u32, v: u32, read: &dyn Fn(u32, u32) -> [u16; 3]| {
        let mut peak = 0.;
        let mut low = f32::MAX;
        let mut sum = [0.; 2];
        for (x, y, weight) in [
            (u, v, 1.),
            (u - 2, v, -0.25),
            (u + 2, v, -0.25),
            (u, v - 2, -0.25),
            (u, v + 2, -0.25),
        ] {
            let [r, g, b] = read(x, y).map(f32::from);
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            low = low.min(luma);
            peak = f32::max(peak, luma);
            sum[0] += (r - g) * weight;
            sum[1] += (b - g) * weight;
        }
        (peak - low < 4096. && low > 2048. && peak < 61500.).then_some(f32::hypot(sum[0], sum[1]))
    };
    for y in (4..h - 4).step_by(step) {
        for x in (4..w - 4).step_by(step) {
            if (x / 117 + 3 * (y / 117)) % 5 == 0 {
                continue;
            }
            let Some(target) = measure(x, y, &|i, j| b[(i, j)].0.map(|v| u16::from(v) * 257))
            else {
                continue;
            };
            let [x, y] = fit.map(
                [x as f32 / (w - 1) as f32, y as f32 / (h - 1) as f32],
                false,
                true,
            );
            let u = (x * (w - 1) as f32).round() as u32;
            let v = (y * (h - 1) as f32).round() as u32;
            if u < 2 || v < 2 || u >= w - 2 || v >= h - 2 {
                continue;
            }
            let t = (2. * x - 1.).powi(2) * fit.horizontal
                + (2. * y - 1.).powi(2) * (1. - fit.horizontal);
            if let Some(value) = measure(u, v, &|i, j| {
                let rgb = adjusted(a.pixel(i, j), t, fit.corner_ev);
                fit.color(rgb.map(|n| lut[usize::from(n)]))
            }) {
                raw.push(value);
                preview.push(target);
            }
        }
    }
    let mid = raw.len() / 2;
    if mid < 256 {
        return None;
    }
    let source = *raw.select_nth_unstable_by(mid, f32::total_cmp).1;
    let target = *preview.select_nth_unstable_by(mid, f32::total_cmp).1;
    // For two equally noisy components the median magnitude of the
    // centre-minus-neighbour-mean residual is ~sqrt(2 ln 2 * 1.25) sigma.
    let sigma = (source * source - target * target).max(0.).sqrt() / 1.32;
    (target < 0.75 * source && (256.0..=8192.).contains(&sigma)).then_some(ChromaNoise {
        sigma: sigma.round() as u16,
        edge: w.max(h),
        enabled: true,
    })
}

fn fit_curve(pairs: &[Pair]) -> [u16; 32] {
    let mut bins = vec![Vec::new(); 257];
    for &(p, q, _) in pairs {
        for c in 0..3 {
            let bin = (usize::from(p[c]) + 128) / 256;
            bins[bin].push(q[c]);
        }
    }
    // Gather medians near each knot; interpolate through gaps in scene coverage.
    let mut knots = vec![(0usize, 0f32)];
    for i in 1..32 {
        let mut y = 0.;
        let mut weight = 0.;
        for j in 0..9 {
            let v = &mut bins[i * 8 + j - 4];
            let n = v.len();
            if n < 7 {
                continue;
            }
            let w = (5. - (j as f32 - 4.).abs()) * (n.min(100) as f32).sqrt();
            let median = *v.select_nth_unstable(n / 2).1;
            y += w * f32::from(median);
            weight += w;
        }
        if weight >= 30. {
            knots.push((i, y / weight));
        }
    }
    knots.push((32, 65535.));
    let mut curve = [0.; 33];
    for window in knots.windows(2) {
        let [(l, x), (r, y)] = [window[0], window[1]];
        for (i, v) in curve.iter_mut().enumerate().take(r + 1).skip(l) {
            *v = x + (y - x) * (i - l) as f32 / (r - l) as f32;
        }
    }
    let mut result = [0u16; 32];
    for i in 1..32 {
        let value = (curve[i - 1] + 2. * curve[i] + curve[i + 1]) * 0.25;
        result[i] = (value.round() as u16).clamp(result[i - 1] + 64, 65535 - 64 * (32 - i) as u16);
    }
    result
}
const IDENTITY: [[f32; 3]; 3] = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
fn fit_color(pairs: &[Pair], fit: &CameraFit, initial: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    let mut mat = initial;
    for _ in 0..3 {
        let mut ls: [System; 3] = Default::default();
        let mut total_w = 0.0f32;
        for (p, q, _) in pairs {
            let p_weight = perceptual_weight(*q);
            total_w += p_weight;
            let x = p.map(|v| fit.scalar(v) / 65535.);
            for c in 0..3 {
                let pred = dot(mat[c], x);
                if is_censored_match(q[c], pred * 65535.) {
                    continue;
                }
                let y = q[c] as f32 / 65535.;
                let err = (pred - y).abs();
                ls[c].add(x, y, p_weight * (0.025 / err.max(0.025)));
            }
        }
        for (c, mut system) in ls.into_iter().enumerate() {
            // Penalize large hue shifts when only a few colours are observable.
            for axis in IDENTITY {
                system.add(axis, axis[c], total_w * 0.0007);
            }
            system.add([1.; 3], 1., total_w * 0.001);
            mat[c] = system.solve().unwrap_or(IDENTITY[c]);
        }
    }
    mat
}

// Smooth skies, defocused bokeh, and low-texture scenes do not contain
// enough distinctive edges to infer a lens map. Allow a color-only estimate
// only if the corresponding raw/preview patch *luminance* is strongly
// correlated, has useful tonal spread, and the independent spatial test
// tiles later confirm a substantial benefit. Never infer geometry or
// shading from unconfirmed features.
fn aligned_tone_evidence(pairs: &[Pair]) -> bool {
    if pairs.len() < 180 {
        return false;
    }
    let y = |p: [u16; 3]| -> f64 {
        0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2])
    };
    let mut sa = 0.;
    let mut sb = 0.;
    let mut aa = 0.;
    let mut bb = 0.;
    let mut ab = 0.;
    for &(a, b, _) in pairs {
        let a = y(a);
        let b = y(b);
        sa += a;
        sb += b;
        aa += a * a;
        bb += b * b;
        ab += a * b;
    }
    let n = pairs.len() as f64;
    let va = (aa / n - (sa / n).powi(2)).max(0.);
    let vb = (bb / n - (sb / n).powi(2)).max(0.);
    let correlation = (ab / n - (sa / n) * (sb / n)) / (va * vb).sqrt();
    va.sqrt() >= 500. && vb.sqrt() >= 500. && correlation.is_finite() && correlation >= 0.97
}

fn measure(a: &impl CalibrationPixels, b: &RgbImage) -> Result<Measurement> {
    let (w, h) = a.dimensions();
    if b.dimensions() != (w, h) || w.min(h) < 256 || w.max(h) > w.min(h) * 6 {
        return Err("嵌入预览与显影尺寸或方向不匹配".into());
    }
    let preview_plane = || {
        Plane::half(w as usize, h as usize, |i| {
            b.as_raw()[3 * i + 1] as f32 / 255.
        })
    };
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    let (source_plane, target_plane) = rayon::join(|| a.green_plane(), preview_plane);
    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    let (source_plane, target_plane) = (a.green_plane(), preview_plane());
    let (radial, matched) = estimate_warp(&source_plane?, &target_plane);
    drop(target_plane);
    let color_only = matched < 12;
    let radial = if color_only { [0.; 3] } else { radial };
    let mut fit = CameraFit {
        corner_ev: 0.,
        vivid_from_portrait: None,
        color_refinement: None,
        chroma: None,
        tone: true,
        geometry: radial != [0.; 3],
        curve: std::array::from_fn(|i| (i * 2048) as u16),
        matrix: IDENTITY,
        radial,
        horizontal: (w as f32).powi(2) / ((w as f32).powi(2) + (h as f32).powi(2)),
    };
    if !fit.valid() {
        fit.radial = [0.; 3];
        fit.geometry = false;
    }
    let (train, tune, check, test) = patches(a, b, &fit);
    if train.len() < 900 || tune.len() < 450 || check.len() < 150 || test.len() < 180 {
        return Err("样本不足".into());
    }
    if color_only && !(aligned_tone_evidence(&train) && aligned_tone_evidence(&test)) {
        return Err("纹理不足，且无可靠同位置色调对应关系".into());
    }
    let ev = if color_only { 0. } else { corner_gain(&train) };
    let use_ev = if ev != 0. {
        let simple = fit_tone(&tune, fit, 0.);
        let corrected = fit_tone(&tune, fit, ev);
        corrected.valid() && residual(&corrected, &check) < 0.96 * residual(&simple, &check)
    } else {
        false
    };
    let gain = if use_ev { ev } else { 0. };
    // Model selection uses only the training portion, never the reserved tiles.
    let initial = fit_tone(&tune, fit, gain);
    let candidate = refine_tone(&tune, initial);
    fit = fit_tone(&train, fit, gain);
    let mut selected = initial;
    if candidate.valid() && residual(&candidate, &check) < 0.995 * residual(&initial, &check) {
        let refined = refine_tone(&train, fit);
        if refined.valid() {
            selected = candidate;
            fit = refined;
        }
    }
    if let Some(ridge) = color::select_regularization(selected, &tune, &check) {
        fit.color_refinement = color::estimate_with_ridge(&fit, &train, ridge);
    }
    if !fit.valid() {
        return Err("颜色或几何估计超出范围".into());
    }
    let mut before = 0f64;
    let after = residual(&fit, &test);
    for &(x, y, _) in &test {
        for c in 0..3 {
            before += f64::from(y[c].abs_diff(x[c]));
        }
    }
    let divisor = (test.len() * 3) as f64;
    let (max_relative, max_absolute) = if color_only {
        (0.6, 1800.)
    } else {
        (0.95, 5000.)
    };
    if after >= max_relative * before || after / divisor > max_absolute {
        if !fit.geometry {
            return Err("保留区域未显示可靠改善，未更改配方".into());
        }
        fit.tone = false;
        fit.corner_ev = 0.;
        fit.curve = std::array::from_fn(|i| (i * 2048) as u16);
        fit.matrix = IDENTITY;
        fit.color_refinement = None;
    } else if !color_only {
        fit.chroma = chroma_noise(a, b, &fit);
    }
    Ok(Measurement {
        fit,
        matched,
        held_out: test.len(),
        before: (before / divisor) as f32,
        after: (after / divisor) as f32,
    })
}

pub fn estimate(path: &Path) -> Result<Measurement> {
    estimate_with_preview(path, None).map(|(measurement, _)| measurement)
}

pub(crate) struct CalibrationPreview {
    pub rgb: render::LinearRgb,
    pub info: String,
    pub dimensions: [u32; 2],
}

/// On a cold camera-fit request the full linear frame already exists.
/// Preserve only the requested sparse samples before releasing that full frame.
pub(crate) fn estimate_with_preview(
    path: &Path,
    edge: Option<u32>,
) -> Result<(Measurement, Option<CalibrationPreview>)> {
    if !decode::is_raw(path) {
        return Err("需要 NEF 或 NRW".into());
    }
    let (raw, raw_bits) = decode::sensor_with_bits(path)?;
    let info = edge.map(|_| {
        let bits = raw_bits.map(|v| format!("{v} bit")).unwrap_or_default();
        format!(
            "{}   {} × {}   {bits}",
            raw.clean_model, raw.width, raw.height
        )
    });
    let (linear, dimensions) = render::develop_owned(raw, None)?;
    #[cfg(any(all(target_os = "macos", target_arch = "aarch64"), all(windows, target_arch = "x86_64")))]
    let measurement = {
        let view = linear.calibration_view()?;
        let b = decode::preview(path)?.into_rgb8();
        measure(&view, &b)?
    };
    #[cfg(not(any(all(target_os = "macos", target_arch = "aarch64"), all(windows, target_arch = "x86_64"))))]
    let a = linear.render(0.)?;
    // If this optional additional allocation fails, the calibration itself can
    // still succeed. The caller will use the prior sparse preparation fallback.
    let preview = if let Some((n, info)) = edge.zip(info) {
        linear
            .into_sampled_preview(n)
            .ok()
            .map(|rgb| CalibrationPreview {
                rgb,
                info,
                dimensions,
            })
    } else {
        drop(linear);
        None
    };
    #[cfg(not(any(all(target_os = "macos", target_arch = "aarch64"), all(windows, target_arch = "x86_64"))))]
    let measurement = {
        let b = decode::preview(path)?.into_rgb8();
        measure(&a, &b)?
    };
    let mut measurement = measurement;
    if measurement.fit.tone
        && let Ok(source) = crate::photo::read(path)
        && source.model == "NIKON Z 30"
        && source
            .nikon
            .picture_control
            .is_some_and(|pc| pc.low_contrast_portrait())
    {
        measurement.fit.vivid_from_portrait = Some(true);
    }
    Ok((measurement, preview))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Edits;

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    #[ignore = "requires user-owned NEF; compares identical calibration both paths"]
    fn fused_calibration_real_measurement_matches_reference() -> Result<()> {
        let path =
            std::path::PathBuf::from(std::env::var_os("NEFKON_BENCH_NEF").ok_or("missing NEF")?);
        let (raw, _) = decode::sensor_with_bits(&path)?;
        let (linear, _) = render::develop_owned(raw, None)?;
        let preview = decode::preview(&path)?.into_rgb8();
        let now = std::time::Instant::now();
        let reference = linear.render(0.)?;
        let original = measure(&reference, &preview)?;
        let old = now.elapsed();
        drop(reference);
        let now = std::time::Instant::now();
        let new = measure(&linear.calibration_view()?, &preview)?;
        let elapsed = now.elapsed();
        assert_eq!(original.fit, new.fit);
        assert_eq!(original.matched, new.matched);
        assert_eq!(original.held_out, new.held_out);
        assert_eq!(original.before.to_bits(), new.before.to_bits());
        assert_eq!(original.after.to_bits(), new.after.to_bits());
        eprintln!(
            "calibration source={} reference_ms={:.3} fused_ms={:.3} fit_equal=true",
            path.display(),
            old.as_secs_f64() * 1000.,
            elapsed.as_secs_f64() * 1000.
        );
        Ok(())
    }


    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    #[ignore = "requires local RAW; compare actual Windows calibration CPU/RSS via separate processes"]
    fn windows_calibration_probe() -> Result<()> {
        let path = std::path::PathBuf::from(std::env::var_os("NEFKON_BENCH_NEF").ok_or("missing NEF")?);
        let mode=std::env::var("NEFKON_CALIB_PROBE").unwrap_or_else(|_| "both".into());
        let (raw, _) = decode::sensor_with_bits(&path)?;
        let (linear, _) = render::develop_owned(raw, None)?;
        let preview=decode::preview(&path)?.into_rgb8();
        let reference=||->Result<Measurement> {
            let now=std::time::Instant::now();
            let reference=linear.render(0.)?;
            let m=measure(&reference,&preview)?;
            eprintln!("WINDOWS_CALIB mode=old elapsed_ms={:.3} matched={} holdout={} before={} after={}",now.elapsed().as_secs_f64()*1000.,m.matched,m.held_out,m.before.to_bits(),m.after.to_bits());
            Ok(m)
        };
        let fused=||->Result<Measurement> {
            let now=std::time::Instant::now();
            let m=measure(&linear.calibration_view()?,&preview)?;
            eprintln!("WINDOWS_CALIB mode=new elapsed_ms={:.3} matched={} holdout={} before={} after={}",now.elapsed().as_secs_f64()*1000.,m.matched,m.held_out,m.before.to_bits(),m.after.to_bits());
            Ok(m)
        };
        if mode=="old" { reference()?; } else if mode=="new" { fused()?; } else {
            for i in 0..3 {
                let (a,b)=if i%2==0 {(reference()?,fused()?)} else {let b=fused()?;(reference()?,b)};
                assert_eq!(a.fit,b.fit);
                assert_eq!((a.matched,a.held_out,a.before.to_bits(),a.after.to_bits()),(b.matched,b.held_out,b.before.to_bits(),b.after.to_bits()));
            }
        }
        Ok(())
    }

    pub(super) fn model() -> CameraFit {
        CameraFit {
            tone: true,
            geometry: true,
            curve: std::array::from_fn(|i| (i * 2048) as u16),
            matrix: IDENTITY,
            radial: [-0.001, 0.026, -0.017],
            horizontal: 0.7,
            corner_ev: 0.8,
            vivid_from_portrait: None,
            color_refinement: None,
            chroma: None,
        }
    }
    #[test]
    fn vivid_compensation_is_opt_in_by_fit_and_scoped_to_its_style() {
        let input = Rgb16::from_fn(32, 16, |x, y| {
            image::Rgb([(2000 * x) as u16, (4000 * y) as u16, 24500])
        });
        let render = |edits: Edits, setting| {
            let mut edits = edits;
            edits.camera_fit.as_mut().unwrap().vivid_from_portrait = setting;
            let source = image::DynamicImage::ImageRgb16(input.clone());
            render::adjust_rgb(source, &edits).unwrap().into_rgb16()
        };
        let fit = CameraFit {
            geometry: false,
            corner_ev: 0.,
            ..model()
        };
        let base = Edits {
            camera_fit: Some(fit),
            style: 2,
            ..Default::default()
        };
        let legacy = render(base, None);
        let vivid = render(base, Some(true));
        assert_eq!(legacy, render(base, Some(false)));
        assert_ne!(legacy, vivid);
        for other in [
            Edits { style: 0, ..base },
            Edits { style: 1, ..base },
            Edits { style: 3, ..base },
            Edits {
                disabled_groups: 1,
                ..base
            },
            Edits {
                bypass: true,
                ..base
            },
            Edits {
                camera_fit: Some(CameraFit { tone: false, ..fit }),
                ..base
            },
        ] {
            assert_eq!(render(other, Some(true)), render(other, None));
        }
        assert_ne!(
            render(
                Edits {
                    contrast: 0.5,
                    ..base
                },
                Some(true)
            ),
            vivid
        );
        let legacy_text = toml::to_string(&fit).unwrap();
        assert!(!legacy_text.contains("vivid_from_portrait"));
        assert_eq!(toml::from_str::<CameraFit>(&legacy_text).unwrap(), fit);
    }
    #[test]
    fn radial_inverse_survives_turns_and_manual_geometry() {
        let fit = model();
        assert!(fit.valid());
        for turns in 0..4 {
            let edit = Edits {
                camera_fit: Some(fit),
                turns,
                distortion: 0.08,
                perspective: [0.05, -0.06],
                ..Default::default()
            };
            for x in 1..10 {
                for y in 1..10 {
                    let p = [x as f32 / 10., y as f32 / 10.];
                    let target = crate::photo::manual_geometry(p, &edit, false);
                    let back = crate::photo::manual_geometry(target, &edit, true);
                    for i in 0..2 {
                        assert!((p[i] - back[i]).abs() < 0.000004);
                    }
                }
            }
        }
    }
    #[test]
    fn wide_distortion_stays_monotonic_and_maps_the_visible_rectangle() {
        let fit = CameraFit {
            radial: [0.001, 0.27, -0.10],
            horizontal: 0.64,
            ..model()
        };
        assert!(fit.valid());
        for swap in [true, false] {
            for i in 0..=100 {
                let y = i as f32 / 100.;
                let mut prev = -1.;
                for j in 0..=100 {
                    let x = j as f32 / 100.;
                    let p = fit.map([x, y], swap, true);
                    assert!(p[0] > prev && p.iter().all(|v| (0.0..=1.).contains(v)));
                    prev = p[0];
                    let out = fit.map(p, swap, false);
                    assert!((out[0] - x).abs() < 1e-6 && (out[1] - y).abs() < 1e-6);
                }
            }
        }
    }
    #[test]
    fn independent_recipe_restores_fit_and_rejects_corruption() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("sample.NEF");
        let edit = Edits {
            camera_fit: Some(model()),
            ..Default::default()
        };
        crate::recipe::save(&p, &Default::default(), edit).unwrap();
        assert_eq!(crate::recipe::load(&p).unwrap().1, Some(edit));
        assert!(
            Edits {
                bypass: true,
                ..edit
            }
            .effective()
            .camera_fit
            .is_none()
        );
        for fit in [
            CameraFit {
                corner_ev: f32::NAN,
                ..model()
            },
            CameraFit {
                matrix: [[f32::INFINITY; 3]; 3],
                ..model()
            },
            CameraFit {
                radial: [0.02, 0.45, -0.45],
                ..model()
            },
            CameraFit {
                curve: [65535; 32],
                ..model()
            },
        ] {
            assert!(
                Edits {
                    camera_fit: Some(fit),
                    ..edit
                }
                .validate()
                .is_err()
            );
        }
    }
    #[test]
    fn cannot_fit_uniform_or_mismatched_previews() {
        let a = Rgb16::new(512, 384);
        assert!(measure(&a, &RgbImage::new(512, 384)).is_err());
        assert!(measure(&a, &RgbImage::new(384, 512)).is_err());
    }
    #[test]
    fn smooth_aligned_scene_can_fit_color_without_geometry_or_detail_changes() {
        let a = Rgb16::from_fn(768, 512, |x, y| {
            let v = (8000. + 22000. * x as f32 / 767. + 7000. * y as f32 / 511.) as u16;
            image::Rgb([v; 3])
        });
        let b = RgbImage::from_fn(768, 512, |x, y| {
            let v = a[(x, y)][0] as f32 / 65535.;
            image::Rgb([(v.sqrt() * 255.).round() as u8; 3])
        });
        let m = measure(&a, &b).unwrap();
        assert!(m.matched < 12);
        assert!(m.fit.tone && !m.fit.geometry && m.fit.chroma.is_none());
        assert_eq!(m.fit.corner_ev, 0.);
        assert!(m.after < m.before * 0.6);
        let rotated = RgbImage::from_fn(768, 512, |x, y| b[(767 - x, 511 - y)]);
        assert!(measure(&a, &rotated).is_err());
    }
    #[test]
    fn chroma_measurement_requires_excess_sensor_noise_and_round_trips() {
        let fit = CameraFit {
            corner_ev: 0.,
            geometry: false,
            ..model()
        };
        let preview = RgbImage::from_pixel(512, 384, image::Rgb([128; 3]));
        let mut raw = Rgb16::from_pixel(512, 384, image::Rgb([128 * 257; 3]));
        assert!(chroma_noise(&raw, &preview, &fit).is_none());
        for (x, y, p) in raw.enumerate_pixels_mut() {
            let v = if (x / 2 + y / 2) % 2 == 0 { 700 } else { -700 };
            p.0 = [(32896i32 + v) as u16, 32896, (32896i32 - v) as u16];
        }
        let old = toml::to_string(&fit).unwrap();
        assert!(!old.contains("chroma"));
        assert_eq!(toml::from_str::<CameraFit>(&old).unwrap(), fit);
        let noise = chroma_noise(&raw, &preview, &fit).unwrap();
        let new = CameraFit {
            chroma: Some(noise),
            ..fit
        };
        assert!(new.valid() && noise.enabled);
        assert_eq!(
            toml::from_str::<CameraFit>(&toml::to_string(&new).unwrap()).unwrap(),
            new
        );
        assert!(
            !CameraFit {
                chroma: Some(ChromaNoise { sigma: 0, ..noise }),
                ..fit
            }
            .valid()
        );
    }
    #[test]
    fn mixed_channel_refinement_preserves_monotonicity_and_reduces_error() {
        let base = CameraFit {
            corner_ev: 0.,
            geometry: false,
            ..model()
        };
        let target = CameraFit {
            matrix: [[1.05, -0.02, -0.03], [0.04, 0.9, 0.06], [-0.05, 0.02, 1.03]],
            curve: std::array::from_fn(|i| {
                let x = i as f32 / 32.;
                (65535. * (x + 0.1 * (6. * x).sin() * x * (1. - x))) as u16
            }),
            ..base
        };
        let pairs: Vec<Pair> = (0..8000u32)
            .map(|i| {
                let x = [119, 719, 1013].map(|k| ((i * k) % 65536) as u16);
                let y = target.color(x.map(|v| target.scalar(v)));
                (x, y, 0.)
            })
            .collect();
        let (train, test) = pairs.split_at(6000);
        let simple = fit_tone(train, base, 0.);
        let refined = refine_tone(train, simple);
        assert!(refined.valid());
        assert!(residual(&refined, test) < residual(&simple, test));
        assert_eq!(refine_tone(train, simple), refined);
    }
    #[test]
    fn recover_light_falloff_without_learning_scene_brightness() {
        let pairs: Vec<_> = (0..20000)
            .map(|i| {
                let t = (i % 100) as f32 / 100.;
                let brightness = (i / 100 + 25) as f32 / 255.;
                let base = render::linear_table()[(brightness * 65535.) as usize];
                let measured = render::srgb(base * (-0.8 * t).exp2());
                ([measured; 3], [(brightness * 65535.) as u16; 3], t)
            })
            .collect();
        assert!((corner_gain(&pairs) - 0.8).abs() < 0.005);
    }
    #[test]
    fn estimate_radial_expansion_from_image_gradients() {
        let w = 640;
        let h = 416;
        let a = Plane {
            w,
            h,
            data: (0..w * h)
                .map(|i| {
                    let (x, y) = ((i % w) as f32, (i / w) as f32);
                    0.5 + 0.18 * (x * 0.39 + y * 0.48).sin()
                        + 0.12 * (y * 0.37 - x * 0.9).cos()
                        + 0.16 * (x * y * 0.0019).cos()
                })
                .collect(),
        };
        let model = CameraFit {
            horizontal: (w * w) as f32 / (w * w + h * h) as f32,
            ..model()
        };
        let b = Plane {
            w,
            h,
            data: (0..w * h)
                .map(|i| {
                    let [x, y] = model.map(
                        [
                            (i % w) as f32 / (w - 1) as f32,
                            (i / w) as f32 / (h - 1) as f32,
                        ],
                        false,
                        true,
                    );
                    a.sample(
                        (x * (w - 1) as f32).min((w - 2) as f32),
                        (y * (h - 1) as f32).min((h - 2) as f32),
                    )
                })
                .collect(),
        };
        let (poly, n) = estimate_warp(&a, &b);
        assert!(n > 100);
        for i in 0..=10 {
            let t = i as f32 / 10.;
            assert!(
                (model.scale(t)
                    - CameraFit {
                        radial: poly,
                        ..model
                    }
                    .scale(t))
                .abs()
                    < 0.0015,
                "{poly:?}"
            );
        }
        assert_eq!(estimate_warp(&a, &a).0, [0.; 3]);
    }
    #[test]
    fn perceptual_weight_and_censored_highlight_guard_behave_consistently() {
        let shadow = perceptual_weight([4000, 4200, 4500]);
        let neutral = perceptual_weight([32000, 32000, 32000]);
        let skin = perceptual_weight([46000, 32000, 24000]);
        let bright_sat = perceptual_weight([60000, 5000, 60000]);
        for w in [shadow, neutral, skin, bright_sat] {
            assert!(w.is_finite() && (1.0..=2.0).contains(&w), "weight={w}");
        }
        assert!(shadow > bright_sat);
        assert!(neutral > bright_sat);
        assert!(skin > bright_sat);
        assert!(is_censored_match(65535, 68000.0));
        assert!(is_censored_match(65278, 66000.0));
        assert!(!is_censored_match(65535, 62000.0));
        assert!(is_censored_match(0, -100.0));
        assert!(!is_censored_match(257, -10.0));
    }

    #[test]
    fn internal_validation_split_covers_both_vertical_halves() {
        let fit = CameraFit {
            geometry: false,
            ..model()
        };
        // Encode y-position in red channel so we can verify top/bottom balance.
        let a = Rgb16::from_fn(600, 600, |_, y| {
            image::Rgb([(y * 100) as u16, 30000, 30000])
        });
        let b = RgbImage::from_fn(600, 600, |_, y| image::Rgb([(y / 3) as u8, 128, 128]));
        let (train, tune, check, test) = patches(&a, &b, &fit);
        assert_eq!(train.len(), tune.len() + check.len());
        assert!(!test.is_empty());
        for split in [&tune, &check, &test] {
            let top = split.iter().filter(|(s, _, _)| s[0] < 30_000).count();
            let bottom = split.len() - top;
            assert!(
                top > 0 && bottom > 0 && top.min(bottom) * 2 >= top.max(bottom),
                "unbalanced spatial split: top={top} bottom={bottom}"
            );
        }
    }
}
