//! User-initiated measurement for one RAW, never a substitute for sensor data.
use super::*;
use nefkon_core::calibration::{self, Measurement};
use std::sync::mpsc::{self, Receiver, TryRecvError};

struct Task {
    path: PathBuf,
    edits: Edits,
    result: Receiver<Result<Measurement, String>>,
    stale: bool,
}

#[derive(Default)]
pub(super) struct CameraTool {
    pending: Option<Task>,
    message: Option<(PathBuf, String)>,
}

fn stamp(path: &Path) -> std::io::Result<(u64, std::time::SystemTime)> {
    let meta = std::fs::metadata(path)?;
    Ok((meta.len(), meta.modified()?))
}

impl CameraTool {
    pub(super) fn leave(&mut self) {
        if let Some(task) = &mut self.pending {
            task.stale = true;
        }
        self.message = None;
    }
    pub(super) fn available(&self) -> bool {
        self.pending.is_none()
    }
    pub(super) fn start(&mut self, ctx: &Context, path: &Path, edit: Edits) {
        if self.pending.is_some() || !decode::is_raw(path) || edit.bypass {
            return;
        }
        let initial = stamp(path).map_err(|e| e.to_string());
        let file = path.to_owned();
        let ctx = ctx.clone();
        let (tx, result) = mpsc::channel();
        self.message = None;
        self.pending = Some(Task {
            path: file.clone(),
            edits: edit,
            result,
            stale: false,
        });
        std::thread::spawn(move || {
            let run = || -> nefkon_core::Result<Measurement> {
                let original = initial?;
                let measurement = calibration::estimate(&file)?;
                if stamp(&file)? != original {
                    return Err("原片在计算期间发生变化".into());
                }
                Ok(measurement)
            };
            let response = std::panic::catch_unwind(run)
                .map_err(|_| "解码异常，不能估算".to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let _ = tx.send(response);
            ctx.request_repaint();
        });
    }
    pub(super) fn controls(&mut self, ui: &mut Ui, path: &Path, e: &mut Edits, embedded: bool) {
        ui.strong("机内观感估算");
        ui.weak("从本张 RAW 内嵌预览估算色调、颜色和镜头偏移。输出始终使用传感器数据。");
        if ui
            .add_enabled(
                self.available() && !embedded && !e.bypass,
                egui::Button::new("估算机内观感"),
            )
            .clicked()
        {
            self.start(ui.ctx(), path, *e);
        }
        if self.pending.is_some() {
            ui.label("正在分析内嵌预览与 RAW…");
        }
        if let Some((photo, msg)) = &self.message
            && photo == path
        {
            ui.weak(msg);
        }
        if let Some(fit) = &mut e.camera_fit {
            ui.checkbox(&mut fit.tone, "应用机内色调估算");
            if fit.tone && fit.corner_ev != 0. {
                ui.weak(format!("边角亮度补偿 {:+.2} EV", fit.corner_ev));
            }
            if fit.has_radial() {
                ui.checkbox(&mut fit.geometry, "应用径向校正估算");
            }
            if ui.button("移除机内观感估算").clicked() {
                self.message = None;
                e.camera_fit = None;
            }
        }
        ui.separator();
    }
}

impl Workspace {
    pub(super) fn poll_camera(&mut self, ctx: &Context) {
        let Some(task) = self.camera_tool.pending.as_mut() else {
            return;
        };
        if self.selected.as_ref() != Some(&task.path)
            || self.edits.get(&task.path).copied().unwrap_or_default() != task.edits
            || self.embedded
            || self.mode == Mode::AlternateRequired
        {
            task.stale = true;
        }
        let response = match task.result.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("估算任务中断".to_owned()),
            Ok(r) => r,
        };
        let task = self.camera_tool.pending.take().unwrap();
        let message = if task.stale {
            "选中照片或调整已变化，估算结果未应用".to_owned()
        } else {
            match response {
                Ok(m) => {
                    self.change_edit(
                        ctx,
                        Edits {
                            camera_fit: Some(m.fit),
                            ..task.edits
                        },
                    );
                    let tone = if m.fit.tone {
                        "色调和颜色"
                    } else {
                        "保留原色调"
                    };
                    let geo = if m.fit.geometry {
                        "已校正径向偏移"
                    } else {
                        "保留原几何"
                    };
                    format!("已估算机内观感 · {tone} · {geo} · 匹配 {} 区", m.matched)
                }
                Err(e) => format!("无法估算机内观感 · {e}"),
            }
        };
        self.camera_tool.message = Some((task.path, message.clone()));
        self.status = message;
    }
}
