//! Brush cursor and gesture guide. Visual affordance only; authoritative alpha
//! remains the analytical mask overlay/renderer. No recipe or render requests.
use eframe::egui::{Color32, Pos2, Rect, Shape, Stroke, Ui};
use nefkon_core::masks::MaskOp;

use crate::local_tools;

pub(super) struct Guide<'a> {
    pub(super) radius: f32,
    pub(super) feather: f32,
    pub(super) op: MaskOp,
    pub(super) path: &'a [Pos2],
    pub(super) cursor: Option<Pos2>,
}

const RING_SEGMENTS: usize = 48;
const GUIDE_POINTS: usize = 256;

/// The raw gesture remains untouched. Only the one-frame visual centerline
/// uses a sparse bounded sample; the actual persisted path is RDP-simplified
/// against all raw source points with the core's independent error limit.
fn sample_path(points: &[Pos2]) -> Vec<Pos2> {
    let stride = points.len().div_ceil(GUIDE_POINTS - 1).max(1);
    let mut sampled: Vec<_> = points.iter().step_by(stride).copied().collect();
    if let Some(&last) = points.last()
        && sampled.last() != Some(&last)
    {
        sampled.push(last);
    }
    sampled
}

/// Project the circle from source coordinates, rather than assuming equal
/// x/y image dimensions or ignoring crop, rotate and perspective. Break at any
/// clipped segment instead of drawing a false chord across the visible image.
fn ring_paths(
    center: [f32; 2],
    radius: f32,
    aspect: f32,
    geometry: &local_tools::CanvasGeometry,
) -> Vec<Vec<Pos2>> {
    if !radius.is_finite() || radius <= 0. || !aspect.is_finite() || aspect <= 0. {
        return vec![];
    }
    let sx = aspect.max(1.);
    let sy = (1. / aspect).max(1.);
    let mut paths = Vec::new();
    let mut current = Vec::new();
    for i in 0..=RING_SEGMENTS {
        let angle = i as f32 / RING_SEGMENTS as f32 * std::f32::consts::TAU;
        let (sin, cos) = angle.sin_cos();
        let p = [center[0] + cos * radius / sx, center[1] + sin * radius / sy];
        let screen = p
            .into_iter()
            .all(|v| (0.0..=1.).contains(&v))
            .then(|| geometry.to_screen(p))
            .flatten();
        if let Some(screen) = screen {
            current.push(screen);
        } else if current.len() > 1 {
            paths.push(std::mem::take(&mut current));
        } else {
            current.clear();
        }
    }
    if current.len() > 1 {
        paths.push(current);
    }
    paths
}

pub(super) fn draw(ui: &Ui, rect: Rect, geometry: &local_tools::CanvasGeometry, guide: Guide<'_>) {
    let clip = rect.intersect(ui.clip_rect());
    if !clip.is_positive() {
        return;
    }
    let painter = ui.painter().with_clip_rect(clip);
    let white = Color32::from_rgba_unmultiplied(255, 255, 255, 220);
    let dark = Color32::from_rgba_unmultiplied(10, 10, 10, 205);
    let outlined = |path: Vec<Pos2>, width: f32, color: Color32| {
        if path.len() > 1 {
            painter.add(Shape::line(path.clone(), Stroke::new(width + 1.5, dark)));
            painter.add(Shape::line(path, Stroke::new(width, color)));
        }
    };
    // Narrow brushes may miss every sample of the live geometry mesh, or
    // combine with a pending color/range preview. A crisp guide still gives
    // direct feedback without claiming the displayed alpha has recomputed.
    if guide.path.len() > 1 {
        outlined(sample_path(guide.path), 1., white);
    }
    let Some(cursor) = guide.cursor.filter(|p| clip.contains(*p)) else {
        return;
    };
    let Some(center) = geometry.to_source(cursor, clip) else {
        return;
    };
    let aspect = geometry.source_aspect();
    let paths = ring_paths(center, guide.radius, aspect, geometry);
    let apparent = paths.iter().flatten().fold(Rect::NOTHING, |mut r, &p| {
        r.extend_with(p);
        r
    });
    for path in paths {
        outlined(path, 1., white);
    }
    let inner = guide.radius * (1. - guide.feather);
    if apparent.is_positive() && apparent.width().min(apparent.height()) > 24. {
        // The inner solid-coverage ring only when clearly distinguishable.
        if guide.feather > 0.15 && guide.feather < 0.85 {
            for path in ring_paths(center, inner, aspect, geometry) {
                painter.add(Shape::line(
                    path,
                    Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 150)),
                ));
            }
        }
        let d = 3.;
        let h = eframe::egui::vec2(d, 0.);
        let v = eframe::egui::vec2(0., d);
        match guide.op {
            MaskOp::Add => {
                outlined(vec![cursor - h, cursor + h], 1., white);
                outlined(vec![cursor - v, cursor + v], 1., white);
            }
            MaskOp::Subtract => outlined(vec![cursor - h, cursor + h], 1., white),
            MaskOp::Intersect => {
                outlined(vec![cursor - h - v, cursor + h + v], 1., white);
                outlined(vec![cursor - h + v, cursor + h - v], 1., white);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tiny_brush_projects_short_axis_radius_and_keeps_centerline_visible() {
        let rect = Rect::from_min_size(Pos2::new(10., 20.), eframe::egui::vec2(400., 300.));
        let edit = nefkon_core::catalog::Edits::default();
        let geometry = local_tools::CanvasGeometry::new(&edit, rect).unwrap();
        let paths = ring_paths([0.5, 0.5], 0.01, 4. / 3., &geometry);
        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0].len(), RING_SEGMENTS + 1);
        let b = paths[0].iter().fold(Rect::NOTHING, |mut r, &p| {
            r.extend_with(p);
            r
        });
        assert!((b.width() - 6.).abs() < 0.01);
        assert!((b.height() - 6.).abs() < 0.01);
        // Source edge clipping never joins invisible arcs.
        let edge = ring_paths([0.001, 0.001], 0.02, 4. / 3., &geometry);
        assert!(
            edge.iter()
                .all(|p| p.len() > 1 && p.iter().all(|&p| rect.contains(p)))
        );
        let points: Vec<_> = (0..4096).map(|i| Pos2::new(i as f32, 1.)).collect();
        let guide = sample_path(&points);
        assert!(guide.len() <= GUIDE_POINTS);
        assert_eq!(guide[0], points[0]);
        assert_eq!(guide.last(), points.last());
    }
}
