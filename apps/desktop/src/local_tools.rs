//! Non-destructive local editing gestures. Hit testing is in displayed logical
//! pixels; persisted positions remain in the pre-geometry source coordinates.
use eframe::egui::{Pos2, Rect, Vec2, pos2};
use nefkon_core::catalog::{ClonePatch, Edits, LocalPoint};

const LOCAL_GROUP: u8 = 32;
const HANDLE_RADIUS: f32 = 10.;

fn valid_position([x, y]: [f32; 2]) -> bool {
    (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)
}

pub(super) fn add_control(edit: &mut Edits, position: [f32; 2]) -> Option<usize> {
    if !valid_position(position) {
        return None;
    }
    let index = edit.local.iter().position(|p| !p.active)?;
    edit.local[index] = LocalPoint {
        active: true,
        position,
        radius: 0.15,
        ev: 0.,
        saturation: 0.,
    };
    edit.disabled_groups &= !LOCAL_GROUP;
    edit.bypass = false;
    Some(index)
}

pub(super) fn add_clone(edit: &mut Edits, source: [f32; 2], target: [f32; 2]) -> Option<usize> {
    if !valid_position(source) || !valid_position(target) {
        return None;
    }
    let index = edit.patches.iter().position(|p| !p.active)?;
    edit.patches[index] = ClonePatch {
        active: true,
        source,
        target,
        radius: 0.06,
    };
    edit.disabled_groups &= !LOCAL_GROUP;
    edit.bypass = false;
    Some(index)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Handle {
    Control(usize),
    CloneSource(usize),
    CloneTarget(usize),
}
impl Handle {
    pub(super) fn index(self) -> usize {
        match self {
            Self::Control(i) | Self::CloneSource(i) | Self::CloneTarget(i) => i,
        }
    }
    fn position(self, edit: &Edits) -> Option<[f32; 2]> {
        match self {
            Self::Control(i) => edit.local.get(i).filter(|p| p.active).map(|p| p.position),
            Self::CloneSource(i) => edit.patches.get(i).filter(|p| p.active).map(|p| p.source),
            Self::CloneTarget(i) => edit.patches.get(i).filter(|p| p.active).map(|p| p.target),
        }
    }
    fn set(self, edit: &mut Edits, point: [f32; 2]) {
        match self {
            Self::Control(i) => edit.local[i].position = point,
            Self::CloneSource(i) => edit.patches[i].source = point,
            Self::CloneTarget(i) => edit.patches[i].target = point,
        }
    }
}

pub(super) struct CanvasGeometry {
    rect: Rect,
    transform: nefkon_core::render::LocalTransform,
}
impl CanvasGeometry {
    pub(super) fn new(shown: &Edits, rect: Rect) -> Option<Self> {
        if !rect.is_positive() { return None; }
        let transform = nefkon_core::render::LocalTransform::new(shown, rect.width()/rect.height())?;
        Some(Self { rect, transform })
    }
    pub(super) fn source_aspect(&self) -> f32 { self.transform.source_aspect() }
    pub(super) fn to_screen(&self, point: [f32; 2]) -> Option<Pos2> {
        self.transform.map(point,false).map(|[x,y]| pos2(self.rect.left()+x*self.rect.width(),self.rect.top()+y*self.rect.height()))
    }
    pub(super) fn to_source(&self, point: Pos2, clip: Rect) -> Option<[f32; 2]> {
        let r=self.rect;
        if !r.contains(point) || !clip.contains(point) { return None; }
        self.transform.map([(point.x-r.left())/r.width(),(point.y-r.top())/r.height()],true)
    }
}
pub(super) fn to_screen(point: [f32; 2], shown: &Edits, rect: Rect) -> Option<Pos2> {
    CanvasGeometry::new(shown,rect)?.to_screen(point)
}
pub(super) fn to_source(point: Pos2, shown: &Edits, rect: Rect, clip: Rect) -> Option<[f32; 2]> {
    CanvasGeometry::new(shown,rect)?.to_source(point,clip)
}

/// Tests existing *visible* endpoints separately: one end may be cropped out.
/// A screen radius avoids shrinking/growing an invisible source hit box on zoom.
pub(super) fn closest_handle(
    edit: &Edits,
    shown: &Edits,
    rect: Rect,
    clip: Rect,
    pointer: Pos2,
    clones: bool,
) -> Option<(Handle, Pos2)> {
    if !rect.contains(pointer) || !clip.contains(pointer) {
        return None;
    }
    let geometry = CanvasGeometry::new(shown, rect)?;
    let mut best = None;
    let mut distance = HANDLE_RADIUS * HANDLE_RADIUS;
    let mut consider = |handle: Handle| {
        if let Some(point) = handle
            .position(edit)
            .and_then(|p| geometry.to_screen(p))
            && clip.contains(point)
        {
            let d = pointer.distance_sq(point);
            if d <= HANDLE_RADIUS * HANDLE_RADIUS && (best.is_none() || d < distance) {
                distance = d;
                best = Some((handle, point));
            }
        }
    };
    if clones {
        for i in 0..edit.patches.len() {
            consider(Handle::CloneSource(i));
            consider(Handle::CloneTarget(i));
        }
    } else {
        for i in 0..edit.local.len() {
            consider(Handle::Control(i));
        }
    }
    best
}

/// A drag is a draft until pointer release. Keeping the initial recipe and
/// displayed rectangle makes a late image/geometry change invalidate it rather
/// than overwriting unrelated editing work, and ensures a single undo step.
pub(super) struct Drag {
    handle: Handle,
    edit: Edits,
    shown: Edits,
    rect: Rect,
    offset: Vec2,
    point: Option<[f32; 2]>,
}
impl Drag {
    pub(super) fn start(
        edit: Edits,
        shown: Edits,
        rect: Rect,
        clip: Rect,
        pointer: Pos2,
        clones: bool,
    ) -> Option<Self> {
        let (handle, center) = closest_handle(&edit, &shown, rect, clip, pointer, clones)?;
        Some(Self {
            handle,
            edit,
            shown,
            rect,
            offset: center - pointer,
            point: handle.position(&edit),
        })
    }
    pub(super) fn handle(&self) -> Handle {
        self.handle
    }
    pub(super) fn valid(&self, edit: &Edits, shown: &Edits, rect: Rect) -> bool {
        self.edit == *edit && self.shown == *shown && self.rect == rect
    }
    pub(super) fn sample(&mut self, pointer: Option<Pos2>, clip: Rect) {
        self.point = pointer
            .filter(|p| self.rect.contains(*p) && clip.contains(*p))
            .and_then(|p| to_source(p + self.offset, &self.shown, self.rect, clip));
    }
    pub(super) fn draft(&self) -> Option<(Handle, [f32; 2])> {
        Some((self.handle, self.point?))
    }
    pub(super) fn commit(self, edit: Edits, shown: &Edits, rect: Rect) -> Option<Edits> {
        if !self.valid(&edit, shown, rect) {
            return None;
        }
        let point = self.point?;
        let mut after = edit;
        self.handle.set(&mut after, point);
        (after != edit && after.validate().is_ok()).then_some(after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::vec2;

    #[test]
    fn creation_enables_local_group_without_touching_other_groups_or_metadata() {
        let mut e = Edits {
            disabled_groups: 32 | 16,
            bypass: true,
            rating: 4,
            label: 5,
            protected: true,
            ..Default::default()
        };
        assert_eq!(add_clone(&mut e, [0.25, 0.4], [0.6, 0.6]), Some(0));
        assert!(!e.bypass);
        assert_eq!(e.disabled_groups, 16);
        assert_eq!((e.rating, e.label, e.protected), (4, 5, true));
        e.disabled_groups |= LOCAL_GROUP;
        assert_eq!(add_control(&mut e, [0.4, 0.5]), Some(0));
        assert_eq!(e.disabled_groups, 16);
        for i in 1..8 {
            assert_eq!(add_clone(&mut e, [0.2, 0.3], [0.4, 0.5]), Some(i));
            assert_eq!(add_control(&mut e, [0.4, 0.5]), Some(i));
        }
        let before = e;
        assert_eq!(add_clone(&mut e, [0.2, 0.3], [0.4, 0.5]), None);
        assert_eq!(add_control(&mut e, [0.4, 0.5]), None);
        assert_eq!(e, before);
        let mut empty = Edits::default();
        assert!(add_clone(&mut empty, [-0.1, 0.3], [0.4, 0.5]).is_none());
        assert!(add_control(&mut empty, [f32::NAN, 0.5]).is_none());
        assert_eq!(empty, Edits::default());
    }

    #[test]
    fn drag_uses_displayed_geometry_preserves_other_edits_and_cancels_when_invalid() {
        let mut e = Edits {
            turns: 1,
            crop: [0.1, 0.05, 0.08, 0.12],
            straighten: 5.,
            ev: 0.3,
            ..Default::default()
        };
        add_control(&mut e, [0.45, 0.5]).unwrap();
        let rect = Rect::from_min_size(pos2(-58., -20.), vec2(800., 540.));
        let clip = Rect::from_min_size(pos2(0., 0.), vec2(720., 500.));
        let shown = e;
        let center = to_screen(e.local[0].position, &shown, rect).unwrap();
        let press = center + vec2(3., -2.);
        let wanted = [0.62, 0.41];
        let destination = to_screen(wanted, &shown, rect).unwrap();
        let mut drag = Drag::start(e, shown, rect, clip, press, false).unwrap();
        drag.sample(Some(destination + vec2(3., -2.)), clip);
        let (_, draft) = drag.draft().unwrap();
        assert!((draft[0] - wanted[0]).abs() < 1e-5 && (draft[1] - wanted[1]).abs() < 1e-5);
        // Sampling has no effect on the actual document. Only consuming the
        // completed draft produces a new recipe suitable for one undo step.
        assert_eq!(e.local[0].position, [0.45, 0.5]);
        let result = drag.commit(e, &shown, rect).unwrap();
        let mut expected = e;
        expected.local[0].position = draft;
        assert_eq!(result, expected);
        let mut drag = Drag::start(e, shown, rect, clip, press, false).unwrap();
        drag.sample(Some(pos2(-500., -500.)), clip);
        assert!(drag.commit(e, &shown, rect).is_none());
        let drag = Drag::start(e, shown, rect, clip, press, false).unwrap();
        let changed = Edits { ev: 0.8, ..e };
        assert!(drag.commit(changed, &shown, rect).is_none());
    }

    #[test]
    fn cropped_clone_endpoint_hit_is_independent_and_screen_radius_fixed() {
        let mut e = Edits {
            crop: [0.2, 0., 0., 0.],
            ..Default::default()
        };
        add_clone(&mut e, [0.05, 0.5], [0.7, 0.5]).unwrap();
        let rect = Rect::from_min_size(pos2(30., 20.), vec2(500., 350.));
        assert!(to_screen(e.patches[0].source, &e, rect).is_none());
        let target = to_screen(e.patches[0].target, &e, rect).unwrap();
        assert_eq!(
            closest_handle(&e, &e, rect, rect, target + vec2(5., 0.), true)
                .unwrap()
                .0,
            Handle::CloneTarget(0)
        );
        assert!(closest_handle(&e, &e, rect, rect, target + vec2(12., 0.), true).is_none());
        assert!(
            closest_handle(
                &e,
                &e,
                rect,
                Rect::from_min_max(rect.min, target - vec2(1., 1.)),
                target,
                true
            )
            .is_none()
        );
        let mut drag = Drag::start(e, e, rect, rect, target, true).unwrap();
        let next = to_screen([0.8, 0.45], &e, rect).unwrap();
        drag.sample(Some(next), rect);
        let result = drag.commit(e, &e, rect).unwrap();
        assert_eq!(result.patches[0].source, e.patches[0].source);
        assert!((result.patches[0].target[0] - 0.8).abs() < 1e-5);
    }
}
