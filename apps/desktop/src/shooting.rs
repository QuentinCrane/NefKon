//! The capture card always describes the source, independently of the current recipe.
use super::*;
use nefkon_core::photo::Photo;

pub(super) fn font_family() -> egui::FontFamily {
    egui::FontFamily::Name("shooting-info".into())
}

fn number(value: f64) -> String {
    format!("{value:.2}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

pub(super) fn timestamp(p: &Photo) -> String {
    let mut time = p.time.replacen(':', "/", 2);
    if !time.is_empty() && !p.subsecond.is_empty() {
        time.push('.');
        time.push_str(&p.subsecond);
    }
    time
}

pub(super) fn image_size(p: &Photo) -> String {
    let mut size = String::new();
    if let Some([w, h]) = p.image_dimensions() {
        size = match p.nikon.raw_size {
            Some(1) => format!("L({w}x{h})"),
            Some(2) => format!("M({w}x{h})"),
            Some(3) => format!("S({w}x{h})"),
            _ => format!("{w}x{h}"),
        };
    }
    let area = match p.nikon.image_area {
        Some(2 | 12) => "DX",
        Some(6) => "16:9",
        Some(9) => "DX 16:9",
        Some(11) => "FX",
        Some(17) => "FX 1:1",
        Some(18) => "DX 1:1",
        _ => "",
    };
    join(&[size, area.into()], ", ")
}

fn join(parts: &[String], sep: &str) -> String {
    parts
        .iter()
        .map(String::as_str)
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join(sep)
}

pub(super) fn white_balance(p: &Photo) -> String {
    let n = &p.nikon;
    let mut value = match n.white_balance.as_str() {
        "" => match p.auto_white_balance {
            Some(true) => "自动".to_owned(),
            Some(false) => "手动".to_owned(),
            None => return String::new(),
        },
        "AUTO" => "Auto".into(),
        "AUTO0" | "AUTO1" | "AUTO2" => n.white_balance.replacen("AUTO", "Auto", 1),
        _ => n.white_balance.clone(),
    };
    if let Some([a, b]) = n.fine_tune {
        value.push_str(&format!(", {}, {}", number(a), number(b)));
    }
    if let Some(k) = n.auto_kelvin
        && (n.white_balance.starts_with("AUTO")
            || (n.white_balance.is_empty() && p.auto_white_balance == Some(true)))
    {
        value.push_str(&format!(" ({k}K)"));
    }
    value
}

pub(super) fn picture_control(p: &Photo) -> String {
    let Some(pc) = &p.nikon.picture_control else {
        return String::new();
    };
    let name = match pc.name.as_str() {
        "AUTO" => "[A] 自动",
        "FLAT" => "[FL] 平面",
        "PORTRAIT" => "[PT] 人像",
        "VIVID" => "[VI] 鲜艳",
        "STANDARD" => "[SD] 标准",
        "NEUTRAL" => "[NL] 自然",
        other => other,
    };
    let mut lines = vec![name.to_owned()];
    for (label, value) in [
        ("对比度", pc.contrast),
        ("亮度", pc.brightness),
        ("饱和度", pc.saturation),
        ("色相", pc.hue),
    ] {
        if let Some(v) = value {
            lines.push(format!("{label} {}", number(f64::from(v))));
        }
    }
    lines.join("\n")
}

pub(super) fn bias(p: &Photo) -> String {
    p.exposure_bias
        .map(|v| format!("{}{}EV", if v > 0. { "+" } else { "" }, number(v)))
        .unwrap_or_default()
}

pub(super) fn shutter(p: &Photo) -> String {
    let Some(t) = p.shutter.filter(|v| *v > 0.) else {
        return String::new();
    };
    let speed = if t <= 0.5 {
        format!("1/{:.0}", 1. / t)
    } else {
        number(t)
    };
    let mode = match p.nikon.shutter_mode {
        Some(80 | 81) => "(自动)",
        Some(0) => "(机械快门)",
        Some(16) => "(电子快门)",
        Some(48) => "(电子前帘快门)",
        _ => "",
    };
    format!("{speed}秒{mode}")
}

fn lines(p: &Photo) -> Vec<String> {
    let mb = p
        .file_bytes
        .map(|n| format!("{:.1} MB", n as f64 / 1_048_576.))
        .unwrap_or_default();
    let focal = p
        .focal
        .filter(|v| *v > 0.)
        .map(|v| format!("{}mm", number(v)))
        .unwrap_or_default();
    let iso = p
        .iso
        .filter(|v| *v > 0)
        .map(|v| format!("ISO {v}"))
        .unwrap_or_default();
    let aperture = p
        .aperture
        .map(|v| format!("f/{}", number(v)))
        .unwrap_or_default();
    [
        timestamp(p),
        p.model.replacen("NIKON ", "Nikon ", 1),
        p.lens.clone(),
        join(&[image_size(p), mb], " - "),
        join(&[focal, iso], " - "),
        join(&[shutter(p), aperture], "  - "),
        join(&[bias(p), white_balance(p)], " - "),
    ]
    .into_iter()
    .filter(|v| !v.is_empty())
    .collect()
}

pub(super) fn card(ui: &mut Ui, area: egui::Rect, meta: Option<&Photo>, slot: usize) {
    let Some(p) = meta else { return };
    let lines = lines(p);
    let compact = area.width() < 390.
        || (components::reference(ui.ctx()) && (area.width() < 560. || area.height() < 490.))
        || area.height() < lines.len() as f32 * 23.5 + 33.;
    let (inset, pitch, padding, minimum, size) = if compact {
        (11., 15., 7., 135., 10.5)
    } else {
        (24., 23.5, 10.5, 229.5, 13.25)
    };
    let height = lines.len() as f32 * pitch + padding * 2.;
    if lines.is_empty() || area.width() < 147. || area.height() < height + 4. {
        return;
    }
    let font = egui::FontId::new(size, font_family());
    let painter = ui.painter().with_clip_rect(area);
    let longest = lines
        .iter()
        .map(|line| {
            painter
                .layout_no_wrap(line.clone(), font.clone(), Color32::WHITE)
                .size()
                .x
        })
        .fold(0_f32, f32::max);
    let width = (longest + inset * 2.).max(minimum).min(area.width() - 12.);
    let rect = egui::Rect::from_min_size(area.min + vec2(1., 2.), vec2(width, height));
    painter.rect_filled(rect, 4., Color32::from_rgba_unmultiplied(25, 25, 25, 232));
    painter.rect_stroke(
        rect,
        4.,
        (1.5, Color32::from_gray(52)),
        egui::StrokeKind::Inside,
    );
    let painter = painter.with_clip_rect(rect.shrink(4.));
    for (i, text) in lines.iter().enumerate() {
        let center = padding + (i as f32 + 0.5) * pitch;
        let pos = rect.min + vec2(inset, center - if compact { 0. } else { 1. });
        let row = painter.text(
            pos,
            egui::Align2::LEFT_CENTER,
            text,
            font.clone(),
            Color32::WHITE,
        );
        let r = ui.interact(
            row.intersect(rect),
            ui.id().with(("capture_info", slot, i)),
            egui::Sense::hover(),
        );
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, text));
        if row.right() > rect.right() - 4. {
            r.on_hover_text(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nefkon_core::photo::NikonShooting;

    #[test]
    fn missing_is_distinct_from_an_explicit_zero() {
        let mut p = Photo::default();
        assert!(lines(&p).is_empty());
        p.aperture = Some(0.);
        p.exposure_bias = Some(0.);
        assert_eq!(lines(&p), ["f/0", "0EV"]);
        p.nikon.white_balance = "SUNNY".into();
        p.nikon.auto_kelvin = Some(4200);
        p.nikon.fine_tune = Some([-0.25, 0.5]);
        assert_eq!(white_balance(&p), "SUNNY, -0.25, 0.5");
    }

    #[test]
    fn cropped_capture_info_uses_recorded_dimensions_and_style() {
        let mut p = Photo {
            dimensions: Some([5568, 3128]),
            ..Default::default()
        };
        p.nikon.image_area = Some(9);
        assert_eq!(image_size(&p), "5568x3128, DX 16:9");
        p.nikon.picture_control = Some(nefkon_core::photo::PictureControl {
            name: "AUTO".into(),
            base: "AUTO".into(),
            contrast: None,
            brightness: None,
            saturation: None,
            hue: None,
        });
        assert_eq!(picture_control(&p), "[A] 自动");
    }
    #[test]
    fn capture_style_omits_unknown_controls() {
        let mut p = Photo::default();
        assert!(picture_control(&p).is_empty());
        p.nikon.picture_control = Some(nefkon_core::photo::PictureControl {
            name: "PORTRAIT".into(),
            base: "PORTRAIT".into(),
            contrast: Some(-3.),
            brightness: Some(0.),
            saturation: Some(-1.),
            hue: None,
        });
        assert_eq!(
            picture_control(&p),
            "[PT] 人像\n对比度 -3\n亮度 0\n饱和度 -1"
        );
    }
    #[test]
    fn source_card_has_no_dependency_on_focus_or_recipe() {
        let p = Photo {
            time: "2026:12:17 16:41:43".into(),
            subsecond: "04".into(),
            model: "NIKON Z 30".into(),
            file_bytes: Some(24_161_857),
            dimensions: Some([5568, 3712]),
            iso: Some(400),
            focal: Some(35.),
            shutter: Some(1. / 500.),
            aperture: Some(0.),
            exposure_bias: Some(-0.5),
            nikon: NikonShooting {
                raw_size: Some(1),
                image_area: Some(12),
                shutter_mode: Some(80),
                white_balance: "AUTO1".into(),
                fine_tune: Some([0., 0.]),
                auto_kelvin: Some(4240),
                picture_control: None,
            },
            ..Default::default()
        };
        assert_eq!(
            lines(&p),
            [
                "2026/12/17 16:41:43.04",
                "Nikon Z 30",
                "L(5568x3712), DX - 23.0 MB",
                "35mm - ISO 400",
                "1/500秒(自动)  - f/0",
                "-0.5EV - Auto1, 0, 0 (4240K)"
            ]
        );
    }
}
