//! Categorized preferences with live preview and an explicit persistent footer.
//! Palette, typography and motion follow the existing photo workspace.
use super::*;
use nefkon_core::preferences::{self, Preferences, WorkspaceAppearance};
use studio::Icon;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Page {
    #[default]
    Appearance,
    Workspace,
    Viewer,
    Workflow,
}
impl Page {
    const ALL: [Self; 4] = [
        Self::Appearance,
        Self::Workspace,
        Self::Viewer,
        Self::Workflow,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Appearance => "界面与辅助功能",
            Self::Workspace => "工作区",
            Self::Viewer => "照片查看",
            Self::Workflow => "处理与元数据",
        }
    }
    fn short_label(self) -> &'static str {
        match self {
            Self::Appearance => "界面",
            Self::Workspace => "工作区",
            Self::Viewer => "查看",
            Self::Workflow => "处理",
        }
    }
    fn icon(self) -> Icon {
        match self {
            Self::Appearance => Icon::Display,
            Self::Workspace => Icon::Panel,
            Self::Viewer => Icon::Mode(ViewMode::Single),
            Self::Workflow => Icon::Options,
        }
    }
    fn subtitle(self) -> &'static str {
        match self {
            Self::Appearance => "调整显示比例、面板样式与动态效果。",
            Self::Workspace => "决定工作区中保留哪些面板和快捷操作。",
            Self::Viewer => "设置浏览时显示的信息和默认缩略图大小。",
            Self::Workflow => "管理显影引擎、工具推荐与记录保存方式。",
        }
    }
}

// One search index points to the existing controls, never a second copy of the
// settings state. Aliases cover common product names, abbreviations and terms.
#[derive(Clone, Copy)]
struct SettingTopic {
    page: Page,
    title: &'static str,
    keywords: &'static str,
}
const TOPICS: &[SettingTopic] = &[
    SettingTopic {
        page: Page::Appearance,
        title: "界面外观",
        keywords: "NefKon 尼康 工坊 经典 主题 样式 外观 界面 theme",
    },
    SettingTopic {
        page: Page::Appearance,
        title: "调整工具组织",
        keywords: "尼康 NX Lightroom LR 工坊式 分组 面板 样式 布局 调整工具",
    },
    SettingTopic {
        page: Page::Appearance,
        title: "界面显示",
        keywords: "比例 缩放 文字 字体 大小 DPI Retina 高分屏 UI scale",
    },
    #[cfg(windows)]
    SettingTopic {
        page: Page::Appearance,
        title: "图形渲染",
        keywords: "Vulkan DirectX DX12 GPU 图形 显卡 启动 渲染器",
    },
    SettingTopic {
        page: Page::Appearance,
        title: "辅助功能",
        keywords: "减少 界面 动画 动效 动态 无障碍 accessibility motion",
    },
    SettingTopic {
        page: Page::Appearance,
        title: "快捷键参考",
        keywords: "键盘 快捷键 复制 粘贴 撤销 旋转 shortcuts keyboard",
    },
    SettingTopic {
        page: Page::Workspace,
        title: "面板",
        keywords: "工作区 文件导航 调整面板 胶片栏 方向 直方图 侧栏 strip panel",
    },
    SettingTopic {
        page: Page::Workspace,
        title: "导航内容",
        keywords: "导航窗口 收藏夹 相册 目录 文件夹 albums favorites navigator",
    },
    SettingTopic {
        page: Page::Workspace,
        title: "工具栏",
        keywords: "工具栏 图标 自定义 快捷操作 导入 导出 打印 幻灯片 视频 外部编辑 toolbar",
    },
    SettingTopic {
        page: Page::Viewer,
        title: "照片辅助信息",
        keywords: "焦点 信息叠加 辅助网格 照片查看 focus overlay grid",
    },
    SettingTopic {
        page: Page::Viewer,
        title: "浏览器",
        keywords: "缩略图 尺寸 大小 浏览器 图库 thumbnail size",
    },
    SettingTopic {
        page: Page::Workflow,
        title: "显影引擎",
        keywords: "RAW Rust Nikon 原厂 自动 机内 色调 引擎 显影 engine Core Image Apple macOS",
    },
    SettingTopic {
        page: Page::Workflow,
        title: "可选 SDK 与适配器",
        keywords: "SDK Nikon EXE ZIP 适配器 接入 安装 原厂 renderer adapter",
    },
    SettingTopic {
        page: Page::Workflow,
        title: "工具管理",
        keywords: "常用 工具 推荐 排序 习惯 使用记录 复位 recommender",
    },
    SettingTopic {
        page: Page::Workflow,
        title: "元数据与保存",
        keywords: "元数据 保存 记录 预设 XMP IPTC 旁文件 metadata",
    },
];
const SEARCH_OPEN: &str = "nefkon.settings.search.open";
const SEARCH_QUERY: &str = "nefkon.settings.search.query";
const SEARCH_TARGET: &str = "nefkon.settings.search.target";
const PENDING: &str = "nefkon.settings.pending";

fn matching_topics(query: &str) -> impl Iterator<Item = &'static SettingTopic> + '_ {
    let query = query.trim().to_lowercase();
    TOPICS.iter().filter(move |topic| {
        !query.is_empty()
            && query.split_whitespace().all(|term| {
                topic.title.to_lowercase().contains(term)
                    || topic.keywords.to_lowercase().contains(term)
                    || topic.page.label().contains(term)
            })
    })
}
fn search_open(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::new(SEARCH_OPEN)))
        .unwrap_or(false)
}
fn close_search(ctx: &Context) -> bool {
    if !search_open(ctx) {
        return false;
    }
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new(SEARCH_OPEN), false);
        d.remove::<String>(egui::Id::new(SEARCH_QUERY));
    });
    true
}
fn jump_to_topic(ctx: &Context, page: &mut Page, topic: SettingTopic) {
    *page = topic.page;
    close_search(ctx);
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(SEARCH_TARGET), topic.title.to_owned()));
    ctx.request_repaint();
}
fn mark_pending(ctx: &Context) {
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new(PENDING), true);
        d.remove::<(String, bool)>(egui::Id::new("nefkon.settings.feedback"));
    });
}
fn pending(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::new(PENDING)))
        .unwrap_or(false)
}
fn save_hint(ctx: &Context) -> String {
    if pending(ctx) {
        "有待保存的设置"
    } else {
        "外观与布局即时保存 · 面板等需保存"
    }
    .into()
}
fn small_hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).small().weak());
}
fn deferred_toggle(ui: &mut Ui, title: &str, value: &mut bool) {
    if toggle(ui, title, value) {
        mark_pending(ui.ctx());
    }
}

// Shared visual grouping; native Mac toolbar and Windows navigation use
// the same icon vocabulary and setting labels.
fn group(ui: &mut Ui, icon: Icon, title: &str, body: impl FnOnce(&mut Ui)) {
    group_density(ui, icon, title, false, body);
}

fn group_density(ui: &mut Ui, icon: Icon, title: &str, compact: bool, body: impl FnOnce(&mut Ui)) {
    ui.add_space(if compact { 0. } else { 5. });
    let target = ui
        .ctx()
        .data(|d| d.get_temp::<String>(egui::Id::new(SEARCH_TARGET)));
    let located = target.as_deref() == Some(title);
    let heading = ui.horizontal(|ui| {
        let size = if compact { 16. } else { 20. };
        let (rect, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
        let color = if located {
            ACCENT
        } else {
            ui.visuals().weak_text_color()
        };
        icon.paint(ui.painter(), rect.center(), color);
        ui.label(RichText::new(title).strong().color(if located {
            ACCENT
        } else {
            ui.visuals().text_color()
        }));
    });
    if located {
        ui.scroll_to_rect(heading.response.rect, Some(egui::Align::Min));
        ui.ctx()
            .data_mut(|d| d.remove::<String>(egui::Id::new(SEARCH_TARGET)));
    }
    let margin = if compact { 6 } else if ui.available_width() < 330. { 8 } else { 12 };
    egui::Frame::new()
        .fill(studio::BAR)
        .stroke((1., Color32::from_gray(53)))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(margin, if compact { 3 } else { 9 }))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = if compact { 3. } else { 5. };
            body(ui);
        });
}
fn page_button(ui: &mut Ui, page: Page, active: bool, width: f32, caption: Option<&str>) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 32.), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            active,
            page.label(),
        )
    });
    let selected = motion::progress(
        ui.ctx(),
        response.id.with("page-selected"),
        active,
        motion::Token::Selection,
    );
    let hover = motion::progress(
        ui.ctx(),
        response.id.with("page-hover"),
        response.hovered() || response.has_focus(),
        motion::Token::Hover,
    );
    let p = ui.painter();
    if hover > 0.001 {
        p.rect_filled(rect, 7., Color32::from_gray(58).gamma_multiply(hover));
    }
    if selected > 0.001 {
        p.rect_filled(rect, 7., studio::SELECTED.gamma_multiply(selected));
    }
    if response.has_focus() {
        p.rect_stroke(rect, 7., (1., ACCENT), egui::StrokeKind::Inside);
    }
    let color = motion::color(ui.visuals().text_color(), ACCENT, selected);
    let text = caption.map(|caption| {
        p.layout_no_wrap(caption.into(), egui::TextStyle::Body.resolve(ui.style()), color)
    });
    if let Some(text) = text.filter(|text| text.size().x + 34. <= rect.width()) {
        page.icon()
            .paint(p, rect.left_center() + vec2(16., 0.), color);
        p.galley(
            rect.left_center() + vec2(31., -0.5 * text.size().y),
            text,
            color,
        );
    } else {
        page.icon().paint(p, rect.center(), color);
    }
    #[cfg(test)]
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(("settings.nav.bounds", page)), rect));
    response.on_hover_text(page.label()).clicked()
}
fn compact_page_captions(ui: &Ui, width: f32) -> [Option<&'static str>; 4] {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let fits = |labels: [&str; 4]| labels.iter().all(|label| {
        ui.painter().layout_no_wrap((*label).into(), font.clone(), Color32::WHITE).size().x + 34. <= width
    });
    let long = Page::ALL.map(Page::label);
    let short = Page::ALL.map(Page::short_label);
    if fits(long) { long.map(Some) } else if fits(short) { short.map(Some) } else { [None; 4] }
}
fn compact_pages(ui: &mut Ui, page: &mut Page) {
    // Use the dialog's remaining content height, not just the outer window.
    // A compact desktop window loses additional height to its own title/footer.
    let count = if ui.available_height() < 250. || ui.ctx().content_rect().height() < 310. {
        4
    } else {
        2
    };
    let width = ((ui.available_width() - ui.spacing().item_spacing.x * (count - 1) as f32)
        / count as f32)
        .max(24.);
    // All tabs share a caption strategy: full labels, then short labels,
    // then icon-only. Never mix one visible label with three unidentified icons.
    let captions = compact_page_captions(ui, width);
    for (row_index, row) in Page::ALL.chunks(count).enumerate() {
        ui.horizontal(|ui| {
            for (index, &p) in row.iter().enumerate() {
                if page_button(ui, p, *page == p, width, captions[row_index * count + index]) {
                    *page = p;
                    close_search(ui.ctx());
                }
            }
        });
    }
}
// One focusable checkbox covers the complete row. Do not create a separate
// accessible text label and an unlabeled checkbox with duplicate widget info.
fn toggle(ui: &mut Ui, title: &str, value: &mut bool) -> bool {
    let icon = ui.spacing().icon_width.max(14.);
    let switch = cfg!(any(windows, target_os = "macos"));
    let width = if switch { 32. } else { icon };
    let label = ui.painter().layout(
        title.into(),
        egui::TextStyle::Body.resolve(ui.style()),
        Color32::PLACEHOLDER,
        (ui.available_width() - width - 15.).max(16.),
    );
    let height = ui
        .spacing()
        .interact_size
        .y
        .max(24.)
        .max(label.size().y + 8.);
    let (rect, mut response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *value, title)
    });
    let visuals = *ui.style().interact(&response);
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(rect, visuals.corner_radius, visuals.weak_bg_fill);
    }
    let box_rect = egui::Rect::from_center_size(
        egui::pos2(rect.right() - width * 0.5 - 3., rect.center().y),
        vec2(width, if switch { 18. } else { icon }),
    );
    let text_rect =
        egui::Rect::from_min_max(rect.min, egui::pos2(box_rect.left() - 5., rect.bottom()));
    ui.painter().with_clip_rect(text_rect).galley(
        rect.left_center() + vec2(2., -label.size().y * 0.5),
        label,
        visuals.text_color(),
    );
    if switch {
        let progress = motion::progress(
            ui.ctx(),
            response.id.with("settings-toggle"),
            *value,
            motion::Token::Selection,
        );
        let track = motion::color(Color32::from_gray(92), ACCENT, progress);
        ui.painter().rect_filled(box_rect, 9., track);
        let x = egui::lerp(box_rect.left() + 9. ..=box_rect.right() - 9., progress);
        ui.painter()
            .circle_filled(egui::pos2(x, box_rect.center().y), 7., Color32::WHITE);
        if response.has_focus() {
            ui.painter().rect_stroke(
                box_rect.expand(2.),
                11.,
                (1., ACCENT),
                egui::StrokeKind::Outside,
            );
        }
        return response.changed();
    }
    ui.painter().rect(
        box_rect,
        visuals.corner_radius,
        visuals.bg_fill,
        visuals.bg_stroke,
        egui::StrokeKind::Inside,
    );
    if *value {
        let mark = box_rect.shrink(3.);
        ui.painter().add(egui::Shape::line(
            vec![
                egui::pos2(mark.left(), mark.center().y),
                egui::pos2(mark.center().x, mark.bottom()),
                mark.right_top(),
            ],
            visuals.fg_stroke,
        ));
    }
    response.changed()
}

fn settings_search(ui: &mut Ui, page: &mut Page) {
    let id = egui::Id::new(SEARCH_QUERY);
    let mut query = ui
        .ctx()
        .data(|d| d.get_temp::<String>(id))
        .unwrap_or_default();
    // TextEdit exposes a value through AccessKit but does not handle SetValue itself.
    use egui::accesskit::{Action, ActionData};
    if let Some(value) = ui.input(|input| {
        input.accesskit_action_requests(id, Action::SetValue)
            .filter_map(|request| match &request.data {
                Some(ActionData::Value(value)) => Some(value.to_string()),
                _ => None,
            })
            .last()
    }) {
        query = value.chars().filter(|c| *c != '\0').take(80).collect();
    }
    let response = ui.add(
        egui::TextEdit::singleline(&mut query)
            .id(id)
            .hint_text("搜索比例、工具栏、SDK…")
            .desired_width(ui.available_width())
            .char_limit(80),
    );
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label("查找设置");
        node.add_action(Action::SetValue);
    });
    ui.ctx().data_mut(|d| d.insert_temp(id, query.clone()));
    if query.trim().is_empty() {
        small_hint(ui, "输入设置名称或关键词，直接定位到对应选项。");
        return;
    }
    let mut results = matching_topics(&query).peekable();
    if results.peek().is_none() {
        small_hint(ui, "没有匹配的设置，试试其他关键词。");
        return;
    }
    let enter = response.has_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    for (index, topic) in results.enumerate() {
        let btn = ui.add_sized(
            [ui.available_width(), 28.],
            egui::Button::new(format!("{}  /  {}", topic.page.label(), topic.title)),
        );
        #[cfg(test)]
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                egui::Id::new(("settings.search.result", topic.title)),
                btn.rect,
            )
        });
        if btn.clicked() || (enter && index == 0) {
            jump_to_topic(ui.ctx(), page, *topic);
            break;
        }
    }
}

#[derive(Clone, Copy)]
enum ChoicePreview {
    Appearance(Appearance),
    Layout(AdjustmentLayout),
}
fn visual_choice(
    ui: &mut Ui,
    width: f32,
    title: &str,
    help: &str,
    selected: bool,
    preview: ChoicePreview,
    compact_body: bool,
) -> bool {
    // In a short viewport use an inline miniature, not a tall stacked
    // mockup whose identifying caption would start below the visible scroll.
    let inline = compact_body && width >= 106.;
    let preview_height = if inline { 22. } else if compact_body { 26. } else { 46. };
    let preview_width = if inline { (width * 0.28).clamp(24., 42.) } else { (width - 16.).max(10.) };
    let label_width = if inline { (width - preview_width - 34.).max(10.) } else { (width - 8.).max(10.) };
    let base_height: f32 = if inline { 34. } else if compact_body { 62. } else { 90. };
    let label_height = ui.painter().layout(
        title.to_owned(),
        egui::TextStyle::Button.resolve(ui.style()),
        Color32::PLACEHOLDER,
        label_width,
    ).size().y;
    let height = if inline { base_height.max(label_height + 8.) } else {
        base_height.max(8. + preview_height + 6. + label_height + 6.)
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), selected, title)
    });
    let glow = motion::progress(
        ui.ctx(),
        response.id.with("choice"),
        selected,
        motion::Token::Selection,
    );
    let border = if response.has_focus() || selected {
        ACCENT
    } else if response.hovered() {
        Color32::from_gray(92)
    } else {
        Color32::from_gray(59)
    };
    let p = ui.painter();
    p.rect(
        rect,
        8.,
        motion::color(Color32::from_gray(38), studio::SELECTED, glow),
        (1., border),
        egui::StrokeKind::Inside,
    );
    let image = egui::Rect::from_min_size(
        if inline { rect.left_center() + vec2(6., -preview_height / 2.) } else { rect.min + vec2(8., 8.) },
        vec2(preview_width, preview_height),
    );
    let p = p.with_clip_rect(image);
    let at = |x: f32, y: f32, w: f32, h: f32| {
        egui::Rect::from_min_size(
            image.min + image.size() * vec2(x, y),
            image.size() * vec2(w, h),
        )
    };
    let block = |x, y, w, h, r: f32, c: Color32| p.rect_filled(at(x, y, w, h), r, c);
    let bg = Color32::from_gray(26);
    let panel = Color32::from_gray(54);
    let line = Color32::from_gray(110);
    p.rect_filled(image, 4., bg);
    match preview {
        ChoicePreview::Appearance(appearance) => {
            let (surface, rounding, gap) = match appearance {
                Appearance::Studio => (Color32::from_rgb(53, 55, 60), 3., 0.02),
                Appearance::Reference => (Color32::from_gray(74), 1.5, 0.01),
                Appearance::Classic => (Color32::from_gray(92), 0., 0.),
            };
            block(0.02, 0.04, 0.96, 0.13, rounding, surface);
            block(0.02, 0.20, 0.17, 0.73, rounding, surface);
            block(0.74, 0.20, 0.24, 0.73, rounding, surface);
            block(
                0.19 + gap,
                0.27,
                0.55 - gap * 2.,
                0.54,
                rounding,
                Color32::from_rgb(74, 112, 151),
            );
            block(
                0.19 + gap,
                0.55,
                0.55 - gap * 2.,
                0.26,
                rounding,
                Color32::from_rgb(101, 128, 92),
            );
            for y in [0.28, 0.42, 0.56, 0.70] {
                block(0.78, y, 0.15, 0.035, 0., line);
            }
        }
        ChoicePreview::Layout(layout) => {
            block(0.06, 0.06, 0.88, 0.14, 2., panel);
            // Both styles have the same controls; the divisions illustrate grouping.
            match layout {
                AdjustmentLayout::Workshop => {
                    for y in [0.25, 0.45, 0.65] {
                        block(0.06, y, 0.88, 0.15, 2., panel);
                        block(0.12, y + 0.055, 0.19, 0.035, 1., line);
                        block(0.40, y + 0.055, 0.44, 0.035, 1., line);
                    }
                }
                AdjustmentLayout::Lightroom => {
                    for y in [0.26, 0.62] {
                        block(0.06, y, 0.88, 0.30, 2., panel);
                    }
                    for y in [0.32, 0.42, 0.68, 0.78] {
                        block(0.12, y, 0.15, 0.035, 1., line);
                        block(0.34, y, 0.49, 0.035, 1., line);
                        block(0.58, y - 0.018, 0.045, 0.07, 1., ACCENT);
                    }
                }
            }
        }
    }
    let p = ui.painter();
    if selected {
        // A visible check accompanies the color cue, including high contrast.
        let center = if inline { rect.right_center() + vec2(-10., 0.) } else { rect.right_top() + vec2(-10., 10.) };
        p.circle_filled(center, 6., ACCENT);
        p.add(egui::Shape::line(
            vec![
                center + vec2(-3., 0.),
                center + vec2(-1., 2.),
                center + vec2(3., -2.),
            ],
            (1.5, Color32::from_gray(24)),
        ));
    }
    let color = if selected {
        ACCENT
    } else {
        ui.visuals().text_color()
    };
    // Use layout rather than a fixed label width; a compact viewport keeps
    // the full title and accessibility name even when space shrinks.
    let label = p.layout(
        title.to_owned(),
        egui::TextStyle::Button.resolve(ui.style()),
        color,
        label_width,
    );
    let label_pos = if inline {
        egui::pos2(image.right() + 6., rect.center().y - label.size().y / 2.)
    } else {
        egui::pos2(rect.center().x - label.size().x / 2., rect.bottom() - 6. - label.size().y)
    };
    #[cfg(test)]
    let label_rect = egui::Rect::from_min_size(label_pos, label.size());
    p.with_clip_rect(rect.shrink(3.)).galley(label_pos, label, color);
    #[cfg(test)]
    ui.ctx().data_mut(|d| {
        d.insert_temp(egui::Id::new(("settings.choice.bounds", title)), rect);
        d.insert_temp(egui::Id::new(("settings.choice.title.bounds", title)), label_rect);
        d.insert_temp(egui::Id::new(("settings.choice.preview.bounds", title)), image);
    });
    response.on_hover_text(help).clicked()
}
fn grid_choices<T: Copy>(
    ui: &mut Ui,
    choices: &[(T, &'static str, &'static str, ChoicePreview)],
    compact_body: bool,
    active: impl Fn(T) -> bool,
) -> Option<T> {
    let columns = if ui.available_width() >= 320. || choices.len() <= 2 {
        choices.len()
    } else {
        2
    };
    let width = ((ui.available_width()
        - (columns.saturating_sub(1)) as f32 * ui.spacing().item_spacing.x)
        / columns as f32)
        .max(24.);
    let mut picked = None;
    for row in choices.chunks(columns) {
        ui.horizontal(|ui| {
            for &(choice, title, help, preview) in row {
                if visual_choice(ui, width, title, help, active(choice), preview, compact_body) {
                    picked = Some(choice);
                }
            }
        });
    }
    picked
}

fn vertical_divider(ui: &mut Ui, height: f32) {
    // A generic separator in a horizontal auto-sized window consumes the
    // entire available viewport height, pushing the footer below the screen.
    let (rect, _) = ui.allocate_exact_size(vec2(1., height), egui::Sense::hover());
    ui.painter().vline(
        rect.center().x,
        rect.y_range(),
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
}

pub(super) fn appearance_from_preference(appearance: WorkspaceAppearance) -> Appearance {
    match appearance {
        WorkspaceAppearance::Studio => Appearance::Studio,
        WorkspaceAppearance::Reference => Appearance::Reference,
        WorkspaceAppearance::Classic => Appearance::Classic,
    }
}
fn appearance_preference(appearance: Appearance) -> WorkspaceAppearance {
    match appearance {
        Appearance::Studio => WorkspaceAppearance::Studio,
        Appearance::Reference => WorkspaceAppearance::Reference,
        Appearance::Classic => WorkspaceAppearance::Classic,
    }
}

impl Workspace {
    pub(super) fn set_workspace_appearance(&mut self, ctx: &Context, appearance: Appearance) {
        if appearance == Appearance::Classic {
            self.tool_search.clear();
            components::set_filter(ctx, "");
        }
        components::set_mode(ctx, appearance);
        if !self.reference_layout
            && let Some(path) = self.preference_path.as_ref()
            && let Err(e) =
                preferences::update_workspace_appearance(path, appearance_preference(appearance))
        {
            self.status = format!("工作区外观设置未保存：{e}");
        }
    }

    fn settings_options(&self, ctx: &Context) -> Preferences {
        Preferences {
            show_navigation: self.show_navigation,
            show_toolbar: self.show_toolbar,
            toolbar_icons_only: self.icons_only,
            hidden_commands: self.hidden_commands.clone(),
            show_navigator: self.show_navigator,
            show_favorites: self.show_favorites,
            show_albums: self.show_albums,
            show_inspector: self.show_inspector,
            show_strip: self.show_strip,
            strip_vertical: self.strip_vertical,
            show_focus: self.show_focus,
            show_overlay: self.show_overlay,
            show_grid: self.show_grid,
            histogram_open: self.histogram_open,
            thumb_size: self.thumb_size,
            automatic_engine: self.mode == Mode::Auto || {
                #[cfg(any(windows, target_os = "macos"))]
                {
                    self.local_provider_ui.pending_auto()
                }
                #[cfg(not(any(windows, target_os = "macos")))]
                {
                    false
                }
            },
            camera_matched_engine: self.mode == Mode::CameraMatched,
            reduced_motion: motion::user_reduced_motion(ctx),
            workspace_appearance: appearance_preference(components::mode(ctx)),
            ui_scale_percent: self.ui_scale,
            adjustment_layout: self.adjustment_layout,
            favorites: self.favorites.clone(),
            ..Default::default()
        }
    }

    fn save_settings_options(&mut self, ctx: &Context) -> Result<(), String> {
        let path = self
            .preference_path
            .as_ref()
            .ok_or("当前环境没有设置文件目录")?;
        self.favorites = preferences::save_options_with_engine(
            path,
            self.settings_options(ctx),
            !self.mode.requires_specific_engine(),
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }
    fn reset_settings_options(&mut self, ctx: &Context) -> Result<(), String> {
        let path = self
            .preference_path
            .as_ref()
            .ok_or("当前环境没有设置文件目录")?;
        let p = preferences::reset_options(path).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        let renderer_path = path.clone();
        self.apply_preferences(ctx, p, false);
        ctx.set_zoom_factor(f32::from(self.ui_scale) / 100.);
        self.ui_scale_error = None;
        #[cfg(windows)]
        display_backend::reset(ctx, &renderer_path).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub(super) fn settings_allow_shortcuts(&self, _ctx: &Context) -> bool {
        #[cfg(target_os = "macos")]
        if self.preference_dialog && self.mac_chrome.separate_settings {
            return _ctx.input(|i| i.focused);
        }
        !self.preference_dialog
    }

    pub(super) fn open_settings(&mut self, ctx: &Context) {
        if !self.preference_dialog {
            close_search(ctx);
            ctx.data_mut(|d| {
                d.remove::<(String, bool)>(egui::Id::new("nefkon.settings.feedback"));
                d.remove::<String>(egui::Id::new(SEARCH_TARGET));
            });
        }
        #[cfg(target_os = "macos")]
        if !self.preference_dialog {
            self.mac_chrome.separate_settings =
                !ctx.embed_viewports() && self.mac_chrome.native.separate_settings();
            ctx.data_mut(|d| d.remove::<(String, bool)>(egui::Id::new("nefkon.settings.feedback")));
        } else if self.mac_chrome.separate_settings {
            ctx.send_viewport_cmd_to(
                egui::ViewportId::from_hash_of("nefkon.settings.window"),
                egui::ViewportCommand::Focus,
            );
        }
        self.preference_dialog = true;
        ctx.request_repaint();
    }

    pub(super) fn open_engine_settings(&mut self, ctx: &Context) {
        close_search(ctx);
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("nefkon.settings.page"), Page::Workflow));
        self.open_settings(ctx);
    }

    #[cfg(target_os = "macos")]
    fn mac_settings_window(&mut self, ctx: &Context) -> bool {
        if !self.preference_dialog {
            return true;
        }
        let id = egui::ViewportId::from_hash_of("nefkon.settings.window");
        // A normal, resizable application window, not an overlay, floating tool
        // palette, or sheet belonging to the photo window. AppKit supplies
        // the titlebar and preference categories after winit creates it.
        let builder = egui::ViewportBuilder::default()
            .with_title("NefKon 设置")
            .with_active(true)
            .with_decorations(true)
            .with_titlebar_shown(true)
            .with_titlebar_buttons_shown(true)
            .with_title_shown(true)
            .with_fullsize_content_view(false)
            .with_window_level(egui::WindowLevel::Normal)
            .with_inner_size([660., 510.])
            .with_min_inner_size([440., 300.])
            .with_resizable(true)
            .with_maximize_button(false);
        ctx.show_viewport_immediate(id, builder, |child, class| {
            if class == egui::ViewportClass::Embedded {
                return false;
            }
            let escaped = !egui::Popup::is_any_open(child)
                && child.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
            let close_shortcut = child.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::W));
            if child.input(|i| i.viewport().close_requested()) || close_shortcut
                || (escaped && !close_search(child))
            {
                self.preference_dialog = false;
                child.request_repaint_of(egui::ViewportId::ROOT);
                return true;
            }
            let mut page = child
                .data(|d| d.get_temp::<Page>(egui::Id::new("nefkon.settings.page")))
                .unwrap_or_default();
            let mut save = child.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::S));
            let native = self
                .mac_chrome
                .native
                .settings_page(page as u8, &mut save)
                .and_then(|index| Page::ALL.get(index as usize).copied());
            if native.is_some_and(|tab| tab != page)
                || child.input(|i| {
                    i.pointer.any_pressed()
                        || i.events
                            .iter()
                            .any(|event| matches!(event, egui::Event::Key { pressed: true, .. }))
                })
            {
                child.data_mut(|d| {
                    d.remove::<(String, bool)>(egui::Id::new("nefkon.settings.feedback"))
                });
            }
            if let Some(tab) = native {
                if tab != page {
                    close_search(child);
                }
                page = tab;
            }
            self.scale_shortcuts(child);
            self.mac_settings_content(child, page, native.is_some(), save);
            true
        })
    }

    #[cfg(target_os = "macos")]
    fn mac_settings_content(
        &mut self,
        ctx: &Context,
        mut page: Page,
        toolbar: bool,
        mut save: bool,
    ) {
        let mut reset = false;
        egui::TopBottomPanel::bottom("settings-actions")
            .frame(
                egui::Frame::new()
                    .fill(studio::BAR)
                    .inner_margin(egui::Margin::symmetric(20, 12)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let restore = ui
                        .add_sized([82., 26.], egui::Button::new("恢复默认").corner_radius(7))
                        .on_hover_text("保留收藏夹、多屏布局与使用习惯记录");
                    reset = restore.clicked();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let submit = ui
                            .add_sized(
                                [88., 26.],
                                egui::Button::new(
                                    RichText::new("保存设置")
                                        .color(Color32::from_gray(24))
                                        .strong(),
                                )
                                .fill(ACCENT)
                                .corner_radius(7),
                            )
                            .on_hover_text("保存设置  ⌘S");
                        save |= submit.clicked();
                        #[cfg(test)]
                        ctx.data_mut(|d| {
                            d.insert_temp(
                                egui::Id::new("settings.footer.bounds"),
                                restore.rect.union(submit.rect),
                            )
                        });
                        let feedback = ctx.data(|d| {
                            d.get_temp::<(String, bool)>(egui::Id::new("nefkon.settings.feedback"))
                        });
                        let (message, error) = feedback.unwrap_or_else(|| (save_hint(ctx), false));
                        let label = if error {
                            RichText::new(&message).color(ui.visuals().error_fg_color)
                        } else {
                            RichText::new(&message).weak()
                        };
                        ui.add(egui::Label::new(label).truncate())
                            .on_hover_text(message);
                    });
                });
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(studio::STRIP)
                    .inner_margin(egui::Margin::symmetric(22, 16)),
            )
            .show(ctx, |ui| {
                if !toolbar {
                    compact_pages(ui, &mut page);
                    ui.separator();
                }
                self.settings_body(ui, &mut page, ui.available_height());
            });
        self.finish_settings(ctx, page, save, reset);
    }

    pub(super) fn preferences_ui(&mut self, ctx: &Context) {
        #[cfg(target_os = "macos")]
        if self.mac_chrome.separate_settings && self.mac_settings_window(ctx) {
            return;
        }
        let dialog_id = egui::Id::new("nefkon.settings.dialog");
        if self.preference_dialog
            && !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
            && !close_search(ctx)
        {
            self.preference_dialog = false;
        }
        let interactive = self.preference_dialog;
        if interactive {
            self.scale_shortcuts(ctx);
        }
        if !motion::window_retained(ctx, dialog_id, interactive) {
            return;
        }
        let page_id = egui::Id::new("nefkon.settings.page");
        let feedback_id = egui::Id::new("nefkon.settings.feedback");
        let mut page = ctx
            .data(|d| d.get_temp::<Page>(page_id))
            .unwrap_or_default();
        let mut open = interactive;
        let mut save =
            interactive && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::S));
        let mut reset = false;
        let content = ctx.content_rect();
        let available = content.size();
        // Settings is a bounded, centered dialog. Keep title/frame margins,
        // navigation and footer outside the scrolling body at every DPI.
        let width = 700_f32.min((available.x - 36.).max(240.));
        let height = 510_f32.min((available.y - 74.).max(115.));
        let compact = width < 530. || height < 190.;
        // Calculate from the *current* safe content rect. An Area anchor
        // uses the previous frame's measured size, which can briefly place
        // the footer below the edge after a sharp DPI/viewport change.
        let positioned = content.min
            + vec2(
                ((available.x - width - 16.) * 0.5).max(0.),
                ((available.y - height - 42.) * 0.5).max(0.),
            );
        egui::Window::new("设置")
            .id(dialog_id)
            .open(&mut open)
            .enabled(interactive)
            .interactable(interactive)
            .collapsible(false)
            .resizable(false)
            .fixed_pos(positioned)
            .constrain_to(content)
            .fixed_size(vec2(width, height))
            .show(ctx, |ui| {
                motion::popup_entry(ui);
                ui.set_width(width);
                ui.set_height(height);
                egui::TopBottomPanel::bottom("settings-embedded-actions")
                    .exact_height(36.)
                    .resizable(false)
                    .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(2, 4)))
                    .show_inside(ui, |ui| {
                        ui.horizontal(|ui| {
                            let reset_button = Icon::Reset
                                .button(ui, "恢复默认", false, ui.available_width() >= 280.)
                                .on_hover_text("恢复默认（保留收藏夹、多屏布局与使用习惯记录）");
                            reset = reset_button.clicked();
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let save_button = Icon::Save
                                        .button(ui, "保存设置", true, true)
                                        .on_hover_text("保存设置");
                                    save |= save_button.clicked();
                                    #[cfg(test)]
                                    ctx.data_mut(|d| {
                                        d.insert_temp(
                                            egui::Id::new("settings.footer.bounds"),
                                            save_button.rect.union(reset_button.rect),
                                        )
                                    });
                                    let (message, error) = ctx
                                        .data(|d| d.get_temp::<(String, bool)>(feedback_id))
                                        .unwrap_or_else(|| (save_hint(ctx), false));
                                    let label = if error {
                                        RichText::new(&message).color(ui.visuals().error_fg_color)
                                    } else {
                                        RichText::new(&message).weak()
                                    };
                                    ui.add(egui::Label::new(label).truncate())
                                        .on_hover_text(message);
                                },
                            );
                        });
                    });
                let body_height = ui.available_height().max(20.);
                if !compact {
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(
                            vec2(160., body_height),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_width(160.);
                                ui.spacing_mut().item_spacing.y = 4.;
                                for p in Page::ALL {
                                    if page_button(ui, p, page == p, 160., Some(p.label())) {
                                        page = p;
                                        close_search(ui.ctx());
                                    }
                                }
                            },
                        );
                        vertical_divider(ui, body_height);
                        let right = ui.available_width().max(100.);
                        ui.allocate_ui_with_layout(
                            vec2(right, body_height),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                self.settings_body(ui, &mut page, body_height);
                            },
                        );
                    });
                } else {
                    compact_pages(ui, &mut page);
                    ui.separator();
                    self.settings_body(ui, &mut page, ui.available_height().max(18.));
                }
            });
        self.preference_dialog = open;
        self.finish_settings(ctx, page, interactive && save, interactive && reset);
    }

    fn finish_settings(&mut self, ctx: &Context, page: Page, save: bool, reset: bool) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("nefkon.settings.page"), page));
        let result = if reset {
            Some(
                self.reset_settings_options(ctx)
                    .map(|()| "已恢复并保存默认设置"),
            )
        } else if save {
            Some(self.save_settings_options(ctx).map(|()| "已保存设置"))
        } else {
            None
        };
        if let Some(result) = result {
            let feedback = match result {
                Ok(message) => {
                    ctx.data_mut(|d| d.remove::<bool>(egui::Id::new(PENDING)));
                    (message.to_owned(), false)
                }
                Err(error) => (format!("设置保存失败：{error}"), true),
            };
            self.status = feedback.0.clone();
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("nefkon.settings.feedback"), feedback));
            ctx.request_repaint();
        }
    }

    fn settings_body(&mut self, ui: &mut Ui, page: &mut Page, height: f32) {
        ui.scope(|ui| {
            let transition = motion::reveal(
                ui.ctx(),
                egui::Id::new("nefkon.settings.page.transition"),
                egui::Id::new(*page),
                motion::Token::Page,
            );
            motion::probe(ui.ctx(), "settings-page", transition);
            ui.multiply_opacity(0.64 + 0.36 * transition);
            let start = ui.cursor().min.y;
            let compact_body = height < 210.;
            let title_size = if cfg!(target_os = "macos") || compact_body { 15. } else { 17. };
            // Preference typography remains stable while the live workspace theme changes.
            let body_size = if cfg!(target_os = "macos") { 12.5 } else { 13. };
            for style in [egui::TextStyle::Body, egui::TextStyle::Button] {
                ui.style_mut()
                    .text_styles
                    .insert(style, egui::FontId::proportional(body_size));
            }
            let mut searching = search_open(ui.ctx());
            ui.horizontal(|ui| {
                ui.label(RichText::new(page.label()).size(title_size).strong())
                    .on_hover_text(page.subtitle());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let clicked = ui
                        .small_button(if searching {
                            "关闭查找"
                        } else {
                            "查找设置"
                        })
                        .clicked();
                    if clicked {
                        if searching {
                            close_search(ui.ctx());
                        } else {
                            ui.ctx()
                                .data_mut(|d| d.insert_temp(egui::Id::new(SEARCH_OPEN), true));
                            ui.ctx()
                                .memory_mut(|m| m.request_focus(egui::Id::new(SEARCH_QUERY)));
                        }
                        searching = !searching;
                    }
                });
            });
            if !compact_body && !searching {
                ui.weak(page.subtitle());
            }
            ui.add_space(if compact_body { 2. } else { 5. });
            let remaining = (height - (ui.cursor().min.y - start) - 5.).max(8.);
            let _output = egui::ScrollArea::vertical()
                .id_salt(("settings-scroll", *page, searching))
                .auto_shrink([false, false])
                .max_height(remaining)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = if compact_body { 4. } else { 7. };
                    if searching {
                        settings_search(ui, page);
                        return;
                    }
                    match *page {
                        Page::Appearance => self.settings_appearance(ui, compact_body),
                        Page::Workspace => self.settings_workspace(ui),
                        Page::Viewer => self.settings_viewer(ui),
                        Page::Workflow => self.settings_workflow(ui),
                    }
                });
            #[cfg(test)]
            ui.ctx().data_mut(|d| {
                d.insert_temp(
                    egui::Id::new("settings.body.bounds"),
                    (
                        _output.inner_rect,
                        _output.content_size,
                        _output.state.offset,
                    ),
                )
            });
        });
    }

    fn settings_appearance(&mut self, ui: &mut Ui, compact_body: bool) {
        group_density(ui, Icon::Display, "界面外观", compact_body, |ui| {
            if !compact_body {
                small_hint(ui, "影响界面配色、控件与视觉密度 · 立即保存");
            }
            let options = [
                (
                    Appearance::Studio,
                    "NefKon",
                    "统一的现代外观 · 推荐默认",
                    ChoicePreview::Appearance(Appearance::Studio),
                ),
                (
                    Appearance::Reference,
                    "工坊外观",
                    "紧凑的工坊风格",
                    ChoicePreview::Appearance(Appearance::Reference),
                ),
                (
                    Appearance::Classic,
                    "经典外观",
                    "经典桌面组件的视觉风格",
                    ChoicePreview::Appearance(Appearance::Classic),
                ),
            ];
            let current = components::mode(ui.ctx());
            if let Some(choice) = grid_choices(ui, &options, compact_body, |v| v == current) {
                self.set_workspace_appearance(ui.ctx(), choice);
            }
        });
        group_density(ui, Icon::Options, "调整工具组织", compact_body, |ui| {
            if !compact_body {
                small_hint(
                    ui,
                    "选择长期使用的编辑布局 · 照片、配方和显影引擎不变 · 立即保存",
                );
            }
            let options = [
                (
                    AdjustmentLayout::Workshop,
                    "工坊式",
                    "尼康式分类 · 分组展开和常用工具",
                    ChoicePreview::Layout(AdjustmentLayout::Workshop),
                ),
                (
                    AdjustmentLayout::Lightroom,
                    "Lightroom 式",
                    "紧凑单行滑杆 · 基本、曲线与细节面板",
                    ChoicePreview::Layout(AdjustmentLayout::Lightroom),
                ),
            ];
            if let Some(choice) = grid_choices(ui, &options, compact_body, |v| v == self.adjustment_layout) {
                self.set_adjustment_layout(choice);
            }
        });
        group(ui, Icon::Display, "界面显示", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("界面比例");
                self.scale_selector(ui);
                if ui
                    .small_button(format!("推荐 {}%", preferences::DEFAULT_UI_SCALE))
                    .clicked()
                {
                    self.set_ui_scale(ui.ctx(), preferences::DEFAULT_UI_SCALE);
                }
            });
            small_hint(
                ui,
                platform::shortcut(
                    "Ctrl + / − 缩放界面，Ctrl + Shift + 0 恢复 100% · 不改变照片倍率",
                )
                .as_ref(),
            );
        });
        #[cfg(windows)]
        group(ui, Icon::Display, "图形渲染", |ui| {
            display_backend::settings_ui(ui, self.preference_path.as_deref(), self.reference_layout);
        });
        group(ui, Icon::Accessibility, "辅助功能", |ui| {
            let mut reduced = motion::user_reduced_motion(ui.ctx());
            if toggle(ui, "减少界面动态效果", &mut reduced) {
                motion::set_reduced_motion(ui.ctx(), reduced);
                if let Some(path) = self.preference_path.as_ref()
                    && let Err(e) = preferences::update_reduced_motion(path, reduced)
                {
                    self.status = format!("动态效果设置未保存：{e}");
                }
            }
            if motion::system_reduced_motion(ui.ctx()) {
                small_hint(ui, "系统已开启减少动态效果；此项与系统设置共同生效。");
            } else {
                small_hint(ui, "跟随系统辅助功能，或在这里单独减少过渡动效 · 立即保存");
            }
        });
        group(ui, Icon::Keyboard, "快捷键参考", |ui| {
            egui::CollapsingHeader::new("查看常用快捷键")
                .id_salt("settings-shortcuts")
                .show(ui, |ui| {
                    for (key, action) in [
                        ("Ctrl+O", "打开文件夹"),
                        ("Ctrl+L", "输入目录路径"),
                        #[cfg(target_os = "macos")]
                        ("⌘, / ⌘K", "打开设置"),
                        #[cfg(target_os = "macos")]
                        ("⌥⌘1 / 2 / 3", "图库 / 单图 / 对比"),
                        #[cfg(target_os = "macos")]
                        ("⌘S / ⌘W", "保存设置 / 关闭设置窗口"),
                        #[cfg(not(target_os = "macos"))]
                        ("Ctrl+K", "打开设置"),
                        ("Ctrl+Shift+C / Ctrl+Shift+V", "复制 / 粘贴调整"),
                        ("Ctrl+Z", "撤销调整"),
                        ("Ctrl+R / Ctrl+Shift+R", "顺时针 / 逆时针旋转"),
                        ("Ctrl+0–5", "设置星级"),
                        ("0–9", "设置颜色标签"),
                        ("F2", "重命名照片"),
                        ("Ctrl++ / Ctrl+−", "缩放界面"),
                        ("Ctrl+Shift+0", "界面恢复 100%"),
                    ] {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(action);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.weak(platform::shortcut(key).as_ref());
                                },
                            );
                        });
                    }
                });
        });
    }

    fn settings_workspace(&mut self, ui: &mut Ui) {
        group(ui, Icon::Panel, "面板", |ui| {
            let count = [
                self.show_navigation,
                self.show_inspector,
                self.show_strip,
                self.histogram_open && self.show_inspector,
            ]
            .into_iter()
            .filter(|v| *v)
            .count();
            small_hint(ui, &format!("显示 {count}/4 项 · 随工作区即时预览"));
            deferred_toggle(ui, "文件导航", &mut self.show_navigation);
            deferred_toggle(ui, "调整面板", &mut self.show_inspector);
            deferred_toggle(ui, "胶片栏", &mut self.show_strip);
            ui.add_enabled_ui(self.show_inspector, |ui| {
                deferred_toggle(ui, "直方图", &mut self.histogram_open)
            });
            ui.add_enabled_ui(self.show_strip, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("胶片栏方向");
                    if ui
                        .selectable_value(&mut self.strip_vertical, false, "水平")
                        .changed()
                        | ui.selectable_value(&mut self.strip_vertical, true, "垂直")
                            .changed()
                    {
                        mark_pending(ui.ctx());
                    }
                });
            });
        });
        group(ui, Icon::Folder, "导航内容", |ui| {
            small_hint(ui, &format!("{} 个文件夹已收藏", self.favorites.len()));
            ui.add_enabled_ui(self.show_navigation, |ui| {
                deferred_toggle(ui, "导航窗口", &mut self.show_navigator);
                deferred_toggle(ui, "收藏夹", &mut self.show_favorites);
                deferred_toggle(ui, "相册", &mut self.show_albums);
            });
            if !self.show_navigation {
                small_hint(ui, "重新显示文件导航，即可使用保留的内容设置。");
            }
        });
        group(ui, Icon::Options, "工具栏", |ui| {
            deferred_toggle(ui, "显示工具栏", &mut self.show_toolbar);
            #[cfg(target_os = "macos")]
            if components::studio(ui.ctx()) && ui.ctx().viewport_id() != egui::ViewportId::ROOT {
                if ui
                    .add_enabled(self.show_toolbar, egui::Button::new("自定义工具栏…"))
                    .clicked()
                {
                    self.mac_chrome.native.customize();
                }
                small_hint(ui, "拖动图标即可增删或重排快捷操作。");
                return;
            }
            ui.add_enabled_ui(self.show_toolbar, |ui| {
                deferred_toggle(ui, "仅显示图标", &mut self.icons_only);
                const COMMANDS: [(CommandIcon, &str); 6] = [
                    (CommandIcon::Import, "导入"),
                    (CommandIcon::Export, "导出"),
                    (CommandIcon::Print, "打印"),
                    (CommandIcon::Slides, "幻灯片"),
                    (CommandIcon::External, "外部编辑"),
                    (CommandIcon::Video, "视频"),
                ];
                let count = COMMANDS
                    .iter()
                    .filter(|(kind, _)| !self.hidden_commands.contains(kind))
                    .count();
                egui::CollapsingHeader::new(format!("快捷操作 · {count}/{}", COMMANDS.len()))
                    .id_salt("settings-command-icons")
                    .show(ui, |ui| {
                        for (kind, label) in COMMANDS {
                            let mut shown = !self.hidden_commands.contains(&kind);
                            if toggle(ui, label, &mut shown) {
                                if shown {
                                    self.hidden_commands.retain(|v| *v != kind);
                                } else {
                                    self.hidden_commands.push(kind);
                                }
                                mark_pending(ui.ctx());
                            }
                        }
                        if ui
                            .add_enabled(
                                !self.hidden_commands.is_empty(),
                                egui::Button::new("恢复默认快捷操作"),
                            )
                            .clicked()
                        {
                            self.hidden_commands.clear();
                            mark_pending(ui.ctx());
                        }
                    });
            });
        });
    }

    fn settings_viewer(&mut self, ui: &mut Ui) {
        group(ui, Icon::Info, "照片辅助信息", |ui| {
            small_hint(ui, "辅助元素只影响查看，不写入照片或导出结果。");
            deferred_toggle(ui, "焦点显示", &mut self.show_focus);
            deferred_toggle(ui, "信息叠加", &mut self.show_overlay);
            deferred_toggle(ui, "辅助网格", &mut self.show_grid);
        });
        group(ui, Icon::Mode(ViewMode::Grid), "浏览器", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("默认缩略图大小");
                if ui.small_button("默认 168 px").clicked() {
                    self.thumb_size = Preferences::default().thumb_size;
                    mark_pending(ui.ctx());
                }
            });
            // The miniature grid indicates density, not a sample or altered photograph.
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 45.), egui::Sense::hover());
            let p = ui.painter().with_clip_rect(rect);
            p.rect_filled(rect, 6., Color32::from_gray(28));
            let card = egui::lerp(18. ..=39., ((self.thumb_size - 90.) / 160.).clamp(0., 1.));
            let n = ((rect.width() - 8.) / (card + 5.)).floor().max(1.) as usize;
            for i in 0..n {
                let x = rect.left() + 4. + i as f32 * (card + 5.);
                let cell = egui::Rect::from_min_size(
                    egui::pos2(x, rect.center().y - card / 2.),
                    vec2(card, card),
                );
                p.rect_filled(cell, 3., Color32::from_rgb(70, 85, 100));
                let bottom = egui::Rect::from_min_max(
                    egui::pos2(cell.left(), cell.center().y),
                    cell.right_bottom(),
                );
                p.rect_filled(bottom, 2., Color32::from_rgb(80, 102, 79));
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().slider_width = (ui.available_width() - 56.).clamp(65., 260.);
                if ui
                    .add(egui::Slider::new(&mut self.thumb_size, 90.0..=250.).suffix(" px"))
                    .changed()
                {
                    mark_pending(ui.ctx());
                }
            });
            small_hint(
                ui,
                "较小缩略图便于一次查看更多照片，较大缩略图便于快速检视。",
            );
        });
    }

    #[cfg(target_os = "macos")]
    fn can_start_core_image_session(&self) -> bool {
        self.ai_pending.is_none()
            && self.selected.as_ref().is_some_and(|path| {
                let edit = self.edits.get(path).copied().unwrap_or_default();
                self.engines.select(Mode::CoreImage, path, &edit).is_ok()
            })
    }

    fn return_to_saved_engine(&mut self) {
        let preferences = self
            .preference_path
            .as_deref()
            .map(preferences::load)
            .transpose();
        match preferences {
            Ok(preferences) => {
                let p = preferences.unwrap_or_default();
                self.mode = if p.automatic_engine {
                    Mode::Auto
                } else if p.camera_matched_engine {
                    Mode::CameraMatched
                } else {
                    Mode::Independent
                };
                self.canvas = None;
                self.request();
            }
            Err(error) => self.status = format!("默认显影引擎读取失败：{error}"),
        }
    }

    fn settings_workflow(&mut self, ui: &mut Ui) {
        group(ui, Icon::Engine, "显影引擎", |ui| {
            if self.mode.requires_specific_engine() {
                #[cfg(target_os = "macos")]
                if self.mode == Mode::CoreImage {
                    ui.label("Apple Core Image · 本次会话");
                } else {
                    ui.label("当前会话指定专用显影引擎。");
                }
                #[cfg(not(target_os = "macos"))]
                ui.label("当前会话指定专用显影引擎。");
                if ui.button("返回已保存的默认引擎").clicked() {
                    self.return_to_saved_engine();
                }
            } else {
                let before = self.mode;
                ui.radio_value(&mut self.mode, Mode::CameraMatched, "机内色调基准 · Rust");
                ui.radio_value(&mut self.mode, Mode::Independent, "独立色调 · Rust");
                ui.radio_value(&mut self.mode, Mode::Auto, "自动选择可用引擎");
                if self.mode != before {
                    mark_pending(ui.ctx());
                    #[cfg(any(windows, target_os = "macos"))]
                    self.local_provider_ui.mode_changed();
                    self.request();
                }
                #[cfg(target_os = "macos")]
                if self.engines.has_core_image() {
                    ui.separator();
                    let unsaved = pending(ui.ctx());
                    let available = self.can_start_core_image_session() && !unsaved;
                    let response = ui.add_enabled(
                        available,
                        egui::Button::new("使用 Apple Core Image（本次会话）"),
                    );
                    if response.clicked() {
                        self.mode = Mode::CoreImage;
                        self.canvas = None;
                        self.request();
                    }
                    small_hint(
                        ui,
                        if available {
                            "使用 macOS 原生 RAW 显影；不改变已保存的默认引擎。"
                        } else if unsaved {
                            "先保存设置，再启动原生显影。"
                        } else {
                            "选择支持的 RAW 后可用；AI 去杂色及原厂参数需其他引擎。"
                        },
                    );
                }
            }
            small_hint(
                ui,
                "显影引擎决定 RAW 处理方式；与界面外观和调整工具组织无关。",
            );
            small_hint(ui, "机内色调来自 RAW 预览估算，不改变原片。");
        });
        #[cfg(any(windows, target_os = "macos"))]
        group(ui, Icon::Link, "可选 SDK 与适配器", |ui| {
            if self
                .local_provider_ui
                .controls(ui, self.preference_path.as_deref())
            {
                self.mode = Mode::CameraMatched;
                self.canvas = None;
                self.request();
            }
        });
        group(ui, Icon::Options, "工具管理", |ui| {
            if let Err(e) =
                self.tool_habits
                    .controls(ui, &self.tool_order, self.preference_path.as_deref())
            {
                self.status = format!("工具推荐设置失败：{e}");
            }
        });
        group(ui, Icon::Metadata, "元数据与保存", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.weak("当前记录方式");
                ui.strong(self.sync.label());
            });
            if ui.button("更改记录保存方式").clicked() {
                self.choose_sync_mode();
                #[cfg(target_os = "macos")]
                ui.ctx()
                    .send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
            }
            if ui.button("管理 XMP / IPTC 预设").clicked() {
                self.utility.presets.open();
                #[cfg(target_os = "macos")]
                ui.ctx()
                    .send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn setting_search_aliases_are_unique_and_resolve_existing_groups() {
        let hits = |q| {
            matching_topics(q)
                .map(|topic| topic.title)
                .collect::<Vec<_>>()
        };
        assert_eq!(hits("lightroom"), ["调整工具组织"]);
        assert_eq!(hits("Retina"), ["界面显示"]);
        assert_eq!(hits("SDK 接入"), ["可选 SDK 与适配器"]);
        assert_eq!(hits("XMP"), ["元数据与保存"]);
        assert_eq!(hits(""), Vec::<&str>::new());
        assert!(hits("不存在的选项").is_empty());
        let mut titles = std::collections::HashSet::new();
        for topic in TOPICS {
            assert!(titles.insert(topic.title));
        }
    }

    fn render_test_settings(
        ctx: &Context,
        ws: &mut Workspace,
        events: Vec<egui::Event>,
        time: f64,
    ) {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(980., 700.),
                )),
                events,
                time: Some(time),
                ..Default::default()
            },
            |ctx| ws.preferences_ui(ctx),
        );
    }
    fn click_test_setting(ctx: &Context, ws: &mut Workspace, rect: egui::Rect, time: f64) {
        assert!(
            ctx.content_rect().contains_rect(rect),
            "setting off screen: {rect:?}"
        );
        let pos = rect.center();
        render_test_settings(
            ctx,
            ws,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            time,
        );
        render_test_settings(
            ctx,
            ws,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            time + 0.04,
        );
    }

    #[test]
    fn saving_preferences_in_an_explicit_engine_session_keeps_the_startup_engine() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.toml");
        let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::AlternateRequired, None);
        ws.preference_path = Some(path.clone());
        ws.show_strip = false;
        for (automatic, matched) in [(true, false), (false, true)] {
            preferences::update_engine(&path, automatic, matched).unwrap();
            ws.save_settings_options(&ctx).unwrap();
            let p = preferences::load(&path).unwrap();
            assert_eq!(
                (p.automatic_engine, p.camera_matched_engine),
                (automatic, matched)
            );
            assert!(!p.show_strip);
            assert_eq!(ws.mode, Mode::AlternateRequired);
        }
        ws.return_to_saved_engine();
        assert_eq!(ws.mode, Mode::CameraMatched);
        #[cfg(target_os = "macos")]
        {
            ws.mode = Mode::CoreImage;
            ws.save_settings_options(&ctx).unwrap();
            assert!(preferences::load(&path).unwrap().camera_matched_engine);
            ws.return_to_saved_engine();
            assert_eq!(ws.mode, Mode::CameraMatched);
            assert!(!ws.can_start_core_image_session());
        }
    }

    #[test]
    fn search_result_navigates_to_existing_group_without_saving() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        let path = dir.path().join("preferences.toml");
        ws.preference_path = Some(path.clone());
        ws.preference_dialog = true;
        motion::set_reduced_motion(&ctx, true);
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new(SEARCH_OPEN), true);
            d.insert_temp(egui::Id::new(SEARCH_QUERY), "SDK".to_owned());
        });
        render_test_settings(&ctx, &mut ws, vec![], 0.);
        render_test_settings(&ctx, &mut ws, vec![], 0.2);
        let result = ctx
            .data(|d| {
                d.get_temp::<egui::Rect>(egui::Id::new((
                    "settings.search.result",
                    "可选 SDK 与适配器",
                )))
            })
            .unwrap();
        click_test_setting(&ctx, &mut ws, result, 0.4);
        assert_eq!(
            ctx.data(|d| d.get_temp::<Page>(egui::Id::new("nefkon.settings.page"))),
            Some(Page::Workflow)
        );
        assert!(!search_open(&ctx));
        render_test_settings(&ctx, &mut ws, vec![], 0.8);
        assert!(
            ctx.data(|d| d.get_temp::<String>(egui::Id::new(SEARCH_TARGET)))
                .is_none()
        );
        assert!(ws.preference_dialog && !path.exists() && !pending(&ctx));
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(SEARCH_OPEN), true));
        render_test_settings(
            &ctx,
            &mut ws,
            vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            1.0,
        );
        assert!(ws.preference_dialog && !search_open(&ctx));
    }

    #[test]
    fn preview_cards_select_independent_persisted_appearance_and_layout() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        let path = dir.path().join("preferences.toml");
        ws.preference_path = Some(path.clone());
        ws.preference_dialog = true;
        motion::set_reduced_motion(&ctx, true);
        components::set_mode(&ctx, Appearance::Studio);
        render_test_settings(&ctx, &mut ws, vec![], 0.);
        render_test_settings(&ctx, &mut ws, vec![], 0.2);
        let rect = ctx
            .data(|d| {
                d.get_temp::<egui::Rect>(egui::Id::new(("settings.choice.bounds", "工坊外观")))
            })
            .unwrap();
        click_test_setting(&ctx, &mut ws, rect, 0.4);
        assert_eq!(components::mode(&ctx), Appearance::Reference);
        assert_eq!(ws.adjustment_layout, AdjustmentLayout::Workshop);
        assert_eq!(
            preferences::load(&path).unwrap().workspace_appearance,
            WorkspaceAppearance::Reference
        );
        render_test_settings(&ctx, &mut ws, vec![], 0.8);
        let rect = ctx
            .data(|d| {
                d.get_temp::<egui::Rect>(egui::Id::new(("settings.choice.bounds", "Lightroom 式")))
            })
            .unwrap();
        click_test_setting(&ctx, &mut ws, rect, 1.2);
        let loaded = preferences::load(&path).unwrap();
        assert_eq!(loaded.adjustment_layout, AdjustmentLayout::Lightroom);
        assert_eq!(loaded.workspace_appearance, WorkspaceAppearance::Reference);
        assert_eq!(ws.mode, Mode::Independent);
        assert!(!pending(&ctx));
    }

    #[test]
    fn deferred_status_clears_only_after_successful_save() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        ws.preference_path = None;
        mark_pending(&ctx);
        ws.finish_settings(&ctx, Page::Viewer, true, false);
        assert!(pending(&ctx));
        let path = dir.path().join("preferences.toml");
        ws.preference_path = Some(path.clone());
        ws.show_focus = true;
        ws.finish_settings(&ctx, Page::Viewer, true, false);
        assert!(!pending(&ctx));
        assert!(preferences::load(&path).unwrap().show_focus);
    }

    #[test]
    fn settings_roundtrip_and_reset_preserve_collection() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        let p = dir.path().join("preferences.toml");
        ws.preference_path = Some(p.clone());
        preferences::update_favorite(&p, dir.path(), true).unwrap();
        ws.show_navigation = false;
        ws.show_toolbar = false;
        ws.icons_only = true;
        ws.show_navigator = false;
        ws.show_favorites = false;
        ws.show_albums = false;
        ws.show_inspector = false;
        ws.show_strip = false;
        ws.strip_vertical = true;
        ws.show_focus = true;
        ws.show_overlay = true;
        ws.show_grid = true;
        ws.histogram_open = false;
        ws.thumb_size = 202.;
        ws.hidden_commands = vec![CommandIcon::Import];
        motion::set_reduced_motion(&ctx, true);
        ws.save_settings_options(&ctx).unwrap();
        let persisted = preferences::load(&p).unwrap();
        assert!(persisted.reduced_motion && persisted.strip_vertical && persisted.show_grid);
        assert!(!persisted.show_navigation && !persisted.show_navigator && !persisted.show_albums);
        assert_eq!(persisted.thumb_size, 202.);
        assert_eq!(persisted.hidden_commands, [CommandIcon::Import]);
        assert_eq!(persisted.favorites, [dir.path().to_owned()]);
        let mut reopened = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        reopened.preference_path = Some(p.clone());
        motion::set_reduced_motion(&ctx, false);
        reopened.load_preferences(&ctx, false);
        assert!(motion::user_reduced_motion(&ctx));
        assert!(reopened.show_grid && !reopened.show_strip);
        reopened.reset_settings_options(&ctx).unwrap();
        assert!(!motion::user_reduced_motion(&ctx));
        assert!(reopened.show_strip && reopened.show_navigation && !reopened.show_grid);
        assert_eq!(
            preferences::load(&p).unwrap().favorites,
            [dir.path().to_owned()]
        );
        assert!(reopened.hidden_commands.is_empty());
    }

    #[test]
    fn workspace_appearance_roundtrip_and_reset_are_independent_of_adjustment_layout() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        let path = dir.path().join("preferences.toml");
        ws.preference_path = Some(path.clone());
        ws.set_adjustment_layout(AdjustmentLayout::Lightroom);
        ws.set_workspace_appearance(&ctx, Appearance::Classic);
        assert_eq!(components::mode(&ctx), Appearance::Classic);
        assert_eq!(
            preferences::load(&path).unwrap().workspace_appearance,
            WorkspaceAppearance::Classic
        );
        ws.set_workspace_appearance(&ctx, Appearance::Reference);
        ws.save_settings_options(&ctx).unwrap();
        components::set_mode(&ctx, Appearance::Studio);
        ws.load_preferences(&ctx, false);
        assert_eq!(components::mode(&ctx), Appearance::Reference);
        assert_eq!(ws.adjustment_layout, AdjustmentLayout::Lightroom);
        // Explicit session override must not overwrite the persisted appearance.
        components::set_mode(&ctx, Appearance::Classic);
        ws.save_settings_options(&ctx).unwrap();
        assert_eq!(
            preferences::load(&path).unwrap().workspace_appearance,
            WorkspaceAppearance::Reference
        );
        ws.reset_settings_options(&ctx).unwrap();
        assert_eq!(components::mode(&ctx), Appearance::Studio);
        assert_eq!(ws.adjustment_layout, AdjustmentLayout::Workshop);
    }

    #[test]
    fn full_toggle_row_clicks_once_from_label_or_checkbox() {
        let ctx = Context::default();
        let mut active = false;
        let mut bounds = egui::Rect::NOTHING;
        let frame = |active: &mut bool, bounds: &mut egui::Rect, events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(420., 200.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let before = ui.cursor().min;
                        let width = ui.available_width();
                        toggle(ui, "焦点显示", active);
                        *bounds = egui::Rect::from_min_size(
                            before,
                            vec2(width, ui.spacing().interact_size.y.max(24.)),
                        );
                    });
                },
            );
        };
        frame(&mut active, &mut bounds, vec![]);
        for (x, expected) in [(bounds.left() + 24., true), (bounds.right() - 8., false)] {
            let pos = egui::pos2(x, bounds.center().y);
            frame(
                &mut active,
                &mut bounds,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            frame(
                &mut active,
                &mut bounds,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            assert_eq!(active, expected);
        }
    }

    #[test]
    fn long_setting_label_wraps_without_covering_toggle() {
        let ctx = Context::default();
        let mut value = false;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(220., 170.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let y = ui.cursor().min.y;
                    toggle(
                        ui,
                        "允许在当前工作区使用用户自定义的辅助信息显示模式",
                        &mut value,
                    );
                    assert!(ui.cursor().min.y - y > 35., "expected a wrapped text label");
                    assert!(!value);
                });
            },
        );
    }

    #[test]
    fn settings_close_retains_visual_fade_without_reopening_or_saving() {
        let ctx = Context::default();
        let d = tempfile::tempdir().unwrap();
        let mut ws = Workspace::new(&ctx, d.path().to_owned(), Mode::Independent, None);
        let prefs = d.path().join("preferences.toml");
        ws.preference_path = Some(prefs.clone());
        motion::set_reduced_motion(&ctx, false);
        if motion::reduced_motion(&ctx) {
            return;
        }
        let frame = |ws: &mut Workspace, t| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(980., 700.),
                    )),
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| ws.preferences_ui(ctx),
            )
            .shapes
            .len()
        };
        ws.preference_dialog = true;
        let _ = frame(&mut ws, 0.);
        let _ = frame(&mut ws, 0.3);
        ws.preference_dialog = false;
        let closing = frame(&mut ws, 0.31);
        assert!(!ws.preference_dialog);
        let settled = frame(&mut ws, 0.7);
        assert!(
            closing > settled,
            "closing frame should retain the window: {closing} vs {settled}"
        );
        assert!(!prefs.exists(), "disabled closing window must not save");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_pages_keep_actions_visible_and_save_only_on_request() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        let prefs = dir.path().join("preferences.toml");
        ws.preference_path = Some(prefs.clone());
        ws.show_grid = true;
        let id = egui::ViewportId::from_hash_of("nefkon.settings.window");
        let mut render = |size, page, toolbar, save| {
            let mut input = egui::RawInput {
                viewport_id: id,
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            };
            input.viewports.insert(id, Default::default());
            let _ = ctx.run(input, |ctx| {
                ws.mac_settings_content(ctx, page, toolbar, save);
                let footer = ctx
                    .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("settings.footer.bounds")))
                    .unwrap();
                assert!(
                    ctx.content_rect().contains_rect(footer),
                    "{page:?} {size:?}: {footer:?}"
                );
            });
        };
        for page in Page::ALL {
            render(vec2(400., 260.), page, false, false);
            render(vec2(580., 462.), page, true, false);
        }
        assert!(!prefs.exists());
        render(vec2(580., 462.), Page::Viewer, true, true);
        assert!(preferences::load(&prefs).unwrap().show_grid);
    }

    #[test]
    fn embedded_settings_shortcuts_save_and_close_only_preferences() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        let prefs = dir.path().join("preferences.toml");
        ws.preference_path = Some(prefs.clone());
        ws.preference_dialog = true;
        ws.show_grid = true;
        let frame = |ws: &mut Workspace, key: Option<Key>| {
            let modifiers = if key == Some(Key::S) {
                egui::Modifiers::COMMAND
            } else {
                egui::Modifiers::NONE
            };
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(512., 288.),
                )),
                modifiers,
                events: key
                    .into_iter()
                    .map(|key| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers,
                    })
                    .collect(),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| ws.preferences_ui(ctx));
        };
        frame(&mut ws, None);
        assert!(!prefs.exists());
        frame(&mut ws, Some(Key::S));
        assert!(preferences::load(&prefs).unwrap().show_grid);
        ws.show_grid = false;
        frame(&mut ws, Some(Key::Escape));
        assert!(!ws.preference_dialog);
        assert!(preferences::load(&prefs).unwrap().show_grid);
        assert!(!dir.path().join("NefKon Edits").exists());
    }

    #[test]
    fn shared_setting_navigation_and_footer_at_scaled_window_sizes() {
        // Physical pixels divided by the OS scale and application zoom. Retina
        // and Windows high-DPI are simulated independently; no system setting is changed.
        let sizes = [
            (vec2(1280., 720.), 1., 1.),
            (vec2(1280., 720.), 1., 1.25),
            (vec2(1280., 720.), 1.25, 1.25),
            (vec2(1280., 720.), 1.5, 1.25),
            (vec2(1280., 720.), 2., 1.25),
            (vec2(1920., 1080.), 1.5, 1.5),
            (vec2(2560., 1600.), 2., 1.25),
            (vec2(1920., 1200.), 2., 1.75),
            (vec2(2560., 1600.), 2., 0.8),
        ];
        for (physical, native, app_scale) in sizes {
            let size = physical / (native * app_scale);
            let ctx = Context::default();
            let dir = tempfile::tempdir().unwrap();
            let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
            ws.preference_path = Some(dir.path().join("preferences.toml"));
            ws.preference_dialog = true;
            for page in Page::ALL {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("nefkon.settings.page"), page));
                let mut input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(native);
                let _ = ctx.run(input, |ctx| ws.preferences_ui(ctx));
                let content_rect = ctx.content_rect();
                ctx.data(|d| {
                    let footer = d.get_temp::<egui::Rect>(egui::Id::new("settings.footer.bounds")).unwrap();
                    assert!(content_rect.contains_rect(footer), "{physical:?} native={native} app={app_scale} {page:?}: {footer:?} not in {:?}", content_rect);
                    let (body, _, _) = d.get_temp::<(egui::Rect, Vec2, Vec2)>(egui::Id::new("settings.body.bounds")).unwrap();
                    assert!(body.bottom() <= footer.top() + 1., "body/controls overlap: {physical:?} {page:?}: {body:?} vs {footer:?}");
                    let nav = Page::ALL.map(|p| d.get_temp::<egui::Rect>(egui::Id::new(("settings.nav.bounds", p))).unwrap());
                    for (i, rect) in nav.iter().enumerate() {
                        assert!(content_rect.contains_rect(*rect), "{physical:?} {page:?}: navigation outside {rect:?}");
                        for other in &nav[..i] {
                            assert!(!rect.intersects(*other), "navigation overlaps {rect:?} {other:?}");
                        }
                    }
                });
            }
            assert!(!dir.path().join("preferences.toml").exists());
        }
    }
    #[test]
    fn compact_page_captions_are_uniform_at_every_width() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let _ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                for width in (24..220).step_by(3) {
                    let captions = compact_page_captions(ui, width as f32);
                    assert!(captions == [None; 4]
                        || captions == Page::ALL.map(|p| Some(p.label()))
                        || captions == Page::ALL.map(|p| Some(p.short_label())));
                }
                assert_eq!(compact_page_captions(ui, 24.), [None; 4]);
                assert_eq!(compact_page_captions(ui, 220.), Page::ALL.map(|p| Some(p.label())));
            });
        });
    }
    #[test]
    fn accessible_settings_search_updates_visible_query_and_results() {
        let ctx = Context::default();
        let id = egui::Id::new(SEARCH_QUERY);
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        ws.preference_dialog = true;
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(SEARCH_OPEN), true));
        #[cfg(windows)]
        let (query, title) = ("Vulkan", "图形渲染");
        #[cfg(not(windows))]
        let (query, title) = ("Retina", "界面显示");
        let request = egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::SetValue,
            target: id.value().into(),
            data: Some(egui::accesskit::ActionData::Value(query.into())),
        };
        render_test_settings(&ctx, &mut ws, vec![egui::Event::AccessKitActionRequest(request)], 0.);
        assert_eq!(ctx.data(|d| d.get_temp::<String>(id)).as_deref(), Some(query));
        assert!(ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("settings.search.result", title)))).is_some());
    }
    #[test]
    fn every_settings_page_renders_in_compact_and_wide_dialogs() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        ws.preference_dialog = true;
        for size in [vec2(460., 520.), vec2(980., 700.), vec2(1228.8, 736.)] {
            for p in Page::ALL {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("nefkon.settings.page"), p));
                let frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ctx| ws.preferences_ui(ctx),
                );
                assert!(!frame.shapes.is_empty(), "page {p:?} @ {size:?}");
                assert!(ws.preference_dialog);
                let footer = ctx
                    .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("settings.footer.bounds")))
                    .expect("settings footer rendered");
                assert!(
                    ctx.content_rect().contains_rect(footer),
                    "footer off-screen: page={p:?}, size={size:?}, footer={footer:?}, viewport={:?}",
                    ctx.content_rect()
                );
            }
        }
    }
}


#[cfg(test)]
mod compact_content_regression {
    use super::*;

    #[test]
    fn compact_settings_first_visual_choices_visible_and_navigation_single_row() {
        for size in [vec2(548.57, 308.57), vec2(512., 320.), vec2(512., 288.)] {
            let ctx = Context::default();
            let dir = tempfile::tempdir().unwrap();
            let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
            ws.preference_dialog = true;
            motion::set_reduced_motion(&ctx, true);
            for n in 0..3 {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        time: Some(n as f64 / 10.),
                        ..Default::default()
                    },
                    |ctx| ws.preferences_ui(ctx),
                );
            }
            ctx.data(|d| {
                let nav = Page::ALL.map(|p| {
                    d.get_temp::<egui::Rect>(egui::Id::new(("settings.nav.bounds", p)))
                        .unwrap()
                });
                assert!(
                    nav.iter()
                        .all(|rect| (rect.top() - nav[0].top()).abs() < 1.),
                    "{size:?}: compact navigation split across rows {nav:?}"
                );
                let (body, _, _) = d
                    .get_temp::<(egui::Rect, Vec2, Vec2)>(egui::Id::new("settings.body.bounds"))
                    .unwrap();
                for name in ["NefKon", "工坊外观", "经典外观"] {
                    let card = d.get_temp::<egui::Rect>(egui::Id::new(("settings.choice.bounds", name))).unwrap();
                    let title = d.get_temp::<egui::Rect>(egui::Id::new(("settings.choice.title.bounds", name))).unwrap();
                    let preview = d.get_temp::<egui::Rect>(egui::Id::new(("settings.choice.preview.bounds", name))).unwrap();
                    assert!(card.top() >= body.top() - 1. && card.bottom() <= body.bottom() + 1.,
                        "{size:?}: initial appearance card clipped {card:?} vs {body:?}");
                    assert!(card.contains_rect(title) && card.contains_rect(preview), "{name}: clipped title or preview");
                    assert!(title.left() >= preview.right(), "{name}: compact title/preview overlap");
                }
                let footer = d
                    .get_temp::<egui::Rect>(egui::Id::new("settings.footer.bounds"))
                    .unwrap();
                assert!(body.bottom() <= footer.top() + 1.);
            });
        }
    }
}
