//! Session-only, field-selective history for the six burst adjustment controls.
//! Store the actual endpoints so undo also reverses clamping exactly.
use super::*;
use nefkon_core::recipe::Snapshot;

const MAX_STEPS: usize = 32;
type Values = [f32; 6];
fn values(e: &Edits) -> Values {
    [e.ev, e.shadows, e.highlights, e.contrast, e.warmth, e.tint]
}

struct Change {
    index: usize,
    before: Values,
    after: Values,
}
struct Step {
    members: Vec<PathBuf>,
    changes: Vec<Change>,
}
#[derive(Default)]
pub(super) struct Timeline {
    undo: Vec<Step>,
    redo: Vec<Step>,
}
pub(super) enum Operation {
    Apply {
        fields: [bool; 6],
        values: Values,
        relative: bool,
    },
    Undo,
    Redo,
}
pub(super) struct Records<'a> {
    pub edits: &'a mut HashMap<PathBuf, Edits>,
    pub snapshots: &'a HashMap<PathBuf, Snapshot>,
    pub history: &'a mut HashMap<PathBuf, History>,
    pub dirty: &'a mut HashSet<PathBuf>,
}
impl Step {
    fn new(
        members: &[PathBuf],
        edits: &HashMap<PathBuf, Edits>,
        fields: [bool; 6],
        input: Values,
        relative: bool,
    ) -> Result<Self, String> {
        let mut changes = Vec::new();
        let mut seen = HashSet::new();
        for (index, path) in members.iter().enumerate() {
            if !decode::is_raw(path) || !seen.insert(path) {
                return Err("分组含重复或不支持的照片，请重新分组".into());
            }
            let before = edits.get(path).copied().unwrap_or_default();
            let after = adjustment(before, fields, input, relative);
            if before != after {
                after.validate().map_err(|e| e.to_string())?;
                changes.push(Change {
                    index,
                    before: values(&before),
                    after: values(&after),
                });
            }
        }
        Ok(Self {
            members: members.to_vec(),
            changes,
        })
    }
    fn perform(&self, records: &mut Records<'_>, forward: bool) -> Result<usize, String> {
        // Validate the entire operation before mutating any workspace or undo list.
        // File writes still use the normal per-photo snapshot checks in Workspace::flush.
        let mut pending = Vec::with_capacity(self.changes.len());
        for change in &self.changes {
            let p = &self.members[change.index];
            if !p.is_file() {
                return Err(format!("{} 已离线", name(p)));
            }
            let snapshot = records
                .snapshots
                .get(p)
                .ok_or_else(|| format!("{} 没有可安全保存的配方", name(p)))?;
            snapshot
                .verify(p)
                .map_err(|e| format!("{} · {e}", name(p)))?;
            let now = records.edits.get(p).copied().unwrap_or_default();
            let mut next = now;
            let (from, to) = if forward {
                (change.before, change.after)
            } else {
                (change.after, change.before)
            };
            for (i, v) in [
                &mut next.ev,
                &mut next.shadows,
                &mut next.highlights,
                &mut next.contrast,
                &mut next.warmth,
                &mut next.tint,
            ]
            .into_iter()
            .enumerate()
            {
                if from[i] == to[i] {
                    continue;
                }
                if *v != from[i] {
                    return Err(format!(
                        "{} 的{}已另行调整",
                        name(p),
                        ["曝光", "阴影", "亮部", "对比度", "冷暖", "色调"][i]
                    ));
                }
                *v = to[i];
            }
            next.validate().map_err(|e| e.to_string())?;
            pending.push((p, now, next));
        }
        for (p, now, next) in pending {
            records
                .history
                .entry(p.clone())
                .or_default()
                .push(now, false);
            records.edits.insert(p.clone(), next);
            records.dirty.insert(p.clone());
        }
        Ok(self.changes.len())
    }
}
impl Timeline {
    fn find(steps: &[Step], members: &[PathBuf]) -> Option<usize> {
        steps.iter().rposition(|s| s.members == members)
    }
    pub(super) fn available(&self, members: &[PathBuf]) -> (bool, bool) {
        (
            Self::find(&self.undo, members).is_some(),
            Self::find(&self.redo, members).is_some(),
        )
    }
    pub(super) fn run(
        &mut self,
        members: &[PathBuf],
        op: Operation,
        mut records: Records<'_>,
    ) -> Result<usize, String> {
        let redo = match op {
            Operation::Apply {
                fields,
                values,
                relative,
            } => {
                let step = Step::new(members, records.edits, fields, values, relative)?;
                let n = step.perform(&mut records, true)?;
                if n > 0 {
                    let members: HashSet<_> = members.iter().collect();
                    self.redo
                        .retain(|s| !s.members.iter().any(|p| members.contains(p)));
                    if self.undo.len() + self.redo.len() >= MAX_STEPS {
                        if self.undo.is_empty() {
                            self.redo.remove(0);
                        } else {
                            self.undo.remove(0);
                        }
                    }
                    self.undo.push(step);
                }
                return Ok(n);
            }
            Operation::Redo => true,
            Operation::Undo => false,
        };
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let i = Self::find(from, members).ok_or("本组没有可用的操作")?;
        let count = from[i].perform(&mut records, redo)?;
        to.push(from.remove(i));
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nefkon_core::recipe;
    use std::fs;
    #[derive(Default)]
    struct Fixture {
        edits: HashMap<PathBuf, Edits>,
        snapshots: HashMap<PathBuf, Snapshot>,
        history: HashMap<PathBuf, History>,
        dirty: HashSet<PathBuf>,
        timeline: Timeline,
    }
    impl Fixture {
        fn make(&mut self, folder: &Path, n: usize) -> Vec<PathBuf> {
            (0..n)
                .map(|i| {
                    let p = folder.join(format!("{i}.NEF"));
                    fs::write(&p, [i as u8]).unwrap();
                    self.snapshots
                        .insert(p.clone(), recipe::load(&p).unwrap().0);
                    self.edits.insert(
                        p.clone(),
                        Edits {
                            ev: i as f32 * 0.1,
                            ..Default::default()
                        },
                    );
                    p
                })
                .collect()
        }
        fn run(&mut self, group: &[PathBuf], op: Operation) -> Result<usize, String> {
            self.timeline.run(
                group,
                op,
                Records {
                    edits: &mut self.edits,
                    snapshots: &self.snapshots,
                    history: &mut self.history,
                    dirty: &mut self.dirty,
                },
            )
        }
        fn save(&mut self) {
            for p in self.dirty.drain() {
                let new = recipe::save(&p, &self.snapshots[&p], self.edits[&p]).unwrap();
                self.snapshots.insert(p, new);
            }
        }
    }
    fn ev(value: f32) -> Operation {
        Operation::Apply {
            fields: [true, false, false, false, false, false],
            values: [value, 0., 0., 0., 0., 0.],
            relative: true,
        }
    }
    #[test]
    fn six_fields_clamping_and_later_ratings_survive_save_undo_and_redo() {
        let dir = tempfile::tempdir().unwrap();
        let mut f = Fixture::default();
        let g = f.make(dir.path(), 6);
        f.edits.get_mut(&g[4]).unwrap().ev = 4.95;
        let initial = f.edits.clone();
        assert_eq!(
            f.run(
                &g,
                Operation::Apply {
                    fields: [true; 6],
                    values: [0.5, 11., -25., 14., 20., 50.],
                    relative: true
                }
            ),
            Ok(6)
        );
        assert_eq!(f.edits[&g[4]].ev, 5.);
        let after = f.edits.clone();
        f.edits.get_mut(&g[1]).unwrap().rating = -1;
        f.edits.get_mut(&g[5]).unwrap().label = 4;
        f.edits.get_mut(&g[2]).unwrap().crop = [0.01, 0., 0., 0.];
        f.save();
        for (op, expected) in [(Operation::Undo, &initial), (Operation::Redo, &after)] {
            assert_eq!(f.run(&g, op), Ok(6));
            f.save();
            for p in &g {
                let reloaded = recipe::load(p).unwrap().1.unwrap();
                assert_eq!(values(&reloaded), values(&expected[p]));
                assert_eq!(reloaded, f.edits[p]);
            }
            assert_eq!(f.edits[&g[1]].rating, -1);
            assert_eq!(f.edits[&g[5]].label, 4);
            assert_eq!(f.edits[&g[2]].crop[0], 0.01);
        }
    }
    #[test]
    fn single_photo_or_external_conflict_leaves_full_group_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let mut f = Fixture::default();
        let g = f.make(dir.path(), 3);
        f.run(&g, ev(0.25)).unwrap();
        f.save();
        let saved = f.edits[&g[2]];
        f.edits.get_mut(&g[2]).unwrap().ev = 1.;
        let state = f.edits.clone();
        assert!(f.run(&g, Operation::Undo).is_err());
        assert_eq!(f.edits, state);
        assert!(f.dirty.is_empty());
        f.edits.insert(g[2].clone(), saved);
        let path = recipe::path_for(&g[2]).unwrap();
        let bytes = fs::read(&path).unwrap();
        fs::write(&path, b"# outside change").unwrap();
        assert!(f.run(&g, Operation::Undo).is_err());
        assert!(f.dirty.is_empty());
        assert_eq!(f.history[&g[0]].undo.len(), 1);
        fs::write(path, bytes).unwrap();
        assert_eq!(f.run(&g, Operation::Undo), Ok(3));
        fs::remove_file(&g[2]).unwrap();
        let state = f.edits.clone();
        assert!(f.run(&g, Operation::Redo).is_err());
        assert_eq!(f.edits, state);
        assert_eq!(f.timeline.available(&g), (false, true));
    }
    #[test]
    fn group_switches_and_new_branch_do_not_replay_another_groups_edits() {
        let dir = tempfile::tempdir().unwrap();
        let mut f = Fixture::default();
        let g = f.make(dir.path(), 5);
        let (a, b) = g.split_at(2);
        f.run(a, ev(0.3)).unwrap();
        f.run(b, ev(0.1)).unwrap();
        f.run(a, Operation::Undo).unwrap();
        f.run(b, Operation::Undo).unwrap();
        assert_eq!(f.run(a, ev(0.)), Ok(0));
        assert!(f.timeline.available(a).1);
        f.run(a, ev(-0.4)).unwrap();
        assert!(!f.timeline.available(a).1);
        assert!(f.timeline.available(b).1);
        f.run(b, Operation::Redo).unwrap();
        assert_eq!(f.edits[&a[0]].ev, -0.4);
        for _ in 0..40 {
            f.run(a, ev(0.01)).unwrap();
        }
        assert_eq!(f.timeline.undo.len(), MAX_STEPS);
    }
}
