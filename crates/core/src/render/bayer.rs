//! Band-tiled and sparse-preview PPG demosaicing for three-channel Bayer files
//! with a D65 matrix. Matches rawler's reference developer pixel-for-pixel while
//! avoiding full-frame float and intermediate RGB allocations.
use super::{LinearRgb, develop};
use crate::Result;
use rawler::{
    RawImage, RawImageData,
    imgop::{
        Point, Rect,
        matrix::{multiply, multiply_row1, normalize, pseudo_inverse},
        raw::clip_euclidean_norm_avg,
        sensor::SensorType,
        xyz::{Illuminant, SRGB_TO_XYZ_D65},
    },
    rawimage::RawPhotometricInterpretation,
};
use rayon::prelude::*;

mod adaptive;
pub(crate) mod ai;
#[cfg(feature = "denoise-lab")]
pub mod lab;
pub(crate) use adaptive::denoise_raw;
const CFA_R: usize = 0;
const CFA_G: usize = 1;
const CFA_B: usize = 2;

fn camera_matrix(raw: &RawImage) -> Option<[[f32; 3]; 3]> {
    let RawPhotometricInterpretation::Cfa(cfa) = &raw.photometric else {
        return None;
    };
    if raw.cpp != 1
        || raw.fuji_rotation_width.is_some()
        || cfa.sensor != SensorType::Bayer
        || !cfa.cfa.is_rgb()
        || !raw.wb_coeffs[..3].iter().all(|v| v.is_finite())
    {
        return None;
    }
    let matrix = raw.color_matrix.get(&Illuminant::D65)?;
    let rows: &[[f32; 3]; 3] = matrix.as_chunks::<3>().0.try_into().ok()?;
    if matrix.len() != 9 || !matrix.iter().all(|v| v.is_finite()) {
        return None;
    }
    let inv = pseudo_inverse(normalize(multiply(rows, &SRGB_TO_XYZ_D65)));
    inv.iter().flatten().all(|v| v.is_finite()).then_some(inv)
}

fn contains(outer: Rect, inner: Rect) -> bool {
    let fits = |start: usize, size: usize, offset: usize, len: usize| {
        len > 0 && len <= size && offset >= start && offset - start <= size - len
    };
    fits(outer.p.x, outer.d.w, inner.p.x, inner.d.w)
        && fits(outer.p.y, outer.d.h, inner.p.y, inner.d.h)
}

#[derive(Clone, Copy)]
enum Samples<'a> {
    U16(&'a [u16]),
    F32(&'a [f32]),
}

#[derive(Clone, Copy)]
struct ActiveSensor<'a> {
    samples: Samples<'a>,
    // Precomputed bit-exact u16->f32 table when black/white levels are uniform
    // across all 4 Bayer phases (true for standard Nikon NEF/NRW sensors).
    uniform_lut: Option<&'a [f32]>,
    stride: usize,
    ox: usize,
    oy: usize,
    aw: usize,
    ah: usize,
    black: [[f32; 2]; 2],
    range: [[f32; 2]; 2],
    pat: [[usize; 2]; 2],
}

#[inline(always)]
fn scale_scalar(raw: f32, black: f32, range: f32) -> f32 {
    let diff = raw - black;
    (if diff.is_sign_negative() { 0.0 } else { diff }) / range
}

impl<'a> ActiveSensor<'a> {
    #[inline(always)]
    fn scaled(&self, r: usize, c: usize) -> f32 {
        let idx = (self.oy + r) * self.stride + (self.ox + c);
        match (self.samples, self.uniform_lut) {
            (Samples::U16(s), Some(lut)) => {
                let v = usize::from(s[idx]);
                if v < lut.len() {
                    lut[v]
                } else {
                    scale_scalar(v as f32, self.black[0][0], self.range[0][0])
                }
            }
            (Samples::U16(s), None) => scale_scalar(
                f32::from(s[idx]),
                self.black[r & 1][c & 1],
                self.range[r & 1][c & 1],
            ),
            (Samples::F32(s), _) => {
                scale_scalar(s[idx], self.black[r & 1][c & 1], self.range[r & 1][c & 1])
            }
        }
    }

    #[inline(always)]
    fn scale_row(&self, r: usize, dst: &mut [f32]) {
        let start = (self.oy + r) * self.stride + self.ox;
        if let (Samples::U16(s), Some(lut)) = (self.samples, self.uniform_lut) {
            let src = &s[start..start + self.aw];
            let b0 = self.black[0][0];
            let r0 = self.range[0][0];
            let limit = lut.len();
            for (o, &v) in dst.iter_mut().zip(src) {
                let u = usize::from(v);
                *o = if u < limit {
                    lut[u]
                } else {
                    scale_scalar(f32::from(v), b0, r0)
                };
            }
            return;
        }
        let py = r & 1;
        let b0 = self.black[py][0];
        let b1 = self.black[py][1];
        let r0 = self.range[py][0];
        let r1 = self.range[py][1];
        match self.samples {
            Samples::U16(s) => {
                let src = &s[start..start + self.aw];
                let (dst_pairs, dst_rem) = dst.as_chunks_mut::<2>();
                let (src_pairs, _) = src.as_chunks::<2>();
                for (o, i) in dst_pairs.iter_mut().zip(src_pairs) {
                    o[0] = scale_scalar(f32::from(i[0]), b0, r0);
                    o[1] = scale_scalar(f32::from(i[1]), b1, r1);
                }
                if let Some(last) = dst_rem.first_mut() {
                    *last = scale_scalar(f32::from(src[self.aw - 1]), b0, r0);
                }
            }
            Samples::F32(s) => {
                let src = &s[start..start + self.aw];
                let (dst_pairs, dst_rem) = dst.as_chunks_mut::<2>();
                let (src_pairs, _) = src.as_chunks::<2>();
                for (o, i) in dst_pairs.iter_mut().zip(src_pairs) {
                    o[0] = scale_scalar(i[0], b0, r0);
                    o[1] = scale_scalar(i[1], b1, r1);
                }
                if let Some(last) = dst_rem.first_mut() {
                    *last = scale_scalar(src[self.aw - 1], b0, r0);
                }
            }
        }
    }

    #[inline(always)]
    fn border_rgb(&self, row: usize, col: usize) -> [f32; 3] {
        let mut sum = [(0.0f32, 0usize); 3];
        let y0 = row.saturating_sub(1);
        let y1 = (row + 1).min(self.ah - 1);
        let x0 = col.saturating_sub(1);
        let x1 = (col + 1).min(self.aw - 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let ch = self.pat[y & 1][x & 1];
                sum[ch].0 += self.scaled(y, x);
                sum[ch].1 += 1;
            }
        }
        let ch = self.pat[row & 1][col & 1];
        let mut rgb = [0.0f32; 3];
        for c in 0..3 {
            rgb[c] = if c == ch {
                self.scaled(row, col)
            } else if sum[c].1 > 0 {
                sum[c].0 / sum[c].1 as f32
            } else {
                0.0
            };
        }
        rgb
    }

    #[inline(always)]
    fn border_green(&self, row: usize, col: usize) -> f32 {
        if self.pat[row & 1][col & 1] == CFA_G {
            return self.scaled(row, col);
        }
        let mut sum = 0.0f32;
        let mut count = 0usize;
        let y0 = row.saturating_sub(1);
        let y1 = (row + 1).min(self.ah - 1);
        let x0 = col.saturating_sub(1);
        let x1 = (col + 1).min(self.aw - 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                if self.pat[y & 1][x & 1] == CFA_G {
                    sum += self.scaled(y, x);
                    count += 1;
                }
            }
        }
        if count > 0 { sum / count as f32 } else { 0.0 }
    }

    #[inline(always)]
    fn green_at(&self, row: usize, col: usize) -> f32 {
        if self.pat[row & 1][col & 1] == CFA_G {
            return self.scaled(row, col);
        }
        if row < 3 || row >= self.ah - 3 || col < 3 || col >= self.aw - 3 {
            return self.border_green(row, col);
        }
        ppg_green(
            self.scaled(row, col),
            self.scaled(row - 1, col),
            self.scaled(row - 2, col),
            self.scaled(row, col + 1),
            self.scaled(row, col + 2),
            self.scaled(row + 1, col),
            self.scaled(row + 2, col),
            self.scaled(row, col - 1),
            self.scaled(row, col - 2),
        )
    }

    /// Exact single-pixel PPG demosaic for sparse preview sampling.
    #[inline(always)]
    fn ppg_pixel(&self, row: usize, col: usize) -> [f32; 3] {
        if row < 3 || row >= self.ah - 3 || col < 3 || col >= self.aw - 3 {
            return self.border_rgb(row, col);
        }
        let ch = self.pat[row & 1][col & 1];
        if ch == CFA_G {
            let h_ch = self.pat[row & 1][(col + 1) & 1];
            let v_ch = self.pat[(row + 1) & 1][col & 1];
            let g_x = self.scaled(row, col);
            let g_w = self.green_at(row, col - 1);
            let g_e = self.green_at(row, col + 1);
            let g_n = self.green_at(row - 1, col);
            let g_s = self.green_at(row + 1, col);
            let mut rgb = [0.0f32; 3];
            rgb[CFA_G] = g_x;
            rgb[h_ch] = hue_transit(
                g_w,
                g_x,
                g_e,
                self.scaled(row, col - 1),
                self.scaled(row, col + 1),
            );
            rgb[v_ch] = hue_transit(
                g_n,
                g_x,
                g_s,
                self.scaled(row - 1, col),
                self.scaled(row + 1, col),
            );
            rgb
        } else {
            let y_ch = if ch == CFA_R { CFA_B } else { CFA_R };
            let x_center = self.scaled(row, col);
            let g_center = self.green_at(row, col);
            let y_ne_1 = self.scaled(row - 1, col + 1);
            let y_sw_1 = self.scaled(row + 1, col - 1);
            let x_ne_2 = self.scaled(row - 2, col + 2);
            let x_sw_2 = self.scaled(row + 2, col - 2);
            let g_ne_1 = self.green_at(row - 1, col + 1);
            let g_sw_1 = self.green_at(row + 1, col - 1);
            let y_nw_1 = self.scaled(row - 1, col - 1);
            let y_se_1 = self.scaled(row + 1, col + 1);
            let x_nw_2 = self.scaled(row - 2, col - 2);
            let x_se_2 = self.scaled(row + 2, col + 2);
            let g_nw_1 = self.green_at(row - 1, col - 1);
            let g_se_1 = self.green_at(row + 1, col + 1);

            let ne = (y_ne_1 - y_sw_1).abs()
                + (x_ne_2 - x_center).abs()
                + (x_center - x_sw_2).abs()
                + (g_ne_1 - g_center).abs()
                + (g_center - g_sw_1).abs();
            let nw = (y_nw_1 - y_se_1).abs()
                + (x_nw_2 - x_center).abs()
                + (x_center - x_se_2).abs()
                + (g_nw_1 - g_center).abs()
                + (g_center - g_se_1).abs();

            let mut rgb = [0.0f32; 3];
            rgb[ch] = x_center;
            rgb[CFA_G] = g_center;
            rgb[y_ch] = if ne < nw {
                hue_transit(g_ne_1, g_center, g_sw_1, y_ne_1, y_sw_1)
            } else {
                hue_transit(g_nw_1, g_center, g_se_1, y_nw_1, y_se_1)
            };
            rgb
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn ppg_green(
    x: f32,
    n1: f32,
    n2: f32,
    e1: f32,
    e2: f32,
    s1: f32,
    s2: f32,
    w1: f32,
    w2: f32,
) -> f32 {
    let dv = (n1 - s1).abs();
    let dh = (w1 - e1).abs();
    let n = (x - n2).abs() * 2.0 + dv;
    let e = (x - e2).abs() * 2.0 + dh;
    let w = (x - w2).abs() * 2.0 + dh;
    let s = (x - s2).abs() * 2.0 + dv;
    // Branchless reverse <= cascade preserves exact tie-breaking priority: n > e > w > s.
    let mut best = s;
    let mut r1 = s1;
    let mut r2 = n1;
    let mut r3 = s2;
    if w <= best {
        best = w;
        r1 = w1;
        r2 = e1;
        r3 = w2;
    }
    if e <= best {
        best = e;
        r1 = e1;
        r2 = w1;
        r3 = e2;
    }
    if n <= best {
        r1 = n1;
        r2 = s1;
        r3 = n2;
    }
    (r1 * 3.0 + r2 + x - r3) * 0.25
}

#[inline(always)]
fn hue_transit(l1: f32, l2: f32, l3: f32, v1: f32, v3: f32) -> f32 {
    let mono = (l1 < l2 && l2 < l3) || (l1 > l2 && l2 > l3);
    let denom = if mono { l3 - l1 } else { 1.0 };
    let lin = v1 + (v3 - v1) * (l2 - l1) / denom;
    let avg = (v1 + v3) * 0.5 + (l2 * 2.0 - l1 - l3) * 0.25;
    if mono { lin } else { avg }
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn ppg_at_green(
    c: usize,
    h_ch: usize,
    v_ch: usize,
    sm1: &[f32],
    sc0: &[f32],
    sp1: &[f32],
    gm1: &[f32],
    gc0: &[f32],
    gp1: &[f32],
) -> [f32; 3] {
    let gx = sc0[c];
    let mut p = [0.0f32; 3];
    p[CFA_G] = gx;
    p[h_ch] = hue_transit(gc0[c - 1], gx, gc0[c + 1], sc0[c - 1], sc0[c + 1]);
    p[v_ch] = hue_transit(gm1[c], gx, gp1[c], sm1[c], sp1[c]);
    p
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn ppg_at_non_green(
    c: usize,
    non_g_ch: usize,
    opp_ch: usize,
    sm2: &[f32],
    sm1: &[f32],
    sc0: &[f32],
    sp1: &[f32],
    sp2: &[f32],
    gm1: &[f32],
    gc0: &[f32],
    gp1: &[f32],
) -> [f32; 3] {
    let x_center = sc0[c];
    let g_center = gc0[c];
    let y_ne_1 = sm1[c + 1];
    let y_sw_1 = sp1[c - 1];
    let x_ne_2 = sm2[c + 2];
    let x_sw_2 = sp2[c - 2];
    let g_ne_1 = gm1[c + 1];
    let g_sw_1 = gp1[c - 1];
    let y_nw_1 = sm1[c - 1];
    let y_se_1 = sp1[c + 1];
    let x_nw_2 = sm2[c - 2];
    let x_se_2 = sp2[c + 2];
    let g_nw_1 = gm1[c - 1];
    let g_se_1 = gp1[c + 1];
    let ne = (y_ne_1 - y_sw_1).abs()
        + (x_ne_2 - x_center).abs()
        + (x_center - x_sw_2).abs()
        + (g_ne_1 - g_center).abs()
        + (g_center - g_sw_1).abs();
    let nw = (y_nw_1 - y_se_1).abs()
        + (x_nw_2 - x_center).abs()
        + (x_center - x_se_2).abs()
        + (g_nw_1 - g_center).abs()
        + (g_center - g_se_1).abs();
    let mut p = [0.0f32; 3];
    p[non_g_ch] = x_center;
    p[CFA_G] = g_center;
    let pick_ne = ne < nw;
    let (g1, g3, y1, y3) = if pick_ne {
        (g_ne_1, g_sw_1, y_ne_1, y_sw_1)
    } else {
        (g_nw_1, g_se_1, y_nw_1, y_se_1)
    };
    p[opp_ch] = hue_transit(g1, g_center, g3, y1, y3);
    p
}

fn fill_green_row(
    sensor: &ActiveSensor<'_>,
    scaled: &[f32],
    s_base: usize,
    row: usize,
    out: &mut [f32],
) {
    let aw = sensor.aw;
    let srow = |y: usize| &scaled[(y - s_base) * aw..(y - s_base + 1) * aw];
    let cur = srow(row);
    out.copy_from_slice(cur);
    if row < 3 || row >= sensor.ah - 3 {
        let g_parity = usize::from(sensor.pat[row & 1][0] == CFA_G);
        for col in (g_parity..aw).step_by(2) {
            out[col] = sensor.border_green(row, col);
        }
        return;
    }
    for col in 0..3 {
        if sensor.pat[row & 1][col & 1] != CFA_G {
            out[col] = sensor.border_green(row, col);
        }
    }
    for col in aw - 3..aw {
        if sensor.pat[row & 1][col & 1] != CFA_G {
            out[col] = sensor.border_green(row, col);
        }
    }
    let rm2 = srow(row - 2);
    let rm1 = srow(row - 1);
    let rp1 = srow(row + 1);
    let rp2 = srow(row + 2);
    let first_non_g = if sensor.pat[row & 1][3 & 1] != CFA_G {
        3
    } else {
        4
    };
    let end = aw - 3;
    let mut col = first_non_g;
    while col < end {
        out[col] = ppg_green(
            cur[col],
            rm1[col],
            rm2[col],
            cur[col + 1],
            cur[col + 2],
            rp1[col],
            rp2[col],
            cur[col - 1],
            cur[col - 2],
        );
        col += 2;
    }
}

/// Also return the effective raster before preview downsampling and EXIF orientation.
pub fn develop_owned_profiled(raw: RawImage, edge: Option<u32>) -> Result<(LinearRgb, [u32; 2])> {
    develop_owned(raw, edge)
}

/// Also return the effective raster before preview downsampling and EXIF orientation.
pub(crate) fn develop_owned(raw: RawImage, edge: Option<u32>) -> Result<(LinearRgb, [u32; 2])> {
    develop_mapped(raw, edge, clip_euclidean_norm_avg)
}

fn develop_mapped(
    raw: RawImage,
    edge: Option<u32>,
    map_highlights: impl Fn(&[f32; 3]) -> [f32; 3] + Sync,
) -> Result<(LinearRgb, [u32; 2])> {
    let Some(matrix) = camera_matrix(&raw) else {
        let rgb = develop(&raw)?;
        let dimensions = [rgb.width, rgb.height];
        let output = match edge {
            Some(n) => rgb.preview(n),
            None => rgb,
        };
        return Ok((output, dimensions));
    };
    let sensor_rect = Rect::new(Point::new(0, 0), raw.dim());
    let active = raw.active_area.unwrap_or(sensor_rect);
    let crop = raw.crop_area.unwrap_or(active);
    if !contains(sensor_rect, active) || !contains(active, crop) {
        return Err("invalid active area or RAW crop".into());
    }
    if active.d.w < 6 || active.d.h < 6 {
        let rgb = develop(&raw)?;
        let dimensions = [rgb.width, rgb.height];
        let output = match edge {
            Some(n) => rgb.preview(n),
            None => rgb,
        };
        return Ok((output, dimensions));
    }
    let crop = crop.adapt(&active);
    let RawPhotometricInterpretation::Cfa(cfa) = &raw.photometric else {
        unreachable!()
    };
    let cfa_roi = cfa.cfa.shift(active.p.x, active.p.y);
    let pat = [
        [cfa_roi.color_at(0, 0), cfa_roi.color_at(0, 1)],
        [cfa_roi.color_at(1, 0), cfa_roi.color_at(1, 1)],
    ];
    let raw_bl = raw.blacklevel.as_bayer_array();
    let raw_wl = raw.whitelevel.as_bayer_array();
    let mut black = [[0.0f32; 2]; 2];
    let mut range = [[1.0f32; 2]; 2];
    for ay in 0..2 {
        for ax in 0..2 {
            let k = (((active.p.y + ay) & 1) << 1) | ((active.p.x + ax) & 1);
            black[ay][ax] = raw_bl[k];
            range[ay][ax] = raw_wl[k] - raw_bl[k];
            if !black[ay][ax].is_finite() || !range[ay][ax].is_finite() || range[ay][ax] <= 0.0 {
                return Err("invalid RAW black or white sensor levels".into());
            }
        }
    }
    let uniform = black[0][0] == black[0][1]
        && black[0][0] == black[1][0]
        && black[0][0] == black[1][1]
        && range[0][0] == range[0][1]
        && range[0][0] == range[1][0]
        && range[0][0] == range[1][1];
    let lut_vec = if uniform && matches!(raw.data, RawImageData::Integer(_)) {
        // 12-bit sensors need 4097 entries (16 KiB); 14-bit need 16385 entries (64 KiB).
        let len = if raw_wl[0] <= 4096.0 { 4097 } else { 16385 };
        Some(
            (0..len)
                .map(|v| scale_scalar(v as f32, black[0][0], range[0][0]))
                .collect::<Vec<_>>(),
        )
    } else {
        None
    };
    let samples = match &raw.data {
        RawImageData::Integer(v) => Samples::U16(v),
        RawImageData::Float(v) => Samples::F32(v),
    };
    let sensor = ActiveSensor {
        samples,
        uniform_lut: lut_vec.as_deref(),
        stride: raw.width,
        ox: active.p.x,
        oy: active.p.y,
        aw: active.d.w,
        ah: active.d.h,
        black,
        range,
        pat,
    };

    let (w, h) = (crop.d.w, crop.d.h);
    let step = edge.map_or(1, |n| w.max(h).div_ceil(n.max(1) as usize));
    let width = w.div_ceil(step);
    let height = h.div_ceil(step);
    let wb = raw.wb_coeffs;
    let calibrate = |p: [f32; 3]| {
        let balanced = [p[0] * wb[0], p[1] * wb[1], p[2] * wb[2]];
        map_highlights(&multiply_row1(&matrix, &balanced))
    };

    let pixels = if step > 1 {
        // Sparse on-the-fly PPG: zero full-frame float or RGB allocation.
        let mut small = super::take_preview_buf(width * height)?;
        if let (Samples::U16(u16_data), Some(lut)) = (sensor.samples, sensor.uniform_lut) {
            let b0 = sensor.black[0][0];
            let r0 = sensor.range[0][0];
            let lut_len = lut.len();
            let stride = sensor.stride;
            let ox = sensor.ox;
            let oy = sensor.oy;
            let aw = sensor.aw;
            let ah = sensor.ah;
            let pat = sensor.pat;
            let lookup = |v: u16| -> f32 {
                let u = usize::from(v);
                if u < lut_len {
                    lut[u]
                } else {
                    scale_scalar(f32::from(v), b0, r0)
                }
            };
            small
                .par_chunks_mut(width)
                .enumerate()
                .for_each(|(out_y, row)| {
                    let r = crop.p.y + out_y * step;
                    if r < 4 || r >= ah - 4 {
                        let mut c = crop.p.x;
                        for dst in row.iter_mut() {
                            *dst = calibrate(sensor.ppg_pixel(r, c));
                            c += step;
                        }
                        return;
                    }
                    // Pre-slice the 7 active rows needed for interior PPG (r-3..=r+3).
                    let row_slice = |ry: usize| {
                        let start = (oy + ry) * stride + ox;
                        &u16_data[start..start + aw]
                    };
                    let rm3 = row_slice(r - 3);
                    let rm2 = row_slice(r - 2);
                    let rm1 = row_slice(r - 1);
                    let r0s = row_slice(r);
                    let rp1 = row_slice(r + 1);
                    let rp2 = row_slice(r + 2);
                    let rp3 = row_slice(r + 3);
                    let row_p = r & 1;
                    let g_col_parity = usize::from(pat[row_p][1] == CFA_G);
                    let non_g_ch = pat[row_p][1 - g_col_parity];
                    let opp_ch = if non_g_ch == CFA_R { CFA_B } else { CFA_R };

                    let mut c = crop.p.x;
                    for dst in row.iter_mut() {
                        if c < 4 || c >= aw - 4 {
                            *dst = calibrate(sensor.ppg_pixel(r, c));
                            c += step;
                            continue;
                        }
                        let rgb = if (c & 1) == g_col_parity {
                            let gx = lookup(r0s[c]);
                            let lw = lookup(r0s[c - 1]);
                            let le = lookup(r0s[c + 1]);
                            let ln = lookup(rm1[c]);
                            let ls = lookup(rp1[c]);
                            let g_w = ppg_green(
                                lw,
                                lookup(rm1[c - 1]),
                                lookup(rm2[c - 1]),
                                gx,
                                le,
                                lookup(rp1[c - 1]),
                                lookup(rp2[c - 1]),
                                lookup(r0s[c - 2]),
                                lookup(r0s[c - 3]),
                            );
                            let g_e = ppg_green(
                                le,
                                lookup(rm1[c + 1]),
                                lookup(rm2[c + 1]),
                                lookup(r0s[c + 2]),
                                lookup(r0s[c + 3]),
                                lookup(rp1[c + 1]),
                                lookup(rp2[c + 1]),
                                gx,
                                lw,
                            );
                            let g_n = ppg_green(
                                ln,
                                lookup(rm2[c]),
                                lookup(rm3[c]),
                                lookup(rm1[c + 1]),
                                lookup(rm1[c + 2]),
                                gx,
                                ls,
                                lookup(rm1[c - 1]),
                                lookup(rm1[c - 2]),
                            );
                            let g_s = ppg_green(
                                ls,
                                gx,
                                ln,
                                lookup(rp1[c + 1]),
                                lookup(rp1[c + 2]),
                                lookup(rp2[c]),
                                lookup(rp3[c]),
                                lookup(rp1[c - 1]),
                                lookup(rp1[c - 2]),
                            );
                            let mut p = [0.0f32; 3];
                            p[CFA_G] = gx;
                            p[non_g_ch] = hue_transit(g_w, gx, g_e, lw, le);
                            p[opp_ch] = hue_transit(g_n, gx, g_s, ln, ls);
                            p
                        } else {
                            let x_center = lookup(r0s[c]);
                            let gn1 = lookup(rm1[c]);
                            let gs1 = lookup(rp1[c]);
                            let ge1 = lookup(r0s[c + 1]);
                            let gw1 = lookup(r0s[c - 1]);
                            let g_center = ppg_green(
                                x_center,
                                gn1,
                                lookup(rm2[c]),
                                ge1,
                                lookup(r0s[c + 2]),
                                gs1,
                                lookup(rp2[c]),
                                gw1,
                                lookup(r0s[c - 2]),
                            );
                            let y_ne_1 = lookup(rm1[c + 1]);
                            let y_sw_1 = lookup(rp1[c - 1]);
                            let y_nw_1 = lookup(rm1[c - 1]);
                            let y_se_1 = lookup(rp1[c + 1]);
                            let g_ne_1 = ppg_green(
                                y_ne_1,
                                lookup(rm2[c + 1]),
                                lookup(rm3[c + 1]),
                                lookup(rm1[c + 2]),
                                lookup(rm1[c + 3]),
                                ge1,
                                y_se_1,
                                gn1,
                                y_nw_1,
                            );
                            let g_sw_1 = ppg_green(
                                y_sw_1,
                                gw1,
                                y_nw_1,
                                gs1,
                                y_se_1,
                                lookup(rp2[c - 1]),
                                lookup(rp3[c - 1]),
                                lookup(rp1[c - 2]),
                                lookup(rp1[c - 3]),
                            );
                            let g_nw_1 = ppg_green(
                                y_nw_1,
                                lookup(rm2[c - 1]),
                                lookup(rm3[c - 1]),
                                gn1,
                                y_ne_1,
                                gw1,
                                y_sw_1,
                                lookup(rm1[c - 2]),
                                lookup(rm1[c - 3]),
                            );
                            let g_se_1 = ppg_green(
                                y_se_1,
                                ge1,
                                y_ne_1,
                                lookup(rp1[c + 2]),
                                lookup(rp1[c + 3]),
                                lookup(rp2[c + 1]),
                                lookup(rp3[c + 1]),
                                gs1,
                                y_sw_1,
                            );
                            let x_ne_2 = lookup(rm2[c + 2]);
                            let x_sw_2 = lookup(rp2[c - 2]);
                            let x_nw_2 = lookup(rm2[c - 2]);
                            let x_se_2 = lookup(rp2[c + 2]);
                            let ne = (y_ne_1 - y_sw_1).abs()
                                + (x_ne_2 - x_center).abs()
                                + (x_center - x_sw_2).abs()
                                + (g_ne_1 - g_center).abs()
                                + (g_center - g_sw_1).abs();
                            let nw = (y_nw_1 - y_se_1).abs()
                                + (x_nw_2 - x_center).abs()
                                + (x_center - x_se_2).abs()
                                + (g_nw_1 - g_center).abs()
                                + (g_center - g_se_1).abs();
                            let mut p = [0.0f32; 3];
                            p[non_g_ch] = x_center;
                            p[CFA_G] = g_center;
                            let (g1, g3, y1, y3) = if ne < nw {
                                (g_ne_1, g_sw_1, y_ne_1, y_sw_1)
                            } else {
                                (g_nw_1, g_se_1, y_nw_1, y_se_1)
                            };
                            p[opp_ch] = hue_transit(g1, g_center, g3, y1, y3);
                            p
                        };
                        *dst = calibrate(rgb);
                        c += step;
                    }
                });
        } else {
            small
                .par_chunks_mut(width)
                .enumerate()
                .for_each(|(out_y, row)| {
                    let r = crop.p.y + out_y * step;
                    let mut c = crop.p.x;
                    for dst in row.iter_mut() {
                        *dst = calibrate(sensor.ppg_pixel(r, c));
                        c += step;
                    }
                });
        }
        small.into_linear_pixels()
    } else {
        // Band-tiled L2-resident PPG fused with u16->f32 scaling and calibration.
        const BAND: usize = 16;
        let aw = sensor.aw;
        let ah = sensor.ah;
        let mut full = vec![[0.0f32; 3]; w * h];
        full.par_chunks_mut(BAND * w).enumerate().for_each_init(
            || (vec![0.0f32; (BAND + 6) * aw], vec![0.0f32; (BAND + 2) * aw]),
            |(scaled, green), (band_idx, dst_band)| {
                let y0 = band_idx * BAND;
                let rows = dst_band.len() / w;
                let r0 = crop.p.y + y0;
                let r1 = r0 + rows;
                let s_start = r0.saturating_sub(3);
                let s_end = (r1 + 3).min(ah);
                for r in s_start..s_end {
                    sensor.scale_row(r, &mut scaled[(r - s_start) * aw..(r - s_start + 1) * aw]);
                }
                let g_start = r0.saturating_sub(1);
                let g_end = (r1 + 1).min(ah);
                for r in g_start..g_end {
                    fill_green_row(
                        &sensor,
                        scaled,
                        s_start,
                        r,
                        &mut green[(r - g_start) * aw..(r - g_start + 1) * aw],
                    );
                }
                for local_y in 0..rows {
                    let r = r0 + local_y;
                    let out_row = &mut dst_band[local_y * w..(local_y + 1) * w];
                    if r < 3 || r >= ah - 3 {
                        for (x, dst) in out_row.iter_mut().enumerate() {
                            *dst = calibrate(sensor.border_rgb(r, crop.p.x + x));
                        }
                        continue;
                    }
                    let sm2 = &scaled[(r - 2 - s_start) * aw..];
                    let sm1 = &scaled[(r - 1 - s_start) * aw..];
                    let sc0 = &scaled[(r - s_start) * aw..];
                    let sp1 = &scaled[(r + 1 - s_start) * aw..];
                    let sp2 = &scaled[(r + 2 - s_start) * aw..];
                    let gm1 = &green[(r - 1 - g_start) * aw..];
                    let gc0 = &green[(r - g_start) * aw..];
                    let gp1 = &green[(r + 1 - g_start) * aw..];

                    let row_p = r & 1;
                    let c_end = crop.p.x + w;
                    let in_start = crop.p.x.max(3);
                    let in_end = c_end.min(aw - 3);
                    for c in crop.p.x..in_start.min(c_end) {
                        out_row[c - crop.p.x] = calibrate(sensor.border_rgb(r, c));
                    }
                    for c in in_end.max(crop.p.x)..c_end {
                        out_row[c - crop.p.x] = calibrate(sensor.border_rgb(r, c));
                    }
                    if in_start < in_end {
                        let g_col_parity = usize::from(sensor.pat[row_p][1] == CFA_G);
                        let non_g_ch = sensor.pat[row_p][1 - g_col_parity];
                        let opp_ch = if non_g_ch == CFA_R { CFA_B } else { CFA_R };
                        let mut c = in_start;
                        // Peel 1 pixel if starting on non-G so the main loop runs branchless (G, non-G) pairs.
                        if (c & 1) != g_col_parity {
                            out_row[c - crop.p.x] = calibrate(ppg_at_non_green(
                                c, non_g_ch, opp_ch, sm2, sm1, sc0, sp1, sp2, gm1, gc0, gp1,
                            ));
                            c += 1;
                        }
                        while c + 1 < in_end {
                            out_row[c - crop.p.x] = calibrate(ppg_at_green(
                                c, non_g_ch, opp_ch, sm1, sc0, sp1, gm1, gc0, gp1,
                            ));
                            out_row[c + 1 - crop.p.x] = calibrate(ppg_at_non_green(
                                c + 1,
                                non_g_ch,
                                opp_ch,
                                sm2,
                                sm1,
                                sc0,
                                sp1,
                                sp2,
                                gm1,
                                gc0,
                                gp1,
                            ));
                            c += 2;
                        }
                        if c < in_end {
                            out_row[c - crop.p.x] = calibrate(ppg_at_green(
                                c, non_g_ch, opp_ch, sm1, sc0, sp1, gm1, gc0, gp1,
                            ));
                        }
                    }
                }
            },
        );
        super::LinearPixels::Vec(full)
    };

    let output = LinearRgb {
        orientation: image::metadata::Orientation::from_exif(raw.orientation.to_u16() as u8)
            .unwrap_or(image::metadata::Orientation::NoTransforms),
        width: width.try_into()?,
        height: height.try_into()?,
        pixels,
    };
    Ok((output, [w.try_into()?, h.try_into()?]))
}

/// Pre-validated context for streaming sparse-preview PPG directly from decoded
/// sensor row bands without allocating a full-frame raw sensor buffer.
pub(crate) struct StreamingPreview {
    matrix: [[f32; 3]; 3],
    wb: [f32; 4],
    orientation: image::metadata::Orientation,
    pub(crate) stride: usize,
    pub(crate) ox: usize,
    pub(crate) oy: usize,
    pub(crate) aw: usize,
    pub(crate) ah: usize,
    pub(crate) crop_x: usize,
    pub(crate) crop_y: usize,
    pub(crate) crop_w: usize,
    pub(crate) crop_h: usize,
    pub(crate) step: usize,
    pub(crate) out_w: usize,
    pub(crate) out_h: usize,
    black: [[f32; 2]; 2],
    range: [[f32; 2]; 2],
    pat: [[usize; 2]; 2],
    uniform_lut: Option<Vec<f32>>,
}

impl StreamingPreview {
    pub(crate) fn new(raw: &RawImage, edge: u32, max_sample: u16) -> Option<Self> {
        let matrix = camera_matrix(raw)?;
        let sensor_rect = Rect::new(Point::new(0, 0), raw.dim());
        let active = raw.active_area.unwrap_or(sensor_rect);
        let crop = raw.crop_area.unwrap_or(active);
        if !contains(sensor_rect, active) || !contains(active, crop) {
            return None;
        }
        if active.d.w < 8 || active.d.h < 8 {
            return None;
        }
        let crop = crop.adapt(&active);
        let (w, h) = (crop.d.w, crop.d.h);
        let step = w.max(h).div_ceil(edge.max(1) as usize);
        if step <= 1 {
            return None;
        }
        let RawPhotometricInterpretation::Cfa(cfa) = &raw.photometric else {
            return None;
        };
        let cfa_roi = cfa.cfa.shift(active.p.x, active.p.y);
        let pat = [
            [cfa_roi.color_at(0, 0), cfa_roi.color_at(0, 1)],
            [cfa_roi.color_at(1, 0), cfa_roi.color_at(1, 1)],
        ];
        let raw_bl = raw.blacklevel.as_bayer_array();
        let raw_wl = raw.whitelevel.as_bayer_array();
        let mut black = [[0.0f32; 2]; 2];
        let mut range = [[1.0f32; 2]; 2];
        for ay in 0..2 {
            for ax in 0..2 {
                let k = (((active.p.y + ay) & 1) << 1) | ((active.p.x + ax) & 1);
                black[ay][ax] = raw_bl[k];
                range[ay][ax] = raw_wl[k] - raw_bl[k];
                if !black[ay][ax].is_finite() || !range[ay][ax].is_finite() || range[ay][ax] <= 0.0
                {
                    return None;
                }
            }
        }
        let uniform = black[0][0] == black[0][1]
            && black[0][0] == black[1][0]
            && black[0][0] == black[1][1]
            && range[0][0] == range[0][1]
            && range[0][0] == range[1][0]
            && range[0][0] == range[1][1];
        let uniform_lut = if uniform {
            let needed = (usize::from(max_sample) + 1).next_power_of_two().max(4096);
            if needed <= 65536 {
                Some(
                    (0..needed)
                        .map(|v| scale_scalar(v as f32, black[0][0], range[0][0]))
                        .collect::<Vec<_>>(),
                )
            } else {
                None
            }
        } else {
            None
        };
        Some(Self {
            matrix,
            wb: raw.wb_coeffs,
            orientation: image::metadata::Orientation::from_exif(raw.orientation.to_u16() as u8)
                .unwrap_or(image::metadata::Orientation::NoTransforms),
            stride: raw.width,
            ox: active.p.x,
            oy: active.p.y,
            aw: active.d.w,
            ah: active.d.h,
            crop_x: crop.p.x,
            crop_y: crop.p.y,
            crop_w: w,
            crop_h: h,
            step,
            out_w: w.div_ceil(step),
            out_h: h.div_ceil(step),
            black,
            range,
            pat,
            uniform_lut,
        })
    }

    /// Required full-sensor row range `[sy_start, sy_end)` for output preview rows `[out_y0, out_y1)`.
    pub(crate) fn sensor_row_range(&self, out_y0: usize, out_y1: usize) -> (usize, usize) {
        let r_first = self.crop_y + out_y0 * self.step;
        let r_last = self.crop_y + (out_y1 - 1) * self.step;
        let r_start = r_first.saturating_sub(3);
        let r_end = (r_last + 4).min(self.ah);
        (self.oy + r_start, self.oy + r_end)
    }

    /// Develop output preview rows `[out_y0, out_y1)` from a contiguous sensor slab
    /// starting at full-sensor row `slab_base_sy`. Matches `develop_owned` bit-for-bit.
    pub(crate) fn develop_band(
        &self,
        slab: &[u16],
        slab_base_sy: usize,
        out_y0: usize,
        out_y1: usize,
        dst_band: &mut [[f32; 3]],
    ) {
        let matrix = &self.matrix;
        let wb = self.wb;
        let calibrate = |p: [f32; 3]| {
            let balanced = [p[0] * wb[0], p[1] * wb[1], p[2] * wb[2]];
            clip_euclidean_norm_avg(&multiply_row1(matrix, &balanced))
        };
        let stride = self.stride;
        let ox = self.ox;
        let oy = self.oy;
        let aw = self.aw;
        let ah = self.ah;
        let pat = self.pat;
        let step = self.step;

        let scaled_at = |r: usize, c: usize| -> f32 {
            let local_sy = (oy + r) - slab_base_sy;
            let v = slab[local_sy * stride + ox + c];
            if let Some(lut) = self.uniform_lut.as_deref() {
                let u = usize::from(v);
                if u < lut.len() {
                    lut[u]
                } else {
                    scale_scalar(f32::from(v), self.black[0][0], self.range[0][0])
                }
            } else {
                scale_scalar(
                    f32::from(v),
                    self.black[r & 1][c & 1],
                    self.range[r & 1][c & 1],
                )
            }
        };
        let border_rgb = |row: usize, col: usize| -> [f32; 3] {
            let mut sum = [(0.0f32, 0usize); 3];
            let y0 = row.saturating_sub(1);
            let y1 = (row + 1).min(ah - 1);
            let x0 = col.saturating_sub(1);
            let x1 = (col + 1).min(aw - 1);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let ch = pat[y & 1][x & 1];
                    sum[ch].0 += scaled_at(y, x);
                    sum[ch].1 += 1;
                }
            }
            let ch = pat[row & 1][col & 1];
            let mut rgb = [0.0f32; 3];
            for c in 0..3 {
                rgb[c] = if c == ch {
                    scaled_at(row, col)
                } else if sum[c].1 > 0 {
                    sum[c].0 / sum[c].1 as f32
                } else {
                    0.0
                };
            }
            rgb
        };
        let border_green = |row: usize, col: usize| -> f32 {
            if pat[row & 1][col & 1] == CFA_G {
                return scaled_at(row, col);
            }
            let mut sum = 0.0f32;
            let mut count = 0usize;
            let y0 = row.saturating_sub(1);
            let y1 = (row + 1).min(ah - 1);
            let x0 = col.saturating_sub(1);
            let x1 = (col + 1).min(aw - 1);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    if pat[y & 1][x & 1] == CFA_G {
                        sum += scaled_at(y, x);
                        count += 1;
                    }
                }
            }
            if count > 0 { sum / count as f32 } else { 0.0 }
        };
        let green_at = |row: usize, col: usize| -> f32 {
            if pat[row & 1][col & 1] == CFA_G {
                return scaled_at(row, col);
            }
            if row < 3 || row >= ah - 3 || col < 3 || col >= aw - 3 {
                return border_green(row, col);
            }
            ppg_green(
                scaled_at(row, col),
                scaled_at(row - 1, col),
                scaled_at(row - 2, col),
                scaled_at(row, col + 1),
                scaled_at(row, col + 2),
                scaled_at(row + 1, col),
                scaled_at(row + 2, col),
                scaled_at(row, col - 1),
                scaled_at(row, col - 2),
            )
        };
        let ppg_generic = |row: usize, col: usize| -> [f32; 3] {
            if row < 3 || row >= ah - 3 || col < 3 || col >= aw - 3 {
                return border_rgb(row, col);
            }
            let ch = pat[row & 1][col & 1];
            if ch == CFA_G {
                let h_ch = pat[row & 1][(col + 1) & 1];
                let v_ch = pat[(row + 1) & 1][col & 1];
                let g_x = scaled_at(row, col);
                let mut rgb = [0.0f32; 3];
                rgb[CFA_G] = g_x;
                rgb[h_ch] = hue_transit(
                    green_at(row, col - 1),
                    g_x,
                    green_at(row, col + 1),
                    scaled_at(row, col - 1),
                    scaled_at(row, col + 1),
                );
                rgb[v_ch] = hue_transit(
                    green_at(row - 1, col),
                    g_x,
                    green_at(row + 1, col),
                    scaled_at(row - 1, col),
                    scaled_at(row + 1, col),
                );
                rgb
            } else {
                let y_ch = if ch == CFA_R { CFA_B } else { CFA_R };
                let x_center = scaled_at(row, col);
                let g_center = green_at(row, col);
                let y_ne_1 = scaled_at(row - 1, col + 1);
                let y_sw_1 = scaled_at(row + 1, col - 1);
                let g_ne_1 = green_at(row - 1, col + 1);
                let g_sw_1 = green_at(row + 1, col - 1);
                let y_nw_1 = scaled_at(row - 1, col - 1);
                let y_se_1 = scaled_at(row + 1, col + 1);
                let g_nw_1 = green_at(row - 1, col - 1);
                let g_se_1 = green_at(row + 1, col + 1);
                let ne = (y_ne_1 - y_sw_1).abs()
                    + (scaled_at(row - 2, col + 2) - x_center).abs()
                    + (x_center - scaled_at(row + 2, col - 2)).abs()
                    + (g_ne_1 - g_center).abs()
                    + (g_center - g_sw_1).abs();
                let nw = (y_nw_1 - y_se_1).abs()
                    + (scaled_at(row - 2, col - 2) - x_center).abs()
                    + (x_center - scaled_at(row + 2, col + 2)).abs()
                    + (g_nw_1 - g_center).abs()
                    + (g_center - g_se_1).abs();
                let mut rgb = [0.0f32; 3];
                rgb[ch] = x_center;
                rgb[CFA_G] = g_center;
                let (g1, g3, y1, y3) = if ne < nw {
                    (g_ne_1, g_sw_1, y_ne_1, y_sw_1)
                } else {
                    (g_nw_1, g_se_1, y_nw_1, y_se_1)
                };
                rgb[y_ch] = hue_transit(g1, g_center, g3, y1, y3);
                rgb
            }
        };

        if let Some(lut) = self.uniform_lut.as_deref() {
            let mask = lut.len() - 1;
            let lookup = |v: u16| -> f32 { lut[usize::from(v) & mask] };
            for (local_y, row) in dst_band.chunks_exact_mut(self.out_w).enumerate() {
                let out_y = out_y0 + local_y;
                if out_y >= out_y1 {
                    break;
                }
                let r = self.crop_y + out_y * step;
                if r < 4 || r >= ah - 4 {
                    let mut c = self.crop_x;
                    for dst in row.iter_mut() {
                        *dst = calibrate(ppg_generic(r, c));
                        c += step;
                    }
                    continue;
                }
                let row_slice = |ry: usize| {
                    let start = ((oy + ry) - slab_base_sy) * stride + ox;
                    &slab[start..start + aw]
                };
                let rm3 = row_slice(r - 3);
                let rm2 = row_slice(r - 2);
                let rm1 = row_slice(r - 1);
                let r0s = row_slice(r);
                let rp1 = row_slice(r + 1);
                let rp2 = row_slice(r + 2);
                let rp3 = row_slice(r + 3);
                let row_p = r & 1;
                let g_col_parity = usize::from(pat[row_p][1] == CFA_G);
                let non_g_ch = pat[row_p][1 - g_col_parity];
                let opp_ch = if non_g_ch == CFA_R { CFA_B } else { CFA_R };

                let mut c = self.crop_x;
                for dst in row.iter_mut() {
                    if c < 4 || c >= aw - 4 {
                        *dst = calibrate(ppg_generic(r, c));
                        c += step;
                        continue;
                    }
                    let rgb = if (c & 1) == g_col_parity {
                        let gx = lookup(r0s[c]);
                        let lw = lookup(r0s[c - 1]);
                        let le = lookup(r0s[c + 1]);
                        let ln = lookup(rm1[c]);
                        let ls = lookup(rp1[c]);
                        let g_w = ppg_green(
                            lw,
                            lookup(rm1[c - 1]),
                            lookup(rm2[c - 1]),
                            gx,
                            le,
                            lookup(rp1[c - 1]),
                            lookup(rp2[c - 1]),
                            lookup(r0s[c - 2]),
                            lookup(r0s[c - 3]),
                        );
                        let g_e = ppg_green(
                            le,
                            lookup(rm1[c + 1]),
                            lookup(rm2[c + 1]),
                            lookup(r0s[c + 2]),
                            lookup(r0s[c + 3]),
                            lookup(rp1[c + 1]),
                            lookup(rp2[c + 1]),
                            gx,
                            lw,
                        );
                        let g_n = ppg_green(
                            ln,
                            lookup(rm2[c]),
                            lookup(rm3[c]),
                            lookup(rm1[c + 1]),
                            lookup(rm1[c + 2]),
                            gx,
                            ls,
                            lookup(rm1[c - 1]),
                            lookup(rm1[c - 2]),
                        );
                        let g_s = ppg_green(
                            ls,
                            gx,
                            ln,
                            lookup(rp1[c + 1]),
                            lookup(rp1[c + 2]),
                            lookup(rp2[c]),
                            lookup(rp3[c]),
                            lookup(rp1[c - 1]),
                            lookup(rp1[c - 2]),
                        );
                        let mut p = [0.0f32; 3];
                        p[CFA_G] = gx;
                        p[non_g_ch] = hue_transit(g_w, gx, g_e, lw, le);
                        p[opp_ch] = hue_transit(g_n, gx, g_s, ln, ls);
                        p
                    } else {
                        let x_center = lookup(r0s[c]);
                        let gn1 = lookup(rm1[c]);
                        let gs1 = lookup(rp1[c]);
                        let ge1 = lookup(r0s[c + 1]);
                        let gw1 = lookup(r0s[c - 1]);
                        let g_center = ppg_green(
                            x_center,
                            gn1,
                            lookup(rm2[c]),
                            ge1,
                            lookup(r0s[c + 2]),
                            gs1,
                            lookup(rp2[c]),
                            gw1,
                            lookup(r0s[c - 2]),
                        );
                        let y_ne_1 = lookup(rm1[c + 1]);
                        let y_sw_1 = lookup(rp1[c - 1]);
                        let y_nw_1 = lookup(rm1[c - 1]);
                        let y_se_1 = lookup(rp1[c + 1]);
                        let g_ne_1 = ppg_green(
                            y_ne_1,
                            lookup(rm2[c + 1]),
                            lookup(rm3[c + 1]),
                            lookup(rm1[c + 2]),
                            lookup(rm1[c + 3]),
                            ge1,
                            y_se_1,
                            gn1,
                            y_nw_1,
                        );
                        let g_sw_1 = ppg_green(
                            y_sw_1,
                            gw1,
                            y_nw_1,
                            gs1,
                            y_se_1,
                            lookup(rp2[c - 1]),
                            lookup(rp3[c - 1]),
                            lookup(rp1[c - 2]),
                            lookup(rp1[c - 3]),
                        );
                        let g_nw_1 = ppg_green(
                            y_nw_1,
                            lookup(rm2[c - 1]),
                            lookup(rm3[c - 1]),
                            gn1,
                            y_ne_1,
                            gw1,
                            y_sw_1,
                            lookup(rm1[c - 2]),
                            lookup(rm1[c - 3]),
                        );
                        let g_se_1 = ppg_green(
                            y_se_1,
                            ge1,
                            y_ne_1,
                            lookup(rp1[c + 2]),
                            lookup(rp1[c + 3]),
                            lookup(rp2[c + 1]),
                            lookup(rp3[c + 1]),
                            gs1,
                            y_sw_1,
                        );
                        let ne = (y_ne_1 - y_sw_1).abs()
                            + (lookup(rm2[c + 2]) - x_center).abs()
                            + (x_center - lookup(rp2[c - 2])).abs()
                            + (g_ne_1 - g_center).abs()
                            + (g_center - g_sw_1).abs();
                        let nw = (y_nw_1 - y_se_1).abs()
                            + (lookup(rm2[c - 2]) - x_center).abs()
                            + (x_center - lookup(rp2[c + 2])).abs()
                            + (g_nw_1 - g_center).abs()
                            + (g_center - g_se_1).abs();
                        let mut p = [0.0f32; 3];
                        p[non_g_ch] = x_center;
                        p[CFA_G] = g_center;
                        let (g1, g3, y1, y3) = if ne < nw {
                            (g_ne_1, g_sw_1, y_ne_1, y_sw_1)
                        } else {
                            (g_nw_1, g_se_1, y_nw_1, y_se_1)
                        };
                        p[opp_ch] = hue_transit(g1, g_center, g3, y1, y3);
                        p
                    };
                    *dst = calibrate(rgb);
                    c += step;
                }
            }
        } else {
            for (local_y, row) in dst_band.chunks_exact_mut(self.out_w).enumerate() {
                let out_y = out_y0 + local_y;
                if out_y >= out_y1 {
                    break;
                }
                let r = self.crop_y + out_y * step;
                let mut c = self.crop_x;
                for dst in row.iter_mut() {
                    *dst = calibrate(ppg_generic(r, c));
                    c += step;
                }
            }
        }
    }

    pub(crate) fn finish(self, pixels: super::PreviewBuf) -> Result<(LinearRgb, [u32; 2])> {
        Ok((
            LinearRgb {
                orientation: self.orientation,
                width: self.out_w.try_into()?,
                height: self.out_h.try_into()?,
                pixels: pixels.into_linear_pixels(),
            },
            [self.crop_w.try_into()?, self.crop_h.try_into()?],
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_area_guards_against_wrapping_and_empty_rectangles() {
        use rawler::imgop::Dim2;
        let rect = |x, w| Rect::new(Point::new(x, 7), Dim2::new(w, 20));
        let area = rect(4, 100);
        assert!(contains(area, area) && contains(area, rect(5, 99)));
        for invalid in [rect(3, 10), rect(5, 100), rect(4, 0), rect(usize::MAX, 4)] {
            assert!(!contains(area, invalid));
        }
    }

    #[test]
    #[ignore = "requires local Nikon RAW samples"]
    fn matches_reference_developer() {
        let root = std::env::var_os("NEFKON_RAW_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples")
            });
        let mut count = 0;
        for file in std::fs::read_dir(root).unwrap() {
            let path = file.unwrap().path();
            if !crate::decode::is_raw(&path) {
                continue;
            }
            let Ok(raw) = crate::decode::sensor(&path) else {
                continue;
            };
            if camera_matrix(&raw).is_none() {
                continue;
            }
            count += 1;
            let original = develop(&raw).unwrap();
            for edge in [Some(2048), None] {
                let (got, dimensions) = develop_owned(raw.clone(), edge).unwrap();
                assert_eq!(dimensions, [original.width, original.height]);
                let small = edge.map(|n| original.preview(n));
                let want = small.as_ref().unwrap_or(&original);
                assert_eq!(
                    (got.width, got.height, got.orientation),
                    (want.width, want.height, want.orientation)
                );
                assert_eq!(got.pixels.len(), want.pixels.len());
                let diff = got
                    .pixels
                    .iter()
                    .zip(want.pixels.iter())
                    .position(|(a, b)| a != b);
                assert_eq!(diff, None, "{path:?} {edge:?}");
            }
        }
        println!("Compared full and preview pixels for {count} RAW files");
        assert!(count > 0);
    }
}
