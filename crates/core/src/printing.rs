//! Page geometry is in points. Preview, local PDF and printer use the same compositor.
use crate::{
    Result,
    catalog::Edits,
    decode,
    engine::{Mode, Quality, Registry},
    render,
};
use image::{Rgb, RgbImage};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref};
use std::{
    io::Write,
    path::{Path, PathBuf},
};
mod lettering;
use lettering::Ink;
const MM: f32 = 72. / 25.4;
const GAP: f32 = 8.;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub enum Paper {
    #[default]
    A4,
    A5,
    Letter,
    Photo,
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub enum Grid {
    #[default]
    Preset,
    Rows(u8, u8),
    Size(u16, u16),
    Count(u8),
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub landscape: bool,
    pub per_page: u8,
    pub margin_mm: f32,
    pub dpi: u16,
    pub paper: Paper,
    pub grid: Grid,
    pub rotate: bool,
    pub fill: bool,
    pub dark: bool,
    pub border_mm: f32,
    pub scale: u8,
    pub quick: bool,
    pub copies: u8,
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            landscape: false,
            per_page: 1,
            margin_mm: 10.,
            dpi: 300,
            paper: Paper::A4,
            grid: Grid::Preset,
            rotate: false,
            fill: false,
            dark: false,
            border_mm: 0.,
            scale: 100,
            quick: false,
            copies: 1,
        }
    }
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Info {
    pub filename: bool,
    pub date: bool,
    pub time: bool,
    pub camera: bool,
    pub exposure: bool,
    pub comment: String,
    pub header: String,
    pub footer: String,
    pub header_align: Align,
    pub footer_align: Align,
    pub numbers: bool,
    pub top: bool,
    pub total: bool,
    pub large: bool,
    pub bold: bool,
}
impl Info {
    fn line(&self) -> f32 {
        if self.large { 16. } else { 12. }
    }
    fn has_band(&self, top: bool) -> bool {
        (self.numbers && self.top == top)
            || !(if top { &self.header } else { &self.footer })
                .trim()
                .is_empty()
    }
    fn rows(&self) -> usize {
        [
            self.filename,
            self.date || self.time,
            self.camera,
            self.exposure,
            !self.comment.trim().is_empty(),
        ]
        .into_iter()
        .filter(|v| *v)
        .count()
    }
    fn captions(&self, path: &Path) -> Vec<String> {
        let mut out = vec![];
        if self.filename {
            out.push(
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        if self.date || self.time || self.camera || self.exposure {
            let meta = crate::photo::read(path).unwrap_or_default();
            if self.date || self.time {
                let (date, time) = meta.time.split_once(' ').unwrap_or((&meta.time, ""));
                let mut fields = vec![];
                if self.date {
                    fields.push(date.replace(':', "-"));
                }
                if self.time {
                    fields.push(time.to_owned());
                }
                out.push(fields.join(" "));
            }
            if self.camera {
                out.push(
                    [meta.model, meta.lens]
                        .into_iter()
                        .filter(|s| !s.trim().is_empty())
                        .collect::<Vec<_>>()
                        .join("   "),
                );
            }
            if self.exposure {
                let mut fields = vec![];
                if let Some(t) = meta.shutter.filter(|t| *t > 0.) {
                    fields.push(if t < 1. {
                        format!("1/{:.0} s", 1. / t)
                    } else {
                        format!("{t} s")
                    });
                }
                if let Some(a) = meta.aperture.filter(|a| *a > 0.) {
                    fields.push(format!("f/{a:.1}"));
                }
                if let Some(iso) = meta.iso {
                    fields.push(format!("ISO {iso}"));
                }
                if let Some(f) = meta.focal {
                    fields.push(format!("{f} mm"));
                }
                out.push(fields.join("   "));
            }
        }
        if !self.comment.trim().is_empty() {
            out.push(self.comment.clone());
        }
        out
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Cell {
    fn inset(self, x: f32, y: f32) -> Self {
        Self {
            x: self.x + x,
            y: self.y + y,
            w: self.w - 2. * x,
            h: self.h - 2. * y,
        }
    }
    fn fit(self, iw: u32, ih: u32) -> Self {
        let s = (self.w / iw as f32).min(self.h / ih as f32);
        self.inset((self.w - iw as f32 * s) / 2., (self.h - ih as f32 * s) / 2.)
    }
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Options {
    pub layout: Layout,
    pub info: Info,
}
impl Layout {
    pub fn page(&self) -> [f32; 2] {
        let [w, h] = match self.paper {
            Paper::A4 => [210. * MM, 297. * MM],
            Paper::A5 => [148. * MM, 210. * MM],
            Paper::Letter => [612., 792.],
            Paper::Photo => [101.6 * MM, 152.4 * MM],
        };
        if self.landscape { [h, w] } else { [w, h] }
    }
    fn grid(&self, area: Cell, extra: f32) -> Result<(usize, usize, usize)> {
        let (cols, rows, count) = match self.grid {
            Grid::Preset => {
                let (c, r) = match self.per_page {
                    1 => (1, 1),
                    2 => (1, 2),
                    4 => (2, 2),
                    6 => (2, 3),
                    9 => (3, 3),
                    12 => (3, 4),
                    20 => (4, 5),
                    _ => return Err("预设张数无效".into()),
                };
                if self.landscape {
                    (r, c, r * c)
                } else {
                    (c, r, r * c)
                }
            }
            Grid::Rows(c, r) => {
                let (c, r) = (c as usize, r as usize);
                (c, r, c * r)
            }
            Grid::Count(n) => {
                let n = n as usize;
                let c = (1..=n)
                    .min_by(|a, b| {
                        let score = |c: usize| {
                            let r = n.div_ceil(c);
                            let ratio = (area.w / c as f32) / (area.h / r as f32);
                            ratio.ln().abs() + ((c * r - n) as f32 / n as f32)
                        };
                        score(*a).total_cmp(&score(*b))
                    })
                    .ok_or("每页张数无效")?;
                (c, n.div_ceil(c), n)
            }
            Grid::Size(w, h) => {
                if w < 10 || h < 10 {
                    return Err("照片尺寸过小".into());
                }
                let c = ((area.w + GAP) / (w as f32 * MM + GAP)).floor() as usize;
                let r = ((area.h + GAP) / (h as f32 * MM + extra + GAP)).floor() as usize;
                (c, r, c * r)
            }
        };
        if count == 0 || count > 100 {
            return Err("页面无法容纳指定尺寸，或单页超过 100 张".into());
        }
        Ok((cols, rows, count))
    }
    pub fn cells(&self) -> Result<Vec<Cell>> {
        Options {
            layout: *self,
            ..Default::default()
        }
        .cells()
    }
}
impl Options {
    pub fn cells(&self) -> Result<Vec<Cell>> {
        let l = self.layout;
        if !(3.0..=25.).contains(&l.margin_mm)
            || ![150, 300].contains(&l.dpi)
            || !(0.0..=5.).contains(&l.border_mm)
            || !(10..=100).contains(&l.scale)
            || !(1..=20).contains(&l.copies)
        {
            return Err("打印设置超出范围".into());
        }
        let [w, h] = l.page();
        let m = l.margin_mm * MM;
        let band = self.info.line() + GAP;
        let top = if self.info.has_band(true) { band } else { 0. };
        let bottom = if self.info.has_band(false) { band } else { 0. };
        let a = Cell {
            x: m,
            y: m + top,
            w: w - 2. * m,
            h: h - 2. * m - top - bottom,
        };
        let rows = self.info.rows();
        let extra = rows as f32 * self.info.line() + if rows > 0 { 3. } else { 0. };
        let (cols, lines, count) = l.grid(a, extra)?;
        let (cw, ch) = if let Grid::Size(w, h) = l.grid {
            (w as f32 * MM, h as f32 * MM + extra)
        } else {
            (
                (a.w + GAP) / cols as f32 - GAP,
                (a.h + GAP) / lines as f32 - GAP,
            )
        };
        let border = MM * l.border_mm;
        let min = 2. * border + 14.;
        if cw < min || ch - extra < min || (rows > 0 && cw < 40.) {
            return Err("照片或文字空间不足，请减少行列、边框或信息项".into());
        }
        let start = a.inset(
            (a.w + GAP - (cw + GAP) * cols as f32) / 2.,
            (a.h + GAP - (ch + GAP) * lines as f32) / 2.,
        );
        let cells = (0..count)
            .map(|i| {
                let mut c = Cell {
                    x: start.x + (i % cols) as f32 * (cw + GAP),
                    y: start.y + (i / cols) as f32 * (ch + GAP),
                    w: cw,
                    h: ch - extra,
                };
                if count == 1 && l.grid == Grid::Preset {
                    let shrink = (100 - l.scale) as f32 / 200.;
                    c = c.inset(c.w * shrink, c.h * shrink);
                }
                c
            })
            .collect::<Vec<_>>();
        if cells.iter().any(|c| c.w < min || c.h < min) {
            Err("图像比例过小，请调整边框或尺寸".into())
        } else {
            Ok(cells)
        }
    }
}
#[derive(Clone, PartialEq)]
pub struct Item {
    pub path: PathBuf,
    pub edits: Edits,
}
#[derive(Clone, PartialEq)]
pub struct Job {
    pub items: Vec<Item>,
    pub options: Options,
    pub mode: Mode,
}
pub struct Sheet {
    pub image: RgbImage,
    pub shortened: usize,
}
impl Job {
    pub fn count(&self) -> usize {
        self.items.len() * self.options.layout.copies as usize
    }
    pub fn pages(&self) -> Result<usize> {
        if self.items.is_empty() || self.count() > 100 {
            return Err("每次打印 1 至 100 张，含逐张份数".into());
        }
        Ok(self.count().div_ceil(self.options.cells()?.len()))
    }
    pub fn render(
        &self,
        page: usize,
        preview: bool,
        engines: &Registry,
        cancel: impl Fn() -> bool,
    ) -> Result<Sheet> {
        let pages = self.pages()?;
        if page >= pages {
            return Err("预览页码无效".into());
        }
        let cells = self.options.cells()?;
        let l = self.options.layout;
        let info = &self.options.info;
        let [w, h] = l.page();
        let scale = if preview {
            1152. / w.max(h)
        } else {
            l.dpi as f32 / 72.
        };
        let bg = if l.dark {
            Rgb([20, 20, 20])
        } else {
            Rgb([255, 255, 255])
        };
        let fg = if l.dark {
            Rgb([255, 255, 255])
        } else {
            Rgb([20, 20, 20])
        };
        let mut canvas = RgbImage::from_pixel(px(w, scale), px(h, scale), bg);
        let mut ink = Ink::new(scale, fg, info.bold);
        let m = l.margin_mm * MM;
        for top in [true, false] {
            if !info.has_band(top) {
                continue;
            }
            let (text, align) = if top {
                (&info.header, info.header_align)
            } else {
                (&info.footer, info.footer_align)
            };
            let mut band = Cell {
                x: m,
                y: if top { m } else { h - m - info.line() },
                w: w - 2. * m,
                h: info.line(),
            };
            if info.numbers && info.top == top {
                let n = if info.total {
                    format!("{} / {pages}", page + 1)
                } else {
                    (page + 1).to_string()
                };
                let nw = (info.line() * 5.).min(band.w);
                ink.write(
                    &mut canvas,
                    &n,
                    Cell {
                        x: band.x + band.w - nw,
                        w: nw,
                        ..band
                    },
                    Align::Right,
                )?;
                band.w -= nw + GAP;
            }
            ink.write(&mut canvas, text, band, align)?;
        }
        let per = cells.len();
        for (slot, c) in cells.into_iter().enumerate() {
            if cancel() {
                return Err("已停止打印".into());
            }
            let Some(item) = self.items.get((page * per + slot) / l.copies as usize) else {
                break;
            };
            let raw = decode::is_raw(&item.path);
            if raw && l.quick && item.edits.masks.requires_assets() {
                return Err("智能蒙版打印需要完整显影，请关闭快速打印".into());
            }
            let assets = crate::mask_assets::MaskAssets::load(&item.path, &item.edits)?;
            let mut img = if raw && !l.quick {
                let quality = if preview {
                    Quality::Preview(1536)
                } else {
                    Quality::Full
                };
                let provider = engines.select(self.mode, &item.path, &item.edits)?;
                image::DynamicImage::ImageRgb16(
                    provider
                        .prepare(&item.path, quality)?
                        .render_with_assets(&item.edits, &assets)?,
                )
            } else {
                let source = decode::preview(&item.path)?;
                if raw {
                    source
                } else {
                    render::adjust_rgb_with_assets(source, &item.edits, &assets)?
                }
            };
            if cancel() {
                return Err("已停止打印".into());
            }
            let b = l.border_mm * MM;
            let inner = c.inset(b, b);
            if l.rotate && (img.width() > img.height()) != (inner.w > inner.h) {
                img = img.rotate90();
            }
            let fit = if l.fill {
                inner
            } else {
                inner.fit(img.width(), img.height())
            };
            if b > 0. {
                let frame = fit.inset(-b, -b);
                let x = px(frame.x, scale);
                let y = px(frame.y, scale);
                for row in y..px(frame.y + frame.h, scale).min(canvas.height()) {
                    for col in x..px(frame.x + frame.w, scale).min(canvas.width()) {
                        canvas.put_pixel(col, row, fg);
                    }
                }
            }
            let tw = px(fit.w, scale).max(1);
            let th = px(fit.h, scale).max(1);
            let filter = if preview {
                image::imageops::FilterType::Triangle
            } else {
                image::imageops::FilterType::Lanczos3
            };
            // Crop before resizing, so even a very wide panorama stays within the cell budget.
            if l.fill {
                let (w, h) = (img.width(), img.height());
                let cw = ((h as u64 * tw as u64).div_ceil(th as u64)).clamp(1, w as u64) as u32;
                let ch = ((w as u64 * th as u64).div_ceil(tw as u64)).clamp(1, h as u64) as u32;
                if cw != w || ch != h {
                    img = img.crop_imm((w - cw) / 2, (h - ch) / 2, cw, ch);
                }
            }
            let scaled = img.resize_exact(tw, th, filter);
            image::imageops::replace(
                &mut canvas,
                &scaled.into_rgb8(),
                px(fit.x, scale) as i64,
                px(fit.y, scale) as i64,
            );
            for (i, text) in info.captions(&item.path).iter().enumerate() {
                let line = Cell {
                    x: c.x,
                    y: c.y + c.h + 3. + i as f32 * info.line(),
                    w: c.w,
                    h: info.line(),
                };
                ink.write(&mut canvas, text, line, Align::Center)?;
            }
        }
        Ok(Sheet {
            image: canvas,
            shortened: ink.shortened,
        })
    }
}
fn px(v: f32, scale: f32) -> u32 {
    (v * scale).round() as u32
}
impl Job {
    pub fn write_pdf(
        &self,
        path: &Path,
        engines: &Registry,
        cancel: impl Fn() -> bool,
        mut progress: impl FnMut(usize, usize),
    ) -> Result<usize> {
        let count = self.pages()?;
        if !path
            .extension()
            .is_some_and(|v| v.eq_ignore_ascii_case("pdf"))
        {
            return Err("请选择 PDF 文件名".into());
        }
        if path.exists() {
            return Err("PDF 已存在，请更换名称".into());
        }
        let [w, h] = self.options.layout.page();
        let mut pdf = Pdf::new();
        let catalog = Ref::new(1);
        let root = Ref::new(2);
        let pages: Vec<_> = (0..count).map(|n| Ref::new(3 + n as i32 * 3)).collect();
        pdf.catalog(catalog).pages(root);
        pdf.pages(root)
            .kids(pages.iter().copied())
            .count(count as i32);
        for (index, page) in pages.into_iter().enumerate() {
            progress(index + 1, count);
            let sheet = self.render(index, false, engines, &cancel)?;
            let img = sheet.image;
            let mut jpeg = vec![];
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 95).encode_image(&img)?;
            let content_id = Ref::new(page.get() + 1);
            let id = Ref::new(page.get() + 2);
            let key = Name(b"Sheet");
            let mut xo = pdf.image_xobject(id, &jpeg);
            xo.filter(Filter::DctDecode);
            xo.width(img.width() as i32);
            xo.height(img.height() as i32);
            xo.color_space().device_rgb();
            xo.bits_per_component(8);
            xo.finish();
            let mut content = Content::new();
            content
                .save_state()
                .transform([w, 0., 0., h, 0., 0.])
                .x_object(key)
                .restore_state();
            let mut pg = pdf.page(page);
            pg.parent(root)
                .media_box(Rect::new(0., 0., w, h))
                .contents(content_id);
            pg.resources().x_objects().pair(key, id);
            pg.finish();
            pdf.stream(content_id, &content.finish());
        }
        let parent = path.parent().ok_or("目标目录无效")?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        temp.write_all(&pdf.finish())?;
        temp.as_file().sync_all()?;
        if cancel() {
            return Err("已取消输出 PDF".into());
        }
        temp.persist_noclobber(path)?;
        Ok(count)
    }
}
pub fn write_pdf(
    path: &Path,
    items: &[Item],
    layout: Layout,
    mode: Mode,
    engines: &Registry,
    progress: impl FnMut(usize, usize),
) -> Result<usize> {
    Job {
        items: items.to_vec(),
        options: Options {
            layout,
            ..Default::default()
        },
        mode,
    }
    .write_pdf(path, engines, || false, progress)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contact_sheet_cells_stay_inside_printable_page_without_overlap() {
        for landscape in [true, false] {
            for per_page in [1, 2, 4, 6, 9, 12, 20] {
                let layout = Layout {
                    landscape,
                    per_page,
                    margin_mm: 25.,
                    ..Default::default()
                };
                let [w, h] = layout.page();
                let cells = layout.cells().unwrap();
                assert_eq!(cells.len(), usize::from(per_page));
                for (i, a) in cells.iter().enumerate() {
                    assert!(a.x > 70. && a.y > 70. && a.x + a.w < w - 70. && a.y + a.h < h - 70.);
                    for b in &cells[..i] {
                        assert!(
                            a.x + a.w < b.x
                                || b.x + b.w < a.x
                                || a.y + a.h < b.y
                                || b.y + b.h < a.y
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn a4_and_fit() {
        let l = Layout {
            landscape: true,
            per_page: 4,
            ..Default::default()
        };
        let cells = l.cells().unwrap();
        assert_eq!(cells.len(), 4);
        let c = cells[0];
        let r = c.fit(4000, 2000);
        assert!((r.w / r.h - 2.).abs() < 0.01);
        assert!(r.w <= c.w && r.h <= c.h);
        assert!(cells[1].x > cells[0].x + cells[0].w);
        assert!(cells[2].y > cells[0].y + cells[0].h);
    }
    #[test]
    fn pdf_creates_two_pages_and_never_overwrites() {
        let d = tempfile::tempdir().unwrap();
        let photo = d.path().join("fixture.jpg");
        let pdf = d.path().join("print.pdf");
        image::RgbImage::from_pixel(40, 20, image::Rgb([90, 110, 130]))
            .save(&photo)
            .unwrap();
        let items = vec![
            Item {
                path: photo,
                edits: Edits::default()
            };
            3
        ];
        let layout = Layout {
            per_page: 2,
            ..Default::default()
        };
        assert_eq!(
            write_pdf(
                &pdf,
                &items,
                layout,
                Mode::Independent,
                &Registry::default(),
                |_, _| {}
            )
            .unwrap(),
            2
        );
        let old = std::fs::read(&pdf).unwrap();
        assert!(old.starts_with(b"%PDF-"));
        assert!(
            write_pdf(
                &pdf,
                &items,
                layout,
                Mode::Independent,
                &Registry::default(),
                |_, _| {}
            )
            .is_err()
        );
        assert_eq!(std::fs::read(pdf).unwrap(), old);
    }
}
