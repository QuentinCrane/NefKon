//! Independent, non-destructive local masks in EXIF-oriented, pre-crop image space.
//! No raster-sized allocations. Shapes and adjustments are bounded so recipes,
//! undo snapshots and background render messages stay Copy and predictable.
use crate::{
    Result, Rgb16,
    mask_assets::{MaskAsset, MaskAssets},
};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

mod stroke;
pub use stroke::{StrokePoint, StrokePool, MAX_RAW_STROKE_POINTS, MAX_STROKE_POINTS, MAX_POOL_POINTS, quantize_stroke_point, simplify_stroke_points, stroke_point};
use stroke::PreparedStroke;

pub const MAX_LAYERS: usize = 4;
pub const MAX_COMPONENTS: usize = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaskOp {
    #[default]
    Add,
    Subtract,
    Intersect,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MaskShape {
    /// Zero at start, full at end; distance follows the actual image aspect.
    Linear { start: [f32; 2], end: [f32; 2] },
    /// Horizontal and vertical radii are fractions of the respective image axes.
    Radial {
        center: [f32; 2],
        radii: [f32; 2],
        feather: f32,
    },
    /// A continuous capsule from start to end; radius is a fraction of the shorter axis.
    Brush {
        start: [f32; 2],
        end: [f32; 2],
        radius: f32,
        feather: f32,
        flow: f32,
    },
    /// One complete freehand gesture referencing a canonical packed point pool.
    Stroke {
        first: u16,
        count: u16,
        radius: f32,
        feather: f32,
        flow: f32,
    },
    /// Display-referred luma from the same base image for all layers.
    Luminance { low: f32, high: f32, feather: f32 },
    /// Euclidean normalized RGB distance, not subject recognition or perceptual Delta E.
    Color {
        target: [f32; 3],
        tolerance: f32,
        feather: f32,
    },
    /// Immutable, source-bound semantic probability raster.
    Raster { content_sha256: [u8; 32] },
}
impl Default for MaskShape {
    fn default() -> Self {
        Self::Linear {
            start: [0., 0.],
            end: [1., 0.],
        }
    }
}
fn unit(v: f32) -> bool {
    (0.0..=1.0).contains(&v)
}
fn point_valid(p: [f32; 2]) -> bool {
    p.into_iter().all(unit)
}
fn norm([x, y]: [f32; 2]) -> f32 {
    x * x + y * y
}
fn subtract([x, y]: [f32; 2], [a, b]: [f32; 2]) -> [f32; 2] {
    [x - a, y - b]
}
fn smooth(v: f32) -> f32 {
    let t = v.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn feathered(distance: f32, feather: f32) -> f32 {
    if distance > 1. {
        0.
    } else if feather <= 0. {
        1.
    } else {
        smooth((1. - distance) / feather)
    }
}
fn luminance(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}
impl MaskShape {
    pub fn valid(self) -> bool {
        match self {
            Self::Linear { start, end } => {
                point_valid(start) && point_valid(end) && norm(subtract(start, end)) >= 0.000001
            }
            Self::Radial {
                center,
                radii,
                feather,
            } => {
                point_valid(center)
                    && radii.into_iter().all(|x| (0.001..=2.).contains(&x))
                    && unit(feather)
            }
            Self::Brush {
                start,
                end,
                radius,
                feather,
                flow,
            } => {
                point_valid(start)
                    && point_valid(end)
                    && (0.001..=0.5).contains(&radius)
                    && unit(feather)
                    && unit(flow)
            }
            Self::Stroke { first, count, radius, feather, flow } => {
                (1..=MAX_STROKE_POINTS).contains(&(count as usize))
                    && usize::from(first) + usize::from(count) <= MAX_POOL_POINTS
                    && (0.001..=0.5).contains(&radius)
                    && unit(feather) && unit(flow)
            }
            Self::Luminance { low, high, feather } => {
                unit(low) && unit(high) && low <= high && unit(feather)
            }
            Self::Color {
                target,
                tolerance,
                feather,
            } => target.into_iter().all(unit) && (0.001..=1.).contains(&tolerance) && unit(feather),
            Self::Raster { content_sha256 } => content_sha256 != [0; 32],
        }
    }
    /// Coordinates are normalized EXIF-oriented image coordinates, before manual
    /// transform/crop. RGB must come from the unmasked globally processed base.
    pub fn weight(self, point: [f32; 2], rgb: [f32; 3], aspect: f32) -> f32 {
        if !self.valid()
            || !point_valid(point)
            || !rgb.into_iter().all(unit)
            || !aspect.is_finite()
            || aspect <= 0.
        {
            return 0.;
        }
        self.sample(point, rgb, aspect.max(1.), (1. / aspect).max(1.))
    }
    fn sample(self, point: [f32; 2], rgb: [f32; 3], sx: f32, sy: f32) -> f32 {
        let scale = |v: [f32; 2]| [v[0] * sx, v[1] * sy];
        match self {
            Self::Linear { start, end } => {
                let a = scale(subtract(point, start));
                let d = scale(subtract(end, start));
                ((a[0] * d[0] + a[1] * d[1]) / norm(d)).clamp(0., 1.)
            }
            Self::Radial {
                center,
                radii,
                feather,
            } => {
                let d = subtract(point, center);
                let squared = norm([d[0] / radii[0], d[1] / radii[1]]);
                if squared > 1. {
                    0.
                } else {
                    feathered(squared.sqrt(), feather)
                }
            }
            Self::Brush {
                start,
                end,
                radius,
                feather,
                flow,
            } => {
                let p = scale(point);
                let a = scale(start);
                let b = scale(end);
                // Avoid expensive segment math outside the capsule bounds.
                if p[0] < a[0].min(b[0]) - radius
                    || p[0] > a[0].max(b[0]) + radius
                    || p[1] < a[1].min(b[1]) - radius
                    || p[1] > a[1].max(b[1]) + radius
                {
                    return 0.;
                }
                let d = subtract(b, a);
                let q = subtract(p, a);
                let n = norm(d);
                let t = if n > 0. {
                    ((q[0] * d[0] + q[1] * d[1]) / n).clamp(0., 1.)
                } else {
                    0.
                };
                let squared = norm([q[0] - d[0] * t, q[1] - d[1] * t]) / (radius * radius);
                if squared > 1. {
                    0.
                } else {
                    feathered(squared.sqrt(), feather) * flow
                }
            }
            Self::Stroke { .. } => 0.,
            Self::Luminance { low, high, feather } => {
                let l = luminance(rgb);
                if l >= low && l <= high {
                    1.
                } else if feather <= 0. {
                    0.
                } else {
                    smooth(1. - (low - l).max(l - high) / feather)
                }
            }
            Self::Color {
                target,
                tolerance,
                feather,
            } => {
                let d = (rgb
                    .into_iter()
                    .zip(target)
                    .map(|(a, b)| (a - b) * (a - b))
                    .sum::<f32>()
                    / 3.)
                    .sqrt();
                feathered(d / tolerance, feather)
            }
            // Standalone geometry API has no assets. The rendering sampler
            // resolves raster references explicitly before entering the kernel.
            Self::Raster { .. } => 0.,
        }
    }
    /// Conservative normalized image bounding rectangle; None means entire image.
    fn bounds(self, sx: f32, sy: f32) -> Option<[f32; 4]> {
        match self {
            Self::Radial { center, radii, .. } => Some([
                center[0] - radii[0],
                center[1] - radii[1],
                center[0] + radii[0],
                center[1] + radii[1],
            ]),
            Self::Brush {
                start, end, radius, ..
            } => Some([
                start[0].min(end[0]) - radius / sx,
                start[1].min(end[1]) - radius / sy,
                start[0].max(end[0]) + radius / sx,
                start[1].max(end[1]) + radius / sy,
            ]),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MaskAdjustments {
    pub ev: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub warmth: f32,
    pub saturation: f32,
}
impl MaskAdjustments {
    pub fn valid(self) -> bool {
        (-3.0..=3.).contains(&self.ev)
            && [
                self.contrast,
                self.highlights,
                self.shadows,
                self.warmth,
                self.saturation,
            ]
            .into_iter()
            .all(|v| (-1.0..=1.).contains(&v))
    }
    fn apply(self, rgb: [f32; 3]) -> [f32; 3] {
        // Same display-referred EV convention as existing local points.
        let l = luminance(rgb);
        let exposure = self.ev + self.shadows * (1. - smooth(l)) + self.highlights * smooth(l);
        let gain = (exposure / 2.2).exp2();
        let mut out = rgb.map(|v| {
            let v = v * gain;
            0.5 + (v - 0.5) * (1. + self.contrast * 0.5)
        });
        if self.warmth != 0. {
            out[0] *= (self.warmth * 0.35).exp2();
            out[2] *= (-self.warmth * 0.35).exp2();
        }
        let l = luminance(out);
        out.map(|v| (l + (v - l) * (1. + self.saturation)).clamp(0., 1.))
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MaskLayer {
    pub active: bool,
    /// Temporarily suppress rendering without removing authored shapes or adjustments.
    pub disabled: bool,
    pub invert: bool,
    pub adjustments: MaskAdjustments,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MaskComponent {
    pub layer: u8,
    pub operation: MaskOp,
    pub shape: MaskShape,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MaskStack {
    pub layers: [MaskLayer; MAX_LAYERS],
    pub components: [MaskComponent; MAX_COMPONENTS],
    pub count: u8,
    #[serde(default, skip_serializing_if = "StrokePool::is_empty")]
    pub stroke_pool: StrokePool,
}
impl MaskStack {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
    pub fn valid(&self) -> bool {
        let n = self.count as usize;
        let mut next = 0usize;
        n <= MAX_COMPONENTS
            && self.layers.iter().all(|l| l.adjustments.valid())
            && self.components[..n].iter().all(|c| {
                if !self.layers.get(c.layer as usize).is_some_and(|l| l.active) || !c.shape.valid() {
                    return false;
                }
                if let MaskShape::Stroke { first, count, .. } = c.shape {
                    if first as usize != next { return false; }
                    next += count as usize;
                }
                true
            })
            && next == self.stroke_pool.len()
            && self.components[n..]
                .iter()
                .all(|c| *c == MaskComponent::default())
    }
    pub fn add_layer(&mut self) -> Option<usize> {
        let i = self.layers.iter().position(|l| !l.active)?;
        self.layers[i] = MaskLayer {
            active: true,
            ..Default::default()
        };
        Some(i)
    }
    pub fn remove_layer(&mut self, index: usize) {
        if index >= MAX_LAYERS {
            return;
        }
        for i in (0..usize::from(self.count).min(MAX_COMPONENTS)).rev() {
            if self.components[i].layer as usize == index {
                self.remove_component(i);
            }
        }
        self.layers[index] = MaskLayer::default();
    }
    pub fn push_component(
        &mut self,
        layer: usize,
        operation: MaskOp,
        shape: MaskShape,
    ) -> Option<usize> {
        if !self.layers.get(layer).is_some_and(|l| l.active)
            || !shape.valid()
            || matches!(shape, MaskShape::Stroke { .. })
            || self.count as usize >= MAX_COMPONENTS
        {
            return None;
        }
        let i = self.count as usize;
        self.components[i] = MaskComponent {
            layer: layer as u8,
            operation,
            shape,
        };
        self.count += 1;
        Some(i)
    }
    pub fn stroke_points(&self, first: u16, count: u16) -> Option<&[StrokePoint]> {
        self.stroke_pool.slice(first, count)
    }

    pub fn push_stroke(
        &mut self,
        layer: usize,
        operation: MaskOp,
        points: &[StrokePoint],
        radius: f32,
        feather: f32,
        flow: f32,
    ) -> Option<usize> {
        if !self.valid() || !self.layers.get(layer).is_some_and(|l| l.active)
            || self.count as usize >= MAX_COMPONENTS
            || !(1..=MAX_STROKE_POINTS).contains(&points.len())
            || self.stroke_pool.len() + points.len() > MAX_POOL_POINTS
        {
            return None;
        }
        let shape = MaskShape::Stroke {
            first: self.stroke_pool.len() as u16,
            count: points.len() as u16,
            radius,
            feather,
            flow,
        };
        if !shape.valid() { return None; }
        self.stroke_pool.append(points)?;
        let i = self.count as usize;
        self.components[i] = MaskComponent { layer: layer as u8, operation, shape };
        self.count += 1;
        Some(i)
    }
    pub fn remove_component(&mut self, index: usize) {
        let n = self.count as usize;
        if n > MAX_COMPONENTS || index >= n {
            return;
        }
        if let MaskShape::Stroke { first, count, .. } = self.components[index].shape {
            self.stroke_pool.remove(first, count);
            for c in &mut self.components[index + 1..n] {
                if let MaskShape::Stroke { first: next, .. } = &mut c.shape {
                    *next = next.saturating_sub(count);
                }
            }
        }
        self.components.copy_within(index + 1..n, index);
        self.components[n - 1] = MaskComponent::default();
        self.count -= 1;
    }
    /// True only if a nonzero adjustment has at least one component.
    pub fn affects_image(&self) -> bool {
        self.layers.iter().enumerate().any(|(i, l)| {
            l.active
                && !l.disabled
                && l.adjustments != MaskAdjustments::default()
                && self.components[..usize::from(self.count).min(MAX_COMPONENTS)]
                    .iter()
                    .any(|c| c.layer as usize == i)
        })
    }
    /// Rendering-only projection. Preserve authored empty/zero layers in the
    /// saved recipe, but don't inhibit a neutral image's fast path.
    pub fn effective(&self) -> Self {
        if !self.affects_image() {
            return Self::default();
        }
        let mut render = *self;
        for i in 0..MAX_LAYERS {
            let used = render.layers[i].active
                && !render.layers[i].disabled
                && render.layers[i].adjustments != MaskAdjustments::default()
                && render.components[..usize::from(render.count).min(MAX_COMPONENTS)]
                    .iter()
                    .any(|c| c.layer as usize == i);
            if !used {
                render.remove_layer(i);
            }
        }
        render
    }
    pub fn contains_raster(&self) -> bool {
        self.components[..usize::from(self.count).min(MAX_COMPONENTS)]
            .iter()
            .any(|c| matches!(c.shape, MaskShape::Raster { .. }))
    }
    pub fn requires_assets(&self) -> bool {
        self.components[..usize::from(self.count).min(MAX_COMPONENTS)]
            .iter()
            .any(|c| {
                matches!(c.shape, MaskShape::Raster { .. })
                    && self.layers.get(c.layer as usize).is_some_and(|l| {
                        l.active && !l.disabled && l.adjustments != MaskAdjustments::default()
                    })
            })
    }
    pub fn verify_assets(&self, assets: &MaskAssets) -> Result<()> {
        for c in &self.components[..usize::from(self.count).min(MAX_COMPONENTS)] {
            if let MaskShape::Raster { content_sha256 } = c.shape {
                assets.require(&content_sha256)?;
            }
        }
        Ok(())
    }
    /// Validated once-per-overlay sampler. Reuse for all mesh vertices;
    /// validation and component collection do not repeat per pixel.
    pub fn sampler(&self, layer: usize, aspect: f32) -> Option<MaskSampler<'_>> {
        if !self.valid() || !aspect.is_finite() || aspect <= 0. {
            return None;
        }
        let mask = self.layers.get(layer).filter(|l| l.active)?;
        let components = self.components[..self.count as usize]
            .iter()
            .filter(|c| c.layer as usize == layer)
            .map(|c| {
                if matches!(c.shape, MaskShape::Raster { .. }) {
                    None
                } else {
                    resolve(c, self, None, aspect.max(1.), (1. / aspect).max(1.)).ok()
                }
            })
            .collect::<Option<Vec<_>>>()?;
        let needs_rgb = components_need_rgb(&components);
        Some(MaskSampler {
            components,
            needs_rgb,
            invert: mask.invert,
            sx: aspect.max(1.),
            sy: (1. / aspect).max(1.),
        })
    }
    pub fn sampler_with_assets<'a>(
        &'a self,
        layer: usize,
        aspect: f32,
        assets: &'a MaskAssets,
    ) -> Result<Option<MaskSampler<'a>>> {
        if !self.valid() || !aspect.is_finite() || aspect <= 0. {
            return Err("invalid mask sampler geometry".into());
        }
        let Some(mask) = self.layers.get(layer).filter(|l| l.active) else {
            return Ok(None);
        };
        let components = self.components[..self.count as usize]
            .iter()
            .filter(|c| c.layer as usize == layer)
            .map(|c| resolve(c, self, Some(assets), aspect.max(1.), (1. / aspect).max(1.)))
            .collect::<Result<Vec<_>>>()?;
        let needs_rgb = components_need_rgb(&components);
        Ok(Some(MaskSampler {
            components,
            needs_rgb,
            invert: mask.invert,
            sx: aspect.max(1.),
            sy: (1. / aspect).max(1.),
        }))
    }
    /// Layer alpha in [0,1]. Ordered soft union (max), difference
    /// a*(1-b), intersection a*b; inversion at layer end. Empty layer=0.
    pub fn weight(&self, layer: usize, point: [f32; 2], rgb: [f32; 3], aspect: f32) -> f32 {
        self.sampler(layer, aspect)
            .map_or(0., |s| s.weight(point, rgb))
    }
}
struct ResolvedComponent<'a> {
    component: &'a MaskComponent,
    raster: Option<&'a MaskAsset>,
    stroke: Option<Box<PreparedStroke>>,
}
fn resolve<'a>(
    component: &'a MaskComponent,
    stack: &MaskStack,
    assets: Option<&'a MaskAssets>,
    sx: f32,
    sy: f32,
) -> Result<ResolvedComponent<'a>> {
    let raster = if let MaskShape::Raster { content_sha256 } = component.shape {
        Some(assets.ok_or("missing mask assets")?.require(&content_sha256)?)
    } else {
        None
    };
    let stroke = if let MaskShape::Stroke { first, count, radius, feather, flow } = component.shape {
        let points = stack.stroke_points(first, count).filter(|p| !p.is_empty())
            .ok_or("invalid freehand path")?;
        Some(Box::new(PreparedStroke::new(points, radius, feather, flow, sx, sy)))
    } else { None };
    Ok(ResolvedComponent { component, raster, stroke })
}
impl ResolvedComponent<'_> {
    fn bounds(&self, sx: f32, sy: f32) -> Option<[f32; 4]> {
        if let Some(stroke) = &self.stroke { Some(stroke.bounds) }
        else { self.component.shape.bounds(sx, sy) }
    }
    fn sample(&self, p: [f32; 2], base: [f32; 3], sx: f32, sy: f32) -> f32 {
        if let Some(stroke) = &self.stroke { stroke.sample(p, sx, sy) }
        else if let Some(raster) = self.raster { raster.alpha(p) }
        else { self.component.shape.sample(p, base, sx, sy) }
    }
}

fn components_need_rgb(components: &[ResolvedComponent<'_>]) -> bool {
    components.iter().any(|c| {
        matches!(c.component.shape, MaskShape::Luminance { .. } | MaskShape::Color { .. })
    })
}

pub struct MaskSampler<'a> {
    components: Vec<ResolvedComponent<'a>>,
    needs_rgb: bool,
    invert: bool,
    sx: f32,
    sy: f32,
}
impl MaskSampler<'_> {
    pub fn weight(&self, point: [f32; 2], rgb: [f32; 3]) -> f32 {
        if !point_valid(point) || !rgb.into_iter().all(unit) {
            return 0.;
        }
        self.weight_known(point, rgb)
    }
    #[inline]
    fn weight_known(&self, point: [f32; 2], rgb: [f32; 3]) -> f32 {
        combine(
            self.components.iter(),
            self.invert,
            point,
            rgb,
            self.sx,
            self.sy,
        )
    }

    /// Internal image traversal already owns validated geometry, normalized
    /// coordinates, and u16 working colors. Spatial and source-bound raster
    /// masks never read color: keep the pixel access lazy. The public weight()
    /// remains checked for arbitrary coordinates/RGB from callers.
    #[inline]
    fn alpha_code<const FAST: bool>(&self, p: [f32; 2], pixel: impl FnOnce() -> [u16; 3]) -> u16 {
        let base = if FAST && !self.needs_rgb {
            [0.; 3]
        } else {
            pixel().map(|v| v as f32 / 65535.)
        };
        let weight = if FAST {
            self.weight_known(p, base)
        } else {
            self.weight(p, base)
        };
        (weight * 65535.).round() as u16
    }
}
fn combine<'a, 'b: 'a>(
    components: impl Iterator<Item = &'a ResolvedComponent<'b>>,
    invert: bool,
    p: [f32; 2],
    base: [f32; 3],
    sx: f32,
    sy: f32,
) -> f32 {
    let mut alpha = 0f32;
    let mut any = false;
    for c in components {
        any = true;
        let b = c.sample(p, base, sx, sy);
        alpha = match c.component.operation {
            MaskOp::Add => alpha.max(b),
            MaskOp::Subtract => alpha * (1. - b),
            MaskOp::Intersect => alpha * b,
        };
    }
    if !any {
        0.
    } else if invert {
        1. - alpha
    } else {
        alpha
    }
}
/// Evaluate alpha directly into image::thumbnail's boxes. Round each original
/// sample to u16 *before* averaging. No full-sized alpha plane is allocated.
/// Degenerate boxes use the standard renderer and its fractional sampling.
pub(crate) fn alpha_thumbnail(
    img: &Rgb16,
    stack: &MaskStack,
    layer: usize,
    assets: &MaskAssets,
    edge: u32,
) -> Option<Rgb16> {
    alpha_thumbnail_impl::<true>(img, stack, layer, assets, edge)
}
fn alpha_thumbnail_impl<const FAST: bool>(
    img: &Rgb16,
    stack: &MaskStack,
    layer: usize,
    assets: &MaskAssets,
    edge: u32,
) -> Option<Rgb16> {
    let (w, h) = img.dimensions();
    if edge == 0 || w.min(h) == 0 || w.max(h) <= edge {
        return None;
    }
    let scale = f64::from(edge) / f64::from(w.max(h));
    let size = |n: u32| ((f64::from(n) * scale).round() as u32).max(1);
    let (dw, dh) = (size(w), size(h));
    let ranges = |n: u32, d: u32| {
        let ratio = n as f32 / d as f32;
        (0..d)
            .map(|i| {
                let start = i as f32 * ratio;
                let lo = (start.ceil() as u32).min(n - 1);
                let hi = ((start + ratio).ceil() as u32).min(n);
                (lo < hi).then_some(lo..hi)
            })
            .collect::<Option<Vec<_>>>()
    };
    let xs = ranges(w, dw)?;
    let ys = ranges(h, dh)?;
    let mut out = Rgb16::new(dw, dh);
    let Some(sampler) = stack
        .sampler_with_assets(layer, w as f32 / h as f32, assets)
        .ok()?
    else {
        return Some(out);
    };
    let dx = 1. / w.saturating_sub(1).max(1) as f32;
    let dy = 1. / h.saturating_sub(1).max(1) as f32;
    let src = img.as_raw().as_chunks::<3>().0;
    out.as_mut()
        .par_chunks_mut(3 * dw as usize)
        .zip(ys)
        .for_each(|(row, yr)| {
            for (dst, xr) in row.as_chunks_mut::<3>().0.iter_mut().zip(&xs) {
                let n = xr.len() as u64 * yr.len() as u64;
                let mut total = n / 2;
                for y in yr.clone() {
                    let offset = y as usize * w as usize;
                    for x in xr.clone() {
                        let p = [(x as f32 * dx).min(1.), (y as f32 * dy).min(1.)];
                        total += u64::from(sampler.alpha_code::<FAST>(p, || src[offset + x as usize]));
                    }
                }
                *dst = [(total / n) as u16; 3];
            }
        });
    Some(out)
}

/// Produce the exact selected layer alpha from the same pre-mask base pixels.
pub(crate) fn write_alpha_with_assets(
    img: &mut Rgb16,
    stack: &MaskStack,
    layer: usize,
    assets: &MaskAssets,
) -> Result<()> {
    write_alpha_impl::<true>(img, stack, layer, assets)
}
fn write_alpha_impl<const FAST: bool>(
    img: &mut Rgb16,
    stack: &MaskStack,
    layer: usize,
    assets: &MaskAssets,
) -> Result<()> {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return Ok(());
    }
    let Some(sampler) = stack.sampler_with_assets(layer, w as f32 / h as f32, assets)? else {
        img.as_mut().fill(0);
        return Ok(());
    };
    let dx = 1. / w.saturating_sub(1).max(1) as f32;
    let dy = 1. / h.saturating_sub(1).max(1) as f32;
    let stride = w as usize * 3;
    let row = |y: usize, row: &mut [u16]| {
        for (x, pixel) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let p = [(x as f32 * dx).min(1.), (y as f32 * dy).min(1.)];
            let alpha = sampler.alpha_code::<FAST>(p, || *pixel);
            *pixel = [alpha; 3];
        }
    };
    if u64::from(w) * u64::from(h) < 65536 {
        for (y, pixels) in img.as_mut().chunks_exact_mut(stride).enumerate() {
            row(y, pixels);
        }
    } else {
        img.as_mut()
            .par_chunks_mut(stride)
            .enumerate()
            .for_each(|(y, pixels)| row(y, pixels));
    }
    Ok(())
}
struct PreparedLayer<'a> {
    layer: MaskLayer,
    components: Vec<ResolvedComponent<'a>>,
    bounds: [f32; 4],
}
/// Apply per layer in index order. All range decisions see the same base pixel,
/// never any previous layer's adjusted color. Per-pixel blending uses no masks
/// or image-sized temporary arrays; only small borrowed component lists.
#[cfg(test)]
pub(crate) fn apply(img: &mut Rgb16, stack: &MaskStack) {
    apply_impl::<true>(img, stack);
}
pub(crate) fn apply_with_assets(
    img: &mut Rgb16,
    stack: &MaskStack,
    assets: &MaskAssets,
) -> Result<()> {
    apply_resolved::<true>(img, stack, assets).map(|_| ())
}

// Find the exact half-open index interval using the same rounded coordinate
// expression as the pixel loop. Multiplying the bound by width then flooring
// can lose an edge pixel due to f32 rounding on large or odd-sized images.
fn index_span(len: usize, step: f32, lower: f32, upper: f32) -> std::ops::Range<usize> {
    if lower > upper {
        return 0..0;
    }
    fn first(len: usize, before: impl Fn(usize) -> bool) -> usize {
        let (mut lo, mut hi) = (0, len);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if before(mid) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }
    let at = |i: usize| (i as f32 * step).min(1.);
    first(len, |i| at(i) < lower)..first(len, |i| at(i) <= upper)
}

/// BOUNDED=false is the prior full-frame traversal retained as an exact
/// reference in tests. Both use identical per-layer bounds and pixel math.
/// Return visited pixels for benchmark reporting, not a timing claim.
#[cfg(test)]
fn apply_impl<const BOUNDED: bool>(img: &mut Rgb16, stack: &MaskStack) -> u64 {
    apply_resolved::<BOUNDED>(img, stack, &MaskAssets::default()).unwrap()
}
fn apply_resolved<const BOUNDED: bool>(
    img: &mut Rgb16,
    stack: &MaskStack,
    assets: &MaskAssets,
) -> Result<u64> {
    if !stack.affects_image() {
        return Ok(0);
    }
    stack.verify_assets(assets)?;
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return Ok(0);
    }
    let sx = w as f32 / w.min(h) as f32;
    let sy = h as f32 / w.min(h) as f32;
    let prepared: Vec<_> = stack
        .layers
        .iter()
        .enumerate()
        .map(|(i, l)| -> Result<Option<PreparedLayer<'_>>> {
            if !l.active || l.disabled || l.adjustments == MaskAdjustments::default() {
                return Ok(None);
            }
            let components: Vec<_> = stack.components[..stack.count as usize]
                .iter()
                .filter(|c| c.layer as usize == i)
                .map(|c| resolve(c, stack, Some(assets), sx, sy))
                .collect::<Result<Vec<_>>>()?;
            if components.is_empty() {
                return Ok(None);
            }
            let mut bounds = [1., 1., 0., 0.];
            if l.invert {
                bounds = [0., 0., 1., 1.];
            } else {
                for c in &components {
                    if c.component.operation != MaskOp::Add {
                        continue;
                    }
                    if let Some(b) = c.bounds(sx, sy) {
                        bounds = [
                            f32::min(bounds[0], b[0]),
                            f32::min(bounds[1], b[1]),
                            f32::max(bounds[2], b[2]),
                            f32::max(bounds[3], b[3]),
                        ];
                    } else {
                        bounds = [0., 0., 1., 1.];
                        break;
                    }
                }
            }
            Ok(Some(PreparedLayer {
                layer: *l,
                components,
                bounds,
            }))
        })
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .flatten()
        .collect();
    let stride = w as usize * 3;
    let dx = 1. / w.saturating_sub(1).max(1) as f32;
    let dy = 1. / h.saturating_sub(1).max(1) as f32;
    let (xs, ys) = if BOUNDED {
        let [mut x0, mut y0, mut x1, mut y1] = [1f32, 1., 0., 0.];
        for p in &prepared {
            let [a, b, c, d] = p.bounds;
            if a <= c && b <= d {
                x0 = x0.min(a);
                y0 = y0.min(b);
                x1 = x1.max(c);
                y1 = y1.max(d);
            }
        }
        (
            index_span(w as usize, dx, x0, x1),
            index_span(h as usize, dy, y0, y1),
        )
    } else {
        (0..w as usize, 0..h as usize)
    };
    if xs.is_empty() || ys.is_empty() {
        return Ok(0);
    }
    let visited = xs.len() as u64 * ys.len() as u64;
    let apply_row = |y: usize, row: &mut [u16]| {
        let py = (y as f32 * dy).min(1.);
        for (offset, rgb) in row.as_chunks_mut::<3>().0[xs.clone()]
            .iter_mut()
            .enumerate()
        {
            let x = xs.start + offset;
            let point = [(x as f32 * dx).min(1.), py];
            let base = rgb.map(|v| v as f32 / 65535.);
            let mut color = base;
            let mut changed = false;
            for p in &prepared {
                let [x0, y0, x1, y1] = p.bounds;
                if point[0] < x0 || point[0] > x1 || point[1] < y0 || point[1] > y1 {
                    continue;
                }
                let k = combine(
                    p.components.iter(),
                    p.layer.invert,
                    point,
                    base,
                    sx,
                    sy,
                );
                if k == 0. {
                    continue;
                }
                let next = p.layer.adjustments.apply(color);
                color = std::array::from_fn(|i| color[i] + (next[i] - color[i]) * k);
                changed = true;
            }
            if changed {
                *rgb = color.map(|v| (v.clamp(0., 1.) * 65535.).round() as u16);
            }
        }
    };
    let rows = &mut img.as_mut()[ys.start * stride..ys.end * stride];
    if visited < 65536 {
        for (y, row) in rows.chunks_exact_mut(stride).enumerate() {
            apply_row(ys.start + y, row);
        }
    } else {
        rows.par_chunks_mut(stride)
            .enumerate()
            .for_each(|(y, row)| apply_row(ys.start + y, row));
    }
    Ok(visited)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::{Edits, PasteFields},
        recipe, render,
    };
    fn stack(shape: MaskShape) -> MaskStack {
        let mut s = MaskStack::default();
        let i = s.add_layer().unwrap();
        s.layers[i].adjustments.ev = 1.;
        s.push_component(i, MaskOp::Add, shape).unwrap();
        s
    }
    #[test]
    fn masks_soft_algebra_shapes_inversion_and_limits() {
        let linear = MaskShape::Linear {
            start: [0., 0.5],
            end: [1., 0.5],
        };
        let mut s = stack(linear);
        let red = [1., 0., 0.];
        let w = |s: &MaskStack, p| s.weight(0, p, red, 2.);
        assert_eq!(w(&s, [0., 0.5]), 0.);
        assert_eq!(w(&s, [1., 0.5]), 1.);
        assert!((w(&s, [0.5, 0.5]) - 0.5).abs() < 1e-6);
        s.push_component(
            0,
            MaskOp::Subtract,
            MaskShape::Brush {
                start: [0.5, 0.5],
                end: [0.75, 0.5],
                radius: 0.1,
                feather: 0.,
                flow: 0.5,
            },
        )
        .unwrap();
        assert!((w(&s, [0.5, 0.5]) - 0.25).abs() < 1e-6);
        s.push_component(
            0,
            MaskOp::Intersect,
            MaskShape::Radial {
                center: [0.5, 0.5],
                radii: [0.2, 0.3],
                feather: 0.5,
            },
        )
        .unwrap();
        assert_eq!(w(&s, [1., 0.5]), 0.);
        s.layers[0].invert = true;
        assert!((w(&s, [0.5, 0.5]) - 0.75).abs() < 1e-6);
        let sampler = s.sampler(0, 2.).unwrap();
        for point in [[0., 0.5], [0.5, 0.5], [1., 0.5]] {
            assert_eq!(sampler.weight(point, red), w(&s, point));
        }
        let count = s.count;
        assert!(
            s.push_component(
                0,
                MaskOp::Add,
                MaskShape::Linear {
                    start: [0.5, 0.5],
                    end: [0.5, 0.5]
                }
            )
            .is_none()
        );
        assert_eq!(s.count, count);
        while s.push_component(0, MaskOp::Add, linear).is_some() {}
        assert_eq!(s.count as usize, MAX_COMPONENTS);
        s.remove_layer(0);
        assert!(s.is_empty());
    }
    #[test]
    fn masks_range_shapes_use_same_base_and_opaque_bounds() {
        let l = MaskShape::Luminance {
            low: 0.2,
            high: 0.4,
            feather: 0.1,
        };
        let c = MaskShape::Color {
            target: [1., 0., 0.],
            tolerance: 0.15,
            feather: 0.5,
        };
        assert_eq!(l.weight([0., 0.], [0.3; 3], 1.), 1.);
        assert_eq!(l.weight([0., 0.], [0.7; 3], 1.), 0.);
        assert_eq!(c.weight([0., 0.], [1., 0., 0.], 1.), 1.);
        assert_eq!(c.weight([0., 0.], [0., 0., 1.], 1.), 0.);
        let mut s = stack(l);
        let i = s.add_layer().unwrap();
        s.layers[i].adjustments.saturation = -1.;
        s.push_component(i, MaskOp::Add, c).unwrap();
        let mut img = Rgb16::from_pixel(1, 1, image::Rgb([49000, 0, 0]));
        // Compare to explicitly evaluating every mask from the original base.
        let base = img.get_pixel(0, 0).0.map(|v| v as f32 / 65535.);
        let mut result = base;
        for layer in [0, i] {
            let k = s.weight(layer, [0., 0.], base, 1.);
            let next = s.layers[layer].adjustments.apply(result);
            result = std::array::from_fn(|j| result[j] + (next[j] - result[j]) * k);
        }
        apply(&mut img, &s);
        assert_eq!(
            img.get_pixel(0, 0).0,
            result.map(|v| (v * 65535.).round() as u16)
        );
    }
    #[test]
    fn masks_render_geometry_bypass_paste_and_recipe_roundtrip() {
        let s = stack(MaskShape::Linear {
            start: [0., 0.5],
            end: [1., 0.5],
        });
        let mut e = Edits {
            masks: s,
            ..Default::default()
        };
        let bytes = recipe::encode_toml(e).unwrap();
        assert!(bytes.len() < 65536);
        assert_eq!(recipe::decode_toml(&bytes).unwrap(), e);
        assert!(
            !String::from_utf8(recipe::encode_toml(Edits::default()).unwrap())
                .unwrap()
                .contains("masks")
        );
        assert_eq!(
            PasteFields {
                local: true,
                ..Default::default()
            }
            .apply(Edits::default(), e)
            .masks,
            s
        );
        let img = image::DynamicImage::ImageRgb16(Rgb16::from_pixel(
            8,
            6,
            image::Rgb([10000, 20000, 30000]),
        ));
        let original = render::adjust_rgb(img.clone(), &Edits::default())
            .unwrap()
            .into_rgb16();
        let masked = render::adjust_rgb(img.clone(), &e).unwrap().into_rgb16();
        assert_eq!(masked.get_pixel(0, 0), original.get_pixel(0, 0));
        assert!(masked.get_pixel(7, 0).0[1] > original.get_pixel(7, 0).0[1]);
        e.disabled_groups = 32;
        assert_eq!(
            render::adjust_rgb(img.clone(), &e).unwrap().into_rgb16(),
            original
        );
        assert_eq!(e.masks, s);
        e.disabled_groups = 0;
        e.bypass = true;
        assert_eq!(
            render::adjust_rgb(img.clone(), &e).unwrap().into_rgb16(),
            original
        );
        e.bypass = false;
        e.rotate(1);
        assert_eq!(
            render::adjust_rgb(img.clone(), &e).unwrap().into_rgb16(),
            image::imageops::rotate90(&masked)
        );
        e.masks.layers[0].adjustments = MaskAdjustments::default();
        assert_eq!(
            render::adjust_rgb(img, &e).unwrap().into_rgb16(),
            image::imageops::rotate90(&original)
        );
    }
    #[test]
    fn masks_are_bounded_and_empty_layers_neutral() {
        let bytes = std::mem::size_of::<MaskStack>();
        println!(
            "MaskStack bytes: {bytes}, Edits bytes: {}",
            std::mem::size_of::<Edits>()
        );
        assert!(bytes <= 3456);
        let mut s = MaskStack::default();
        let i = s.add_layer().unwrap();
        s.layers[i].adjustments.ev = 1.;
        s.layers[i].invert = true;
        assert!(!s.affects_image());
        assert!(s.effective().is_empty());
        let mut e = Edits {
            masks: s,
            ..Default::default()
        };
        assert!(!e.masks.is_empty());
        assert!(e.effective().masks.is_empty());
        e.patches[0] = crate::catalog::ClonePatch {
            active: true,
            source: [0.2, 0.2],
            target: [0.8, 0.8],
            radius: 0.1,
        };
        e.disabled_groups = 32;
        assert!(e.effective().masks.is_empty());
        assert!(!e.effective().patches[0].active);
        assert!(e.patches[0].active);
    }

    #[test]
    fn masks_independent_adjustments_and_crop() {
        let source = Rgb16::from_fn(64, 32, |x, y| {
            image::Rgb([10000 + (x * 30) as u16, 20000 + (y * 20) as u16, 30000])
        });
        let shape = MaskShape::Brush {
            start: [0.5, 0.5],
            end: [0.5, 0.5],
            radius: 0.24,
            feather: 0.5,
            flow: 1.,
        };
        for adjust in [
            MaskAdjustments {
                ev: 1.,
                ..Default::default()
            },
            MaskAdjustments {
                contrast: 0.5,
                ..Default::default()
            },
            MaskAdjustments {
                highlights: 0.6,
                ..Default::default()
            },
            MaskAdjustments {
                shadows: 0.6,
                ..Default::default()
            },
            MaskAdjustments {
                warmth: 0.5,
                ..Default::default()
            },
            MaskAdjustments {
                saturation: -0.8,
                ..Default::default()
            },
        ] {
            let mut s = stack(shape);
            s.layers[0].adjustments = adjust;
            let mut result = source.clone();
            apply(&mut result, &s);
            assert_eq!(result.get_pixel(0, 0), source.get_pixel(0, 0));
            assert_ne!(result.get_pixel(32, 16), source.get_pixel(32, 16));
        }
        let e = Edits {
            masks: stack(shape),
            ..Default::default()
        };
        let full = render::adjust_rgb(image::DynamicImage::ImageRgb16(source.clone()), &e)
            .unwrap()
            .into_rgb16();
        let cropped = render::adjust_rgb(
            image::DynamicImage::ImageRgb16(source),
            &Edits {
                crop: [0.25, 0.25, 0.25, 0.25],
                ..e
            },
        )
        .unwrap()
        .into_rgb16();
        assert_eq!(
            cropped,
            image::imageops::crop_imm(&full, 16, 8, 32, 16).to_image()
        );
    }
    #[test]
    fn mask_preview_reads_true_base_and_shares_geometry() {
        let src = Rgb16::from_fn(8, 6, |x, _| {
            image::Rgb([((x as f32 / 7.) * 65535.).round() as u16; 3])
        });
        let mut s = stack(MaskShape::Luminance {
            low: 0.4,
            high: 0.6,
            feather: 0.1,
        });
        s.layers[0].adjustments = MaskAdjustments::default();
        let edit = Edits {
            masks: s,
            ..Default::default()
        };
        let preview = |e: &Edits| {
            render::adjust_rgb_mask_preview(image::DynamicImage::ImageRgb16(src.clone()), e, 0)
                .unwrap()
        };
        let alpha = preview(&edit);
        assert_eq!(alpha.get_pixel(0, 0).0, [0; 3]);
        assert_eq!(alpha.get_pixel(3, 0).0, [65535; 3]);
        assert_eq!(alpha.get_pixel(7, 0).0, [0; 3]);
        let mut geometry = edit;
        geometry.rotate(1);
        assert_eq!(preview(&geometry), image::imageops::rotate90(&alpha));
        let detailed = Edits {
            grain: 1.,
            grain_seed: 1024,
            sharpness: 1.,
            ..edit
        };
        assert_eq!(preview(&detailed), alpha);
        let bypassed = Edits {
            disabled_groups: 32,
            ..edit
        };
        assert!(preview(&bypassed).as_raw().iter().all(|v| *v == 0));
        let changed = Edits { ev: 1., ..edit };
        assert_ne!(preview(&changed), alpha);
    }
    #[test]
    fn masks_layer_disabled_is_saved_but_neutral_and_editable() -> crate::Result<()> {
        let t = tempfile::tempdir()?;
        let photo = t.path().join("masked.NEF");
        std::fs::write(&photo, b"isolated test")?;
        let mut s = stack(MaskShape::Radial {
            center: [0.5, 0.5],
            radii: [0.3, 0.4],
            feather: 0.5,
        });
        let authored = s.layers[0].adjustments;
        let source = Rgb16::from_pixel(33, 17, image::Rgb([16000, 24000, 32000]));
        let mut enabled = source.clone();
        apply(&mut enabled, &s);
        assert_ne!(enabled, source);
        s.layers[0].disabled = true;
        assert!(!s.affects_image());
        assert!(s.effective().is_empty());
        assert_eq!(s.sampler(0, 1.).unwrap().weight([0.5, 0.5], [0.3; 3]), 1.);
        let mut disabled = source.clone();
        assert_eq!(apply_impl::<true>(&mut disabled, &s), 0);
        assert_eq!(disabled, source);
        let edit = Edits {
            masks: s,
            ..Default::default()
        };
        recipe::save(&photo, &Default::default(), edit)?;
        let mut reopened = recipe::load(&photo)?.1.unwrap();
        assert_eq!(reopened, edit);
        assert!(reopened.masks.layers[0].disabled);
        assert_eq!(reopened.masks.layers[0].adjustments, authored);
        assert!(reopened.effective().masks.is_empty());
        reopened.masks.layers[0].disabled = false;
        let mut reenabled = source.clone();
        apply(&mut reenabled, &reopened.masks);
        assert_eq!(reenabled, enabled);
        Ok(())
    }

    #[test]
    fn masks_bounded_roi_exactly_matches_full_frame() {
        fn trial(s: &MaskStack, w: u32, h: u32) {
            assert!(s.valid());
            let mut expected = Rgb16::from_fn(w, h, |x, y| {
                image::Rgb([
                    (x * 173 + y * 239) as u16,
                    (x * 127 + y * 31) as u16,
                    (x * 79 + y * 97) as u16,
                ])
            });
            let mut actual = expected.clone();
            let full = apply_impl::<false>(&mut expected, s);
            let visited = apply_impl::<true>(&mut actual, s);
            assert_eq!(actual, expected, "ROI mismatch: {w}x{h} {s:?}");
            assert!(visited <= full);
        }
        let dims = [
            (1, 1),
            (1, 97),
            (97, 1),
            (33, 17),
            (17, 33),
            (511, 259),
            (259, 511),
        ];
        for (w, h) in dims {
            trial(&MaskStack::default(), w, h);
            for p in [[0., 0.], [0., 1.], [1., 0.], [1., 1.], [0.5, 0.5]] {
                for feather in [0., 0.37, 1.] {
                    let mut s = stack(MaskShape::Radial {
                        center: p,
                        radii: [0.025, 0.111],
                        feather,
                    });
                    s.push_component(
                        0,
                        MaskOp::Subtract,
                        MaskShape::Brush {
                            start: p,
                            end: p,
                            radius: 0.01,
                            feather,
                            flow: 0.5,
                        },
                    )
                    .unwrap();
                    trial(&s, w, h);
                    s.layers[0].invert = true;
                    trial(&s, w, h);
                    s.layers[0].disabled = true;
                    trial(&s, w, h);
                }
            }
        }
        // Deterministic pseudo-random positions, aspect ratios, configurations,
        // and feathered boundaries. No external dependencies or sample files.
        let mut seed = 0x5290_8ac1_u32;
        let mut rnd = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / 16777215.
        };
        for case in 0..40 {
            let p = [rnd(), rnd()];
            let q = [rnd(), rnd()];
            let mut s = stack(MaskShape::Brush {
                start: p,
                end: q,
                radius: 0.001 + 0.15 * rnd(),
                feather: rnd(),
                flow: rnd(),
            });
            let next = s.add_layer().unwrap();
            s.layers[next].adjustments = MaskAdjustments {
                ev: -0.75,
                warmth: 0.3,
                saturation: -0.2,
                ..Default::default()
            };
            s.push_component(
                next,
                MaskOp::Add,
                MaskShape::Radial {
                    center: p,
                    radii: [0.001 + 0.24 * rnd(), 0.001 + 0.24 * rnd()],
                    feather: rnd(),
                },
            )
            .unwrap();
            s.push_component(
                next,
                MaskOp::Subtract,
                MaskShape::Brush {
                    start: p,
                    end: p,
                    radius: 0.03,
                    feather: 0.5,
                    flow: 1.,
                },
            )
            .unwrap();
            s.push_component(
                0,
                MaskOp::Intersect,
                MaskShape::Luminance {
                    low: 0.02,
                    high: 0.8,
                    feather: 0.1,
                },
            )
            .unwrap();
            match case % 5 {
                0 => {
                    s.layers[next].invert = true;
                }
                1 => {
                    s.push_component(next, MaskOp::Add, MaskShape::default())
                        .unwrap();
                }
                2 => {
                    s.push_component(
                        0,
                        MaskOp::Add,
                        MaskShape::Color {
                            target: [0.4, 0.5, 0.6],
                            tolerance: 0.15,
                            feather: 0.2,
                        },
                    )
                    .unwrap();
                }
                3 => {
                    s.layers[0].disabled = true;
                }
                _ => {}
            }
            let w = 1 + (rnd() * 300.) as u32;
            let h = 1 + (rnd() * 300.) as u32;
            trial(&s, w, h);
        }
        let mut erase_only = stack(MaskShape::default());
        erase_only.components[0].operation = MaskOp::Subtract;
        trial(&erase_only, 99, 89);
    }

    #[test]
    #[ignore = "release benchmark: measures local ROI and full-screen mask traversal; no real RAW inference"]
    fn benchmark_masks_bounded_roi() {
        use std::time::Instant;
        let local = stack(MaskShape::Radial {
            center: [0.42, 0.51],
            radii: [0.025, 0.035],
            feather: 0.5,
        });
        let brush = stack(MaskShape::Brush {
            start: [0.3, 0.4],
            end: [0.32, 0.43],
            radius: 0.015,
            feather: 0.3,
            flow: 0.7,
        });
        let global = stack(MaskShape::Linear {
            start: [0.1, 0.15],
            end: [0.9, 0.7],
        });
        for (w, h) in [(2048, 1365), (5568, 3712)] {
            let source = Rgb16::from_fn(w, h, |x, y| {
                image::Rgb([
                    (x * 37 + y * 59) as u16,
                    (x * 17 + y * 19) as u16,
                    (x * 11 + y * 31) as u16,
                ])
            });
            for (name, stack) in [
                ("local radial", local),
                ("local brush", brush),
                ("full linear", global),
            ] {
                let run = |bounded: bool| {
                    let mut image = source.clone();
                    let t = Instant::now();
                    let n = if bounded {
                        apply_impl::<true>(&mut image, &stack)
                    } else {
                        apply_impl::<false>(&mut image, &stack)
                    };
                    (image, n, t.elapsed().as_secs_f64() * 1000.)
                };
                let (expected, full, _) = run(false);
                let (actual, roi, _) = run(true);
                assert_eq!(actual, expected);
                drop(expected);
                drop(actual);
                let mut a = Vec::new();
                let mut b = Vec::new();
                for i in 0..5 {
                    // Alternate order to minimize thermal bias.
                    if i % 2 == 0 {
                        a.push(run(false).2);
                        b.push(run(true).2);
                    } else {
                        b.push(run(true).2);
                        a.push(run(false).2);
                    }
                }
                a.sort_by(f64::total_cmp);
                b.sort_by(f64::total_cmp);
                println!(
                    "{w}x{h} {name}: exact RGB16, visited {roi}/{full} pixels, p50 full {:.3}ms ROI {:.3}ms",
                    a[2], b[2]
                );
            }
        }
    }

    #[test]
    fn masks_reject_out_of_bounds_and_nan() {
        let mut s = stack(MaskShape::Radial {
            center: [0.4, 0.6],
            radii: [0.3, 0.2],
            feather: 0.3,
        });
        s.layers[0].adjustments.warmth = f32::NAN;
        assert!(!s.valid());
        s.layers[0].adjustments.warmth = 0.;
        s.count = 255;
        assert!(!s.valid());
    }
}


#[cfg(test)]
mod validated_alpha_tests {
    use super::*;
    use crate::mask_assets::{self, MaskMetadata};
    use sha2::{Digest, Sha256};

    fn stack(shape: MaskShape) -> MaskStack {
        let mut stack = MaskStack::default();
        let layer = stack.add_layer().unwrap();
        stack.push_component(layer, MaskOp::Add, shape).unwrap();
        stack
    }

    fn raster_fixture(path: &std::path::Path, dim: (u32, u32)) -> (MaskShape, MaskAssets) {
        let (w, h) = (71, 43);
        let bytes = (0..w * h)
            .map(|i| ((i * 29 + i / 11) % 256) as u8)
            .collect::<Vec<_>>();
        let metadata = MaskMetadata {
            source_sha256: mask_assets::sha256_file(path).unwrap(),
            model_sha256: [17; 32],
            model_id: "synthetic alpha fixture".into(),
            model_version: "1".into(),
            label: "test region".into(),
            preprocess: "generated deterministic probability plane, no inference".into(),
            source_width: dim.0,
            source_height: dim.1,
            width: w,
            height: h,
        };
        let id = mask_assets::store(path, &metadata, &bytes).unwrap();
        let assets = MaskAssets::load_ids(path, [id]).unwrap();
        (MaskShape::Raster { content_sha256: id }, assets)
    }

    fn cases(raster: MaskShape) -> Vec<(&'static str, MaskStack)> {
        let linear = MaskShape::Linear {
            start: [0.12, 0.23],
            end: [0.86, 0.69],
        };
        let radial = MaskShape::Radial {
            center: [0.45, 0.51],
            radii: [0.33, 0.42],
            feather: 0.61,
        };
        let brush = MaskShape::Brush {
            start: [0.17, 0.22],
            end: [0.82, 0.72],
            radius: 0.17,
            feather: 0.37,
            flow: 0.66,
        };
        let luma = MaskShape::Luminance {
            low: 0.22,
            high: 0.68,
            feather: 0.11,
        };
        let color = MaskShape::Color {
            target: [0.21, 0.47, 0.67],
            tolerance: 0.21,
            feather: 0.61,
        };
        let mut mixed = stack(linear);
        mixed.push_component(0, MaskOp::Subtract, brush).unwrap();
        mixed.push_component(0, MaskOp::Intersect, luma).unwrap();
        mixed.push_component(0, MaskOp::Add, raster).unwrap();
        mixed.layers[0].invert = true;
        vec![
            ("linear", stack(linear)),
            ("radial", stack(radial)),
            ("brush", stack(brush)),
            ("luminance", stack(luma)),
            ("color", stack(color)),
            ("raster", stack(raster)),
            ("mixed", mixed),
        ]
    }

    #[test]
    fn validated_alpha_compares_exact_full_and_thumbnail_on_all_shapes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.png");
        let source = Rgb16::from_fn(251, 163, |x, y| {
            image::Rgb([
                (x * 113 + y * 331) as u16,
                (x * 517 + y * 43) as u16,
                (x * y * 711) as u16,
            ])
        });
        source.save(&path).unwrap();
        let (raster, assets) = raster_fixture(&path, source.dimensions());
        for (name, stack) in cases(raster) {
            let sampler = stack
                .sampler_with_assets(0, 251. / 163., &assets)
                .unwrap()
                .unwrap();
            assert_eq!(sampler.weight([f32::NAN, 0.5], [0.; 3]), 0.);
            assert_eq!(sampler.weight([0.5, 0.5], [0.3, f32::NAN, 0.9]), 0.);
            assert_eq!(
                sampler.needs_rgb,
                matches!(name, "luminance" | "color" | "mixed")
            );
            let mut old = source.clone();
            let mut new = source.clone();
            write_alpha_impl::<false>(&mut old, &stack, 0, &assets).unwrap();
            write_alpha_impl::<true>(&mut new, &stack, 0, &assets).unwrap();
            assert_eq!(old, new, "{name} full alpha differed");
            for edge in [17, 64, 127, 250, 400] {
                assert_eq!(
                    alpha_thumbnail_impl::<false>(&source, &stack, 0, &assets, edge),
                    alpha_thumbnail_impl::<true>(&source, &stack, 0, &assets, edge),
                    "{name} thumbnail {edge}"
                );
            }
        }
        // A one-pixel-wide source still has finite normalized coordinates.
        let thin = Rgb16::from_pixel(1, 19, image::Rgb([0, 32768, 65535]));
        let stack = stack(MaskShape::Linear {
            start: [0., 0.],
            end: [0., 1.],
        });
        let mut old = thin.clone();
        let mut new = thin.clone();
        write_alpha_impl::<false>(&mut old, &stack, 0, &MaskAssets::default()).unwrap();
        write_alpha_impl::<true>(&mut new, &stack, 0, &MaskAssets::default()).unwrap();
        assert_eq!(old, new);
    }

    fn hash(img: Rgb16) -> String {
        format!(
            "{:x}",
            Sha256::digest(image::DynamicImage::ImageRgb16(img).as_bytes())
        )
    }

    #[test]
    #[ignore = "requires isolated real photo; synthetic raster probability asset, no model"]
    fn benchmark_alpha_validated_real() {
        use std::{path::PathBuf, time::Instant};
        let path =
            PathBuf::from(std::env::var_os("NEFKON_ALPHA_BENCH_PATH").expect("local copied JPEG"));
        let source = crate::decode::raster(&path, None).unwrap().0.into_rgb16();
        let (raster, assets) = raster_fixture(&path, source.dimensions());
        for (name, stack) in cases(raster) {
            let mut full = [Vec::new(), Vec::new()];
            let mut thumb = [Vec::new(), Vec::new()];
            let (mut full_hash, mut thumb_hash) = (None, None);
            for n in 0..7 {
                for which in [n % 2, 1 - n % 2] {
                    let mut image = source.clone();
                    let now = Instant::now();
                    if which == 0 {
                        write_alpha_impl::<false>(&mut image, &stack, 0, &assets).unwrap();
                    } else {
                        write_alpha_impl::<true>(&mut image, &stack, 0, &assets).unwrap();
                    }
                    if n >= 2 {
                        full[which].push(now.elapsed().as_secs_f64() * 1000.);
                    }
                    let h = hash(image);
                    if let Some(old) = full_hash.as_ref() {
                        assert_eq!(&h, old);
                    } else {
                        full_hash = Some(h);
                    }
                    let now = Instant::now();
                    let image = if which == 0 {
                        alpha_thumbnail_impl::<false>(&source, &stack, 0, &assets, 768)
                    } else {
                        alpha_thumbnail_impl::<true>(&source, &stack, 0, &assets, 768)
                    }
                    .unwrap();
                    if n >= 2 {
                        thumb[which].push(now.elapsed().as_secs_f64() * 1000.);
                    }
                    let h = hash(image);
                    if let Some(old) = thumb_hash.as_ref() {
                        assert_eq!(&h, old);
                    } else {
                        thumb_hash = Some(h);
                    }
                }
            }
            for times in full.iter_mut().chain(thumb.iter_mut()) {
                times.sort_by(f64::total_cmp);
            }
            println!(
                "alpha {:?} {name} n=5 full {:.3}->{:.3}ms thumbnail {:.3}->{:.3}ms sha_full={:?} sha_thumb={:?}",
                source.dimensions(),
                full[0][2],
                full[1][2],
                thumb[0][2],
                thumb[1][2],
                full_hash,
                thumb_hash
            );
        }
    }
}
