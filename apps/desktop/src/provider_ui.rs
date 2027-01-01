//! Explicit user-controlled setup for a locally authorised, vendor-neutral
//! RGB16 provider. Validation runs on a background thread and does not send photos.
use eframe::egui;
use nefkon_core::{
    local_provider::{self, LocalProvider, State},
    preferences,
};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
};

type RegistrationResult = Result<(LocalProvider, Option<String>), String>;
#[derive(Default)]
pub(super) struct ProviderUi {
    pub(super) state: State,
    path: String,
    feedback: String,
    pending: Option<mpsc::Receiver<RegistrationResult>>,
    restart: bool,
    authorized: bool,
    activate_on_restart: bool,
}
impl ProviderUi {
    pub(super) fn with_state(state: State) -> Self {
        let path = match &state {
            State::Ready(p) => p.adapter.display().to_string(),
            _ => String::new(),
        };
        Self {
            state,
            path,
            ..Default::default()
        }
    }
    pub(super) fn pending_auto(&self) -> bool {
        self.restart && self.activate_on_restart
    }
    pub(super) fn mode_changed(&mut self) {
        self.activate_on_restart = false;
    }
    /// Returns true only on explicit disconnection. The active provider
    /// remains immutable for existing export queues, so the next launch
    /// switches providers without interrupting or changing pending jobs.
    pub(super) fn controls(&mut self, ui: &mut egui::Ui, preference: Option<&Path>) -> bool {
        ui.horizontal_wrapped(|ui| {
            ui.hyperlink_to("获取 Nikon SDK", local_provider::OFFICIAL_SDK_URL);
        });
        match &self.state {
            State::Absent => {
                ui.weak("未接入 SDK");
            }
            State::Disabled => {
                ui.weak("已断开 SDK");
            }
            State::Ready(p) => {
                ui.label(format!(
                    "{} · SDK {}",
                    p.info.adapter_name, p.info.runtime_version
                ));
                ui.weak(format!(
                    "{} · {} 项依赖通过校验",
                    p.info.adapter_version,
                    p.dependencies.len()
                ));
                #[cfg(windows)]
                if p.info.render_protocols.contains(&3) {
                    ui.label(egui::RichText::new("快速显影 · v3 可用").color(crate::studio::ORANGE));
                    ui.weak("兼容 RAW 的连续曝光和白平衡可复用本地显影会话。");
                } else {
                    ui.label("标准显影 · v1/v2");
                    ui.weak("选择支持 v3 的本地适配器可加速连续调整；无需移除当前适配器。");
                }
            }
            State::Invalid(e) => {
                ui.colored_label(ui.visuals().warn_fg_color, format!("接入无效：{e}"));
            }
        }
        ui.weak("接入一次，重启生效，升级自动保留。");
        ui.collapsing("接入教程", |ui| {
            ui.label("1. 从官网获取并安装本地 Nikon SDK。");
            #[cfg(target_os = "macos")]
            ui.label("2. 用本地 SDK 构建 Mac 适配器，选择生成的 nefkon-local-render 可执行文件。");
            #[cfg(windows)]
            ui.label("2. 准备兼容适配器 EXE，或将它与所需运行库打包成 ZIP。");
            ui.label("3. 浏览适配器，确认授权并验证接入。");
            ui.label("4. 重启 NefKon，开始原厂显影。");
            if ui.button("打开完整接入指南").clicked()
                && let Some(guide) = std::env::current_exe()
                    .ok()
                    .and_then(|p| {
                        p.parent().map(|d| {
                            d.join(if cfg!(target_os = "macos") {
                                "../Resources/LOCAL_PROVIDER.md"
                            } else {
                                "LOCAL_PROVIDER.md"
                            })
                        })
                    })
                    .filter(|p| p.is_file())
                && let Err(e) = crate::platform::open_local(&guide)
            {
                self.feedback = format!("打开指南失败：{e}");
            }
        });
        let busy = self.pending.is_some();
        let mut disconnect = false;
        ui.add_enabled_ui(!busy && preference.is_some(), |ui| {
            ui.horizontal_wrapped(|ui| {
                let available = ui.available_width();
                let width = if available >= 292. {
                    available - 96.
                } else {
                    available
                };
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.path)
                        .hint_text(if cfg!(windows) {
                            "兼容适配器 ZIP / EXE 路径"
                        } else {
                            "Mac 适配器 nefkon-local-render 路径"
                        })
                        .desired_width(width.max(80.)),
                );
                // The upstream text widget exposes a value but does not handle
                // AccessKit SetValue. Implement it for this explicit path field.
                use egui::accesskit::{Action, ActionData};
                let requested = ui.input(|input| {
                    input
                        .accesskit_action_requests(response.id, Action::SetValue)
                        .filter_map(|request| match &request.data {
                            Some(ActionData::Value(v)) => Some(v.to_string()),
                            _ => None,
                        })
                        .last()
                });
                if let Some(v) = requested
                    && v.len() <= 32768
                    && !v.contains('\0')
                {
                    self.path = v;
                }
                ui.ctx().accesskit_node_builder(response.id, |builder| {
                    builder.set_label("本地适配器路径");
                    builder.add_action(Action::SetValue);
                });
                if ui.button("浏览适配器").clicked() {
                    let dialog = rfd::FileDialog::new();
                    #[cfg(target_os = "macos")]
                    let dialog = if let Some(dir) = std::env::home_dir()
                        .map(|h| {
                            h.join("Library/Application Support/NefKon/local-provider/nikon-1.47.1")
                        })
                        .filter(|p| p.is_dir())
                    {
                        dialog.set_directory(dir)
                    } else {
                        dialog
                    };
                    #[cfg(windows)]
                    let dialog = dialog.add_filter("Windows x64 适配器", &["exe", "zip"]);
                    if let Some(p) = dialog.pick_file() {
                        self.path = p.display().to_string();
                    }
                }
            });
            ui.checkbox(&mut self.authorized, "我已获得本地 SDK 和适配器的使用授权");
            if ui
                .add_enabled(self.authorized, egui::Button::new("验证并接入"))
                .clicked()
            {
                let selected = PathBuf::from(self.path.trim());
                let target = preference.unwrap().to_owned();
                if !selected.is_absolute() {
                    self.feedback = "请选择本地适配器的完整绝对路径".into();
                } else {
                    let (tx, rx) = mpsc::channel();
                    self.pending = Some(rx);
                    self.feedback = "校验适配器、SDK 版本与本地资源……".into();
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let result = (|| -> Result<(LocalProvider, Option<String>), String> {
                            let p = local_provider::register_selected(&selected, &target)
                                .map_err(|e| e.to_string())?;
                            let warning = preferences::update_engine(&target, true, false)
                                .err()
                                .map(|e| e.to_string());
                            Ok((p, warning))
                        })();
                        let _ = tx.send(result);
                        ctx.request_repaint();
                    });
                }
            }
            if !matches!(self.state, State::Absent | State::Disabled)
                && ui.button("断开本地 SDK").clicked()
            {
                let p = preference.unwrap();
                match local_provider::save(p, None) {
                    Ok(()) => {
                        let _ = preferences::update_engine(p, false, true);
                        self.state = State::Disabled;
                        self.feedback = "已断开；当前及下次启动使用独立显影".into();
                        self.restart = true;
                        self.activate_on_restart = false;
                        disconnect = true;
                    }
                    Err(e) => self.feedback = format!("断开失败：{e}"),
                }
            }
        });
        if let Some(rx) = self.pending.as_ref() {
            match rx.try_recv() {
                Ok(result) => {
                    self.pending = None;
                    match result {
                        Ok((p, warning)) => {
                            self.path = p.adapter.display().to_string();
                            self.state = State::Ready(p);
                            self.restart = true;
                            self.activate_on_restart = true;
                            self.feedback = if let Some(warning) = warning {
                                format!(
                                    "适配器已保存；默认模式未更新：{warning}。重启后可手动选自动显影。"
                                )
                            } else {
                                "验证成功。重新打开 NefKon 自动使用本地 SDK；当前任务不受影响。"
                                    .into()
                            };
                        }
                        Err(e) => self.feedback = format!("接入失败：{e}"),
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.feedback = "验证未完成".into();
                }
                Err(mpsc::TryRecvError::Empty) => ui
                    .ctx()
                    .request_repaint_after(std::time::Duration::from_millis(150)),
            }
        }
        if !self.feedback.is_empty() {
            ui.label(&self.feedback);
        }
        disconnect
    }
}
