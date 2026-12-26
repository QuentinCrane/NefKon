//! Rasterize local fonts at the target density. No system font files are embedded or shipped.
use super::{Align, Cell, Result, Rgb, RgbImage};
use ab_glyph::{Font, FontArc, ScaleFont, point};
use std::sync::OnceLock;

fn face(bold: bool) -> Result<&'static FontArc> {
    static NORMAL: OnceLock<Option<FontArc>> = OnceLock::new();
    static BOLD: OnceLock<Option<FontArc>> = OnceLock::new();
    let cell = if bold { &BOLD } else { &NORMAL };
    cell.get_or_init(|| {
        #[cfg(target_os = "macos")]
        let fonts = if bold {
            [
                "/System/Library/Fonts/STHeiti Medium.ttc",
                "/System/Library/Fonts/STHeiti Light.ttc",
            ]
        } else {
            [
                "/System/Library/Fonts/STHeiti Light.ttc",
                "/System/Library/Fonts/STHeiti Medium.ttc",
            ]
        };
        #[cfg(not(target_os = "macos"))]
        let fonts = if bold {
            [
                "C:/Windows/Fonts/msyhbd.ttc",
                "C:/Windows/Fonts/simhei.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            ]
        } else {
            [
                "C:/Windows/Fonts/msyh.ttc",
                "C:/Windows/Fonts/simsun.ttc",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            ]
        };
        fonts
            .iter()
            .find_map(|p| FontArc::try_from_vec(std::fs::read(p).ok()?).ok())
    })
    .as_ref()
    .ok_or_else(|| "无法读取打印字体，请检查系统字体或关闭打印信息".into())
}
pub(super) struct Ink {
    scale: f32,
    color: Rgb<u8>,
    bold: bool,
    pub shortened: usize,
}
impl Ink {
    pub fn new(scale: f32, color: Rgb<u8>, bold: bool) -> Self {
        Self {
            scale,
            color,
            bold,
            shortened: 0,
        }
    }
    pub fn write(
        &mut self,
        canvas: &mut RgbImage,
        text: &str,
        area: Cell,
        align: Align,
    ) -> Result<()> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(());
        }
        let font = face(self.bold)?;
        let size = area.h * 0.92;
        let scaled = font.as_scaled(size);
        let mut line = vec![];
        let mut width = 0.;
        let max = area.w - 2.;
        let ellipsis = font.glyph_id('…');
        let tail = scaled.h_advance(ellipsis);
        if max < tail {
            return Err("文字区域过窄，请调整页边距或关闭页码".into());
        }
        for ch in text.chars().filter(|c| !c.is_control()) {
            let id = font.glyph_id(ch);
            let advance = scaled.h_advance(id);
            if width + advance > max {
                while width + tail > max {
                    if let Some((_, start)) = line.pop() {
                        width = start;
                    } else {
                        break;
                    }
                }
                line.push((ellipsis, width));
                width += tail;
                self.shortened += 1;
                break;
            }
            line.push((id, width));
            width += advance;
        }
        let x = area.x
            + match align {
                Align::Left => 1.,
                Align::Center => (area.w - width) / 2.,
                Align::Right => area.w - width - 1.,
            };
        let y = area.y + (area.h - size) / 2. + scaled.ascent();
        for (id, start) in line {
            let g = id.with_scale_and_position(
                size * self.scale,
                point((x + start) * self.scale, y * self.scale),
            );
            if let Some(shape) = font.outline_glyph(g) {
                let min = shape.px_bounds().min;
                shape.draw(|dx, dy, alpha| {
                    let x = dx as i32 + min.x as i32;
                    let y = dy as i32 + min.y as i32;
                    if let Some(pixel) = canvas.get_pixel_mut_checked(x as u32, y as u32) {
                        for (old, ink) in pixel.0.iter_mut().zip(self.color.0) {
                            *old = (*old as f32 * (1. - alpha) + ink as f32 * alpha).round() as u8;
                        }
                    }
                });
            }
        }
        Ok(())
    }
}
