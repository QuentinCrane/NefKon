//! Bounded canonical freehand paths. A stroke is one mask component;
//! every segment contributes to a single soft union before mask algebra.
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
pub const MAX_STROKE_POINTS: usize = 128;
pub const MAX_POOL_POINTS: usize = 512;
pub const MAX_RAW_STROKE_POINTS: usize = 4096;
pub type StrokePoint = [u16; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StrokePool {
    points: [StrokePoint; MAX_POOL_POINTS],
    len: u16,
}
impl Default for StrokePool {
    fn default() -> Self {
        Self {
            points: [[0; 2]; MAX_POOL_POINTS],
            len: 0,
        }
    }
}
impl StrokePool {
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn len(&self) -> usize {
        self.len as usize
    }
    pub(super) fn slice(&self, first: u16, count: u16) -> Option<&[StrokePoint]> {
        self.points[..self.len()].get(first as usize..first as usize + count as usize)
    }
    pub(super) fn append(&mut self, points: &[StrokePoint]) -> Option<u16> {
        let first = self.len();
        let end = first.checked_add(points.len())?;
        self.points.get_mut(first..end)?.copy_from_slice(points);
        self.len = end as u16;
        Some(first as u16)
    }
    pub(super) fn remove(&mut self, first: u16, count: u16) {
        let first = first as usize;
        let count = count as usize;
        let end = first + count;
        let total = self.len();
        if end > total {
            return;
        }
        self.points.copy_within(end..total, first);
        self.points[total - count..total].fill([0; 2]);
        self.len -= count as u16;
    }
}
impl Serialize for StrokePool {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut encoded = String::with_capacity(self.len() * 8);
        for &[x, y] in &self.points[..self.len()] {
            for b in x.to_le_bytes().into_iter().chain(y.to_le_bytes()) {
                encoded.push(HEX[(b >> 4) as usize] as char);
                encoded.push(HEX[(b & 15) as usize] as char);
            }
        }
        s.serialize_str(&encoded)
    }
}
impl<'de> Deserialize<'de> for StrokePool {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let encoded = String::deserialize(d)?;
        if encoded.len() > MAX_POOL_POINTS * 8 || !encoded.len().is_multiple_of(8) {
            return Err(D::Error::custom("invalid stroke pool length"));
        }
        fn nibble(b: u8) -> Option<u8> {
            match b {
                b'0'..=b'9' => Some(b - b'0'),
                b'a'..=b'f' => Some(b - b'a' + 10),
                _ => None,
            }
        }
        let mut pool = Self::default();
        for chunk in encoded.as_bytes().as_chunks::<8>().0 {
            let mut bytes = [0; 4];
            for (i, p) in chunk.as_chunks::<2>().0.iter().enumerate() {
                let a = nibble(p[0]).ok_or_else(|| D::Error::custom("invalid stroke pool hex"))?;
                let b = nibble(p[1]).ok_or_else(|| D::Error::custom("invalid stroke pool hex"))?;
                bytes[i] = a * 16 + b;
            }
            pool.append(&[[
                u16::from_le_bytes([bytes[0], bytes[1]]),
                u16::from_le_bytes([bytes[2], bytes[3]]),
            ]])
            .ok_or_else(|| D::Error::custom("stroke pool full"))?;
        }
        Ok(pool)
    }
}
/// Quantize normalized EXIF-oriented source coordinates.
pub fn quantize_stroke_point(p: [f32; 2]) -> Option<StrokePoint> {
    if !p.into_iter().all(|v| (0.0..=1.0).contains(&v)) {
        return None;
    }
    Some(p.map(|v| (v * 65535.).round() as u16))
}
pub fn stroke_point(p: StrokePoint) -> [f32; 2] {
    p.map(|v| f32::from(v) / 65535.)
}

/// RDP in short-axis image coordinates: at most 15% brush radius
/// centerline deviation, first and last samples retained. Capacity failure
/// is explicit: never silently cut off a gesture.
pub fn simplify_stroke_points(
    points: &[StrokePoint],
    aspect: f32,
    radius: f32,
    capacity: usize,
) -> Option<Vec<StrokePoint>> {
    if points.is_empty()
        || points.len() > MAX_RAW_STROKE_POINTS
        || !aspect.is_finite()
        || aspect <= 0.
        || !(0.001..=0.5).contains(&radius)
    {
        return None;
    }
    let limit = capacity.min(MAX_STROKE_POINTS);
    if limit == 0 {
        return None;
    }
    let mut raw = points.to_vec();
    raw.dedup();
    if raw.len() == 1 {
        return Some(raw);
    }
    if limit < 2 {
        return None;
    }
    let aspect = f64::from(aspect);
    let sx = aspect.max(1.);
    let sy = (1. / aspect).max(1.);
    let projected: Vec<[f64; 2]> = raw
        .iter()
        .map(|p| [f64::from(p[0]) * sx / 65535., f64::from(p[1]) * sy / 65535.])
        .collect();
    for tier in [0.08, 0.12, 0.15] {
        let epsilon = f64::from(radius) * tier;
        let mut chosen = vec![false; raw.len()];
        chosen[0] = true;
        chosen[raw.len() - 1] = true;
        let mut count = 2;
        let mut pending = vec![(0, raw.len() - 1)];
        while let Some((a, b)) = pending.pop() {
            if b - a <= 1 {
                continue;
            }
            let [ax, ay] = projected[a];
            let [bx, by] = projected[b];
            let dx = bx - ax;
            let dy = by - ay;
            let n = dx * dx + dy * dy;
            let mut far = epsilon * epsilon;
            let mut best = None;
            for (i, &[x, y]) in projected.iter().enumerate().take(b).skip(a + 1) {
                let qx = x - ax;
                let qy = y - ay;
                let t = if n > 0. {
                    ((qx * dx + qy * dy) / n).clamp(0., 1.)
                } else {
                    0.
                };
                let ex = qx - dx * t;
                let ey = qy - dy * t;
                let distance = ex * ex + ey * ey;
                if distance > far {
                    far = distance;
                    best = Some(i);
                }
            }
            if let Some(i) = best {
                chosen[i] = true;
                count += 1;
                if count > limit {
                    break;
                }
                pending.push((a, i));
                pending.push((i, b));
            }
        }
        if count <= limit {
            return Some(
                raw.iter()
                    .zip(chosen)
                    .filter_map(|(&p, keep)| keep.then_some(p))
                    .collect(),
            );
        }
    }
    None
}

use super::{feathered, norm, subtract};
const GRID: usize = 16;
#[derive(Clone, Copy)]
struct Segment {
    a: [f32; 2],
    d: [f32; 2],
    n: f32,
    bounds: [f32; 4],
}
pub(super) struct PreparedStroke {
    segments: Vec<Segment>,
    bins: Option<Box<[Vec<u8>; GRID * GRID]>>,
    pub(super) bounds: [f32; 4],
    radius_squared: f32,
    feather: f32,
    flow: f32,
}
impl PreparedStroke {
    pub(super) fn new(
        points: &[StrokePoint],
        radius: f32,
        feather: f32,
        flow: f32,
        sx: f32,
        sy: f32,
    ) -> Self {
        let mut segments = Vec::with_capacity(points.len().max(1));
        let mut bounds = [1f32, 1., 0., 0.];
        let mut bins = (points.len() > 9)
            .then(|| Box::new(std::array::from_fn::<_, { GRID * GRID }, _>(|_| Vec::new())));
        for i in 0..points.len().saturating_sub(1).max(1) {
            let start = stroke_point(points[i]);
            let end = stroke_point(points[(i + 1).min(points.len() - 1)]);
            let a = [start[0] * sx, start[1] * sy];
            let b = [end[0] * sx, end[1] * sy];
            let d = subtract(b, a);
            let bb = [
                a[0].min(b[0]) - radius,
                a[1].min(b[1]) - radius,
                a[0].max(b[0]) + radius,
                a[1].max(b[1]) + radius,
            ];
            let normalized = [
                bb[0] / sx - 1e-6,
                bb[1] / sy - 1e-6,
                bb[2] / sx + 1e-6,
                bb[3] / sy + 1e-6,
            ];
            bounds = [
                bounds[0].min(normalized[0]),
                bounds[1].min(normalized[1]),
                bounds[2].max(normalized[2]),
                bounds[3].max(normalized[3]),
            ];
            if let Some(bins) = &mut bins {
                let cell = |v: f32| ((v * GRID as f32).floor() as i32).clamp(0, GRID as i32 - 1);
                let x0 = (cell(normalized[0]) - 1).max(0) as usize;
                let y0 = (cell(normalized[1]) - 1).max(0) as usize;
                let x1 = (cell(normalized[2]) + 1).min(GRID as i32 - 1) as usize;
                let y1 = (cell(normalized[3]) + 1).min(GRID as i32 - 1) as usize;
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        bins[y * GRID + x].push(i as u8);
                    }
                }
            }
            segments.push(Segment {
                a,
                d,
                n: norm(d),
                bounds: bb,
            });
        }
        Self {
            segments,
            bins,
            bounds,
            radius_squared: radius * radius,
            feather,
            flow,
        }
    }
    #[inline]
    fn alpha(&self, segment: &Segment, p: [f32; 2]) -> f32 {
        let [x0, y0, x1, y1] = segment.bounds;
        if p[0] < x0 || p[0] > x1 || p[1] < y0 || p[1] > y1 {
            return 0.;
        }
        let q = subtract(p, segment.a);
        let d = segment.d;
        let t = if segment.n > 0. {
            ((q[0] * d[0] + q[1] * d[1]) / segment.n).clamp(0., 1.)
        } else {
            0.
        };
        let squared = norm([q[0] - d[0] * t, q[1] - d[1] * t]) / self.radius_squared;
        if squared > 1. {
            0.
        } else {
            feathered(squared.sqrt(), self.feather) * self.flow
        }
    }
    pub(super) fn sample(&self, point: [f32; 2], sx: f32, sy: f32) -> f32 {
        if self.flow == 0.
            || point[0] < self.bounds[0]
            || point[1] < self.bounds[1]
            || point[0] > self.bounds[2]
            || point[1] > self.bounds[3]
        {
            return 0.;
        }
        let p = [point[0] * sx, point[1] * sy];
        let mut a = 0f32;
        if let Some(bins) = &self.bins {
            let x = ((point[0] * GRID as f32) as usize).min(GRID - 1);
            let y = ((point[1] * GRID as f32) as usize).min(GRID - 1);
            for &i in &bins[y * GRID + x] {
                a = a.max(self.alpha(&self.segments[i as usize], p));
                if a >= self.flow {
                    return a;
                }
            }
        } else {
            for segment in &self.segments {
                a = a.max(self.alpha(segment, p));
                if a >= self.flow {
                    return a;
                }
            }
        }
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::Edits,
        masks::{MaskAdjustments, MaskOp, MaskShape, MaskStack},
    };
    fn path() -> Vec<StrokePoint> {
        (0..40)
            .map(|i| {
                let x = 0.05 + i as f32 * 0.022;
                quantize_stroke_point([x, 0.5 + (x * 16.).sin() * 0.22]).unwrap()
            })
            .collect()
    }
    #[test]
    fn prepared_stroke_matches_independent_capsule_union() {
        let path = path();
        for aspect in [0.57f32, 1., 1.5, 3.7] {
            let sx = aspect.max(1.);
            let sy = (1. / aspect).max(1.);
            for (radius, feather, flow) in [(0.015, 0.6, 0.8), (0.08, 0., 0.42), (0.25, 1., 1.)] {
                let cb = PreparedStroke::new(&path, radius, feather, flow, sx, sy);
                for y in 0..103 {
                    for x in 0..167 {
                        let p = [x as f32 / 166., y as f32 / 102.];
                        let legacy = path
                            .windows(2)
                            .map(|pair| {
                                MaskShape::Brush {
                                    start: stroke_point(pair[0]),
                                    end: stroke_point(pair[1]),
                                    radius,
                                    feather,
                                    flow,
                                }
                                .weight(p, [0.; 3], aspect)
                            })
                            .fold(0f32, f32::max);
                        assert_eq!(cb.sample(p, sx, sy), legacy, "{p:?} aspect={aspect}");
                    }
                }
            }
        }
    }
    #[test]
    fn pool_round_trip_delete_and_reject_bad_ranges() {
        let mut stack = MaskStack::default();
        let l = stack.add_layer().unwrap();
        let other = stack.add_layer().unwrap();
        let p = path();
        stack.push_stroke(l, MaskOp::Add, &p, 0.1, 0.5, 1.).unwrap();
        stack
            .push_stroke(other, MaskOp::Subtract, &p[..2], 0.2, 0.3, 0.8)
            .unwrap();
        stack
            .push_stroke(l, MaskOp::Intersect, &p[..4], 0.1, 0.5, 1.)
            .unwrap();
        assert!(stack.valid());
        assert_eq!(stack.stroke_pool.len(), 46);
        let toml = toml::to_string(&stack).unwrap();
        assert_eq!(toml::from_str::<MaskStack>(&toml).unwrap(), stack);
        assert!(toml.contains("stroke_pool = "));
        assert!(
            !toml::to_string(&MaskStack::default())
                .unwrap()
                .contains("stroke_pool")
        );
        let mut invalid = stack;
        if let MaskShape::Stroke { first, .. } = &mut invalid.components[1].shape {
            *first += 1;
        }
        assert!(!invalid.valid());
        let before = stack;
        assert!(
            stack
                .push_component(l, MaskOp::Add, stack.components[0].shape)
                .is_none()
        );
        assert_eq!(stack, before);
        stack.remove_component(1);
        assert!(stack.valid());
        assert_eq!(stack.stroke_pool.len(), 44);
        if let MaskShape::Stroke { first, count, .. } = stack.components[1].shape {
            assert_eq!(first, 40);
            assert_eq!(stack.stroke_points(first, count).unwrap(), &p[..4]);
        } else {
            panic!();
        }
        stack.remove_layer(l);
        assert!(stack.stroke_pool.is_empty());
        assert!(stack.valid());
        assert_eq!(stack.count, 0);
    }
    #[test]
    fn complete_stroke_algebra_is_one_operation_and_copyable() {
        let mut stack = MaskStack::default();
        let l = stack.add_layer().unwrap();
        stack.layers[l].adjustments = MaskAdjustments {
            ev: 1.,
            ..Default::default()
        };
        stack
            .push_component(
                l,
                MaskOp::Add,
                MaskShape::Linear {
                    start: [0., 0.5],
                    end: [0.001, 0.5],
                },
            )
            .unwrap();
        let points = [[30000, 20000], [30000, 40000], [50000, 40000]];
        let radius = 0.04;
        let flow = 0.5;
        let feather = 0.;
        let p = stroke_point(points[1]);
        stack
            .push_stroke(l, MaskOp::Intersect, &points, radius, feather, flow)
            .unwrap();
        assert_eq!(stack.weight(l, p, [0.; 3], 1.), 0.5);
        stack.components[1].operation = MaskOp::Subtract;
        // Both segments meet at p but the eraser receives its union once.
        assert_eq!(stack.weight(l, p, [0.; 3], 1.), 0.5);
        let e = Edits {
            masks: stack,
            ..Default::default()
        };
        assert_eq!(e.effective().masks, stack);
        assert_eq!(stack.count, 2);
        let dab = [[50000, 50000]];
        stack
            .push_stroke(l, MaskOp::Add, &dab, 0.1, 0., 1.)
            .unwrap();
        assert_eq!(stack.weight(l, stroke_point(dab[0]), [0.; 3], 1.), 1.);
    }
    #[test]
    fn simplification_conserves_endpoints_and_rejects_overcapacity() {
        let line: Vec<_> = (0..1000).map(|i| [i * 60, 20000]).collect();
        assert_eq!(
            simplify_stroke_points(&line, 1.5, 0.02, 2).unwrap(),
            vec![line[0], line[999]]
        );
        let p = path();
        let result = simplify_stroke_points(&p, 1.5, 0.05, 128).unwrap();
        assert_eq!(result[0], p[0]);
        assert_eq!(result.last(), p.last());
        assert!(simplify_stroke_points(&p, 1.5, 0.001, 2).is_none());
        assert_eq!(
            simplify_stroke_points(&p[..1], 0.5, 0.02, 1).unwrap(),
            p[..1]
        );
    }

    #[test]
    #[ignore = "writes fixtures to an explicitly selected local QA directory"]
    fn actual_android_freehand_recipe_interop() {
        use crate::recipe::{decode_toml, encode_toml};
        use std::{fs, path::PathBuf};
        let folder = PathBuf::from(
            std::env::var_os("NEFKON_STROKE_INTEROP_DIR").expect("local isolated directory"),
        );
        let mut stack = MaskStack::default();
        let l = stack.add_layer().unwrap();
        let l2 = stack.add_layer().unwrap();
        stack.layers[l].adjustments.ev = 0.4;
        stack.layers[l2].adjustments.warmth = 0.18;
        stack
            .push_component(
                l,
                MaskOp::Add,
                MaskShape::Brush {
                    start: [0.2, 0.25],
                    end: [0.8, 0.55],
                    radius: 0.16,
                    feather: 0.6,
                    flow: 0.9,
                },
            )
            .unwrap();
        stack
            .push_stroke(l, MaskOp::Add, &[[45000, 32000]], 0.12, 0.4, 0.8)
            .unwrap();
        stack
            .push_stroke(
                l,
                MaskOp::Intersect,
                &[[10000, 12000], [30000, 30000], [52000, 21000]],
                0.1,
                0.45,
                0.75,
            )
            .unwrap();
        stack
            .push_stroke(
                l2,
                MaskOp::Add,
                &[[5000, 5000], [58000, 58000]],
                0.2,
                0.65,
                1.,
            )
            .unwrap();
        stack
            .push_stroke(
                l2,
                MaskOp::Subtract,
                &[[20000, 35000], [40000, 25000], [50000, 31000]],
                0.06,
                0.2,
                0.55,
            )
            .unwrap();
        let edits = Edits {
            masks: stack,
            ..Default::default()
        };
        let encoded = encode_toml(edits).unwrap();
        assert_eq!(decode_toml(&encoded).unwrap(), edits);
        let target = folder.join("desktop-stroke.toml");
        if target.exists() {
            assert_eq!(fs::read(&target).unwrap(), encoded);
        } else {
            fs::write(&target, &encoded).unwrap();
        }
        let incoming = folder.join("android-stroke.toml");
        if incoming.exists() {
            let e = decode_toml(&fs::read(&incoming).unwrap()).unwrap();
            assert!(e.masks.valid());
            assert!(e.masks.stroke_pool.len() >= 4);
            let encoded = encode_toml(e).unwrap();
            assert_eq!(decode_toml(&encoded).unwrap(), e);
            fs::write(folder.join("rust-android-stroke.toml"), encoded).unwrap();
        }
        let roundtrip = folder.join("android-desktop-stroke.toml");
        if roundtrip.exists() {
            assert_eq!(decode_toml(&fs::read(roundtrip).unwrap()).unwrap(), edits);
        }
        println!(
            "freehand contract fixture: stack={} bytes, edits={} bytes, {} points",
            std::mem::size_of::<MaskStack>(),
            std::mem::size_of::<Edits>(),
            stack.stroke_pool.len()
        );
    }
}
