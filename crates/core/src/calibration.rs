//! Estimate a small, per-shot camera appearance model. The embedded preview
//! supplies measurements only. No pixels from it are used by the renderer.
use crate::{Result, Rgb16, decode, render};
use image::RgbImage;
use std::path::Path;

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
        self.matrix
            .map(|row| dot(row, v).round().clamp(0., 65535.) as u16)
    }
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

// Weighted least squares with three unknowns. Pivoting and double precision
// keep narrow fields of view and near-neutral training samples stable.
#[derive(Default)]
struct System([[f64; 4]; 3]);
impl System {
    fn add(&mut self, x: [f32; 3], y: f32, weight: f32) {
        for (i, row) in self.0.iter_mut().enumerate() {
            let w = f64::from(x[i]) * f64::from(weight);
            for j in 0..3 {
                row[j] += w * f64::from(x[j]);
            }
            row[3] += w * f64::from(y);
        }
    }
    fn solve(mut self) -> Option<[f32; 3]> {
        for i in 0..3 {
            let pivot =
                (i..3).max_by(|&a, &b| self.0[a][i].abs().total_cmp(&self.0[b][i].abs()))?;
            self.0.swap(i, pivot);
            let d = self.0[i][i];
            if d.abs() < 1e-9 {
                return None;
            }
            let row = self.0[i].map(|v| v / d);
            for (j, other) in self.0.iter_mut().enumerate() {
                if j == i {
                    continue;
                }
                let factor = other[i];
                for (v, a) in other.iter_mut().zip(row) {
                    *v -= factor * a;
                }
            }
            self.0[i] = row;
        }
        Some(self.0.map(|r| r[3] as f32))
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
        let mut p = 0.;
        let mut q = 0.;
        for &(u, v, gx, gy) in &patch {
            let (i, j) = (u - ox, v - oy);
            let ax = a.sample(i + 1., j) - a.sample(i - 1., j);
            let ay = a.sample(i, j + 1.) - a.sample(i, j - 1.);
            p += gx * ax + gy * ay;
            q += ax * ax + ay * ay;
        }
        p / (norm * q + 1e-12).sqrt()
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
    let mut pts = Vec::new();
    for j in 0..17 {
        for i in 0..25 {
            let x = 18 + (a.w - 37) * i / 24;
            let y = 18 + (a.h - 37) * j / 16;
            if let Some(p) = shift(a, b, x, y) {
                pts.push(p);
            }
        }
    }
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
fn patches(a: &Rgb16, b: &RgbImage, fit: &CameraFit) -> (Vec<Pair>, Vec<Pair>) {
    let (w, h) = a.dimensions();
    let (mut train, mut test) = (Vec::new(), Vec::new());
    let step = (w.max(h) / 340).max(6) as usize;
    for y in (4..h - 4).step_by(step) {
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
                    let p = a[(u + i - 2, v + j - 2)];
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
            if (x / 117 + 3 * (y / 117)) % 5 == 0 {
                test.push(pair)
            } else {
                train.push(pair)
            }
        }
    }
    (train, test)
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
    model.matrix = fit_color(&samples, &model);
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
fn fit_color(pairs: &[Pair], fit: &CameraFit) -> [[f32; 3]; 3] {
    let mut mat = IDENTITY;
    for _ in 0..3 {
        let mut ls: [System; 3] = Default::default();
        for (p, q, _) in pairs {
            let x = p.map(|v| fit.scalar(v) / 65535.);
            for c in 0..3 {
                let y = q[c] as f32 / 65535.;
                let err = (dot(mat[c], x) - y).abs();
                ls[c].add(x, y, 0.025 / err.max(0.025));
            }
        }
        for (c, mut system) in ls.into_iter().enumerate() {
            let n = pairs.len() as f32;
            // Penalize large hue shifts when only a few colours are observable.
            for axis in IDENTITY {
                system.add(axis, axis[c], n * 0.0007);
            }
            system.add([1.; 3], 1., n * 0.001);
            mat[c] = system.solve().unwrap_or(IDENTITY[c]);
        }
    }
    mat
}

fn measure(a: &Rgb16, b: &RgbImage) -> Result<Measurement> {
    let (w, h) = a.dimensions();
    if b.dimensions() != (w, h) || w.min(h) < 256 || w.max(h) > w.min(h) * 6 {
        return Err("嵌入预览与显影尺寸或方向不匹配".into());
    }
    let plane =
        |input: &[u16]| Plane::half(w as usize, h as usize, |i| input[3 * i + 1] as f32 / 65535.);
    let (radial, matched) = estimate_warp(
        &plane(a.as_raw()),
        &Plane::half(w as usize, h as usize, |i| {
            b.as_raw()[3 * i + 1] as f32 / 255.
        }),
    );
    if matched < 12 {
        return Err("可匹配的纹理区域不足，未进行估算".into());
    }
    let mut fit = CameraFit {
        corner_ev: 0.,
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
    let (train, test) = patches(a, b, &fit);
    if train.len() < 900 || test.len() < 180 {
        return Err("样本不足".into());
    }
    let ev = corner_gain(&train);
    let use_ev = if ev != 0. {
        let (tune, check) = train.split_at(train.len() * 4 / 5);
        let simple = fit_tone(tune, fit, 0.);
        let corrected = fit_tone(tune, fit, ev);
        corrected.valid() && residual(&corrected, check) < 0.96 * residual(&simple, check)
    } else {
        false
    };
    fit = fit_tone(&train, fit, if use_ev { ev } else { 0. });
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
    if after >= 0.95 * before || after / divisor > 5000. {
        if !fit.geometry {
            return Err("保留区域未显示可靠改善，未更改配方".into());
        }
        fit.tone = false;
        fit.corner_ev = 0.;
        fit.curve = std::array::from_fn(|i| (i * 2048) as u16);
        fit.matrix = IDENTITY;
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
    if !decode::is_raw(path) {
        return Err("需要 NEF 或 NRW".into());
    }
    let raw = decode::sensor(path)?;
    let linear = render::develop(&raw)?;
    drop(raw);
    let a = linear.render(0.)?;
    drop(linear);
    let b = decode::preview(path)?.into_rgb8();
    measure(&a, &b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Edits;

    fn model() -> CameraFit {
        CameraFit {
            tone: true,
            geometry: true,
            curve: std::array::from_fn(|i| (i * 2048) as u16),
            matrix: IDENTITY,
            radial: [-0.001, 0.026, -0.017],
            horizontal: 0.7,
            corner_ev: 0.8,
        }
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
}
