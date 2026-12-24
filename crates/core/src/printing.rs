//! A4 print layout and local PDF generation. Does not open a printer or spool jobs.
use crate::{
    Result,
    catalog::Edits,
    decode,
    engine::{Mode, Quality, Registry},
    render,
};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref};
use std::{
    io::Write,
    path::{Path, PathBuf},
};
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub landscape: bool,
    pub per_page: u8,
    pub margin_mm: f32,
    pub dpi: u16,
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            landscape: false,
            per_page: 1,
            margin_mm: 10.,
            dpi: 300,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Layout {
    pub fn page(&self) -> [f32; 2] {
        if self.landscape {
            [841.89, 595.28]
        } else {
            [595.28, 841.89]
        }
    }
    pub fn cells(&self) -> Result<Vec<Cell>> {
        if ![1, 2, 4, 6, 9, 12, 20].contains(&self.per_page)
            || !(3.0..=25.).contains(&self.margin_mm)
            || ![150, 300].contains(&self.dpi)
        {
            return Err("invalid print settings".into());
        }
        let [w, h] = self.page();
        let m = self.margin_mm * 72. / 25.4;
        let gap = 8.;
        let (cols, rows) = match (self.per_page, self.landscape) {
            (1, _) => (1, 1),
            (2, true) => (2, 1),
            (2, false) => (1, 2),
            (4, _) => (2, 2),
            (6, true) => (3, 2),
            (6, false) => (2, 3),
            (9, _) => (3, 3),
            (12, true) => (4, 3),
            (12, false) => (3, 4),
            (20, true) => (5, 4),
            _ => (4, 5),
        };
        let cw = (w - 2. * m - gap * (cols - 1) as f32) / cols as f32;
        let ch = (h - 2. * m - gap * (rows - 1) as f32) / rows as f32;
        Ok((0..self.per_page)
            .map(|i| Cell {
                x: m + (i % cols) as f32 * (cw + gap),
                y: m + (i / cols) as f32 * (ch + gap),
                w: cw,
                h: ch,
            })
            .collect())
    }
}
impl Cell {
    pub fn fit(&self, iw: u32, ih: u32) -> Cell {
        let (iw, ih) = (iw as f32, ih as f32);
        let s = (self.w / iw).min(self.h / ih);
        let (w, h) = (iw * s, ih * s);
        Cell {
            x: self.x + (self.w - w) / 2.,
            y: self.y + (self.h - h) / 2.,
            w,
            h,
        }
    }
}
#[derive(Clone)]
pub struct Item {
    pub path: PathBuf,
    pub edits: Edits,
}
pub fn write_pdf(
    path: &Path,
    items: &[Item],
    layout: Layout,
    mode: Mode,
    engines: &Registry,
    mut progress: impl FnMut(usize, usize),
) -> Result<usize> {
    if items.is_empty() || items.len() > 100 {
        return Err("print 1 to 100 images per PDF".into());
    }
    if !path
        .extension()
        .is_some_and(|v| v.eq_ignore_ascii_case("pdf"))
    {
        return Err("select a .pdf destination".into());
    }
    let [w, h] = layout.page();
    let cells = layout.cells()?;
    let page_count = items.len().div_ceil(cells.len());
    let mut pdf = Pdf::new();
    let catalog = Ref::new(1);
    let root = Ref::new(2);
    let mut next = 3;
    let page_ids: Vec<_> = (0..page_count)
        .map(|_| {
            let r = Ref::new(next);
            next += 1;
            r
        })
        .collect();
    pdf.catalog(catalog).pages(root);
    pdf.pages(root)
        .kids(page_ids.iter().copied())
        .count(page_count as i32);
    for (page, chunk) in page_ids.into_iter().zip(items.chunks(cells.len())) {
        let content_id = Ref::new(next);
        next += 1;
        let mut refs = Vec::new();
        let mut content = Content::new();
        for (slot, item) in chunk.iter().enumerate() {
            let index = (page.get() - 3) as usize * cells.len() + slot + 1;
            progress(index, items.len());
            let mut img = if decode::is_raw(&item.path) {
                let s = engines.select(mode, &item.path, &item.edits)?;
                image::DynamicImage::ImageRgb16(
                    s.prepare(&item.path, Quality::Full)?.render(&item.edits)?,
                )
            } else {
                render::adjust_rgb(decode::preview(&item.path)?, &item.edits)?
            };
            let fit = cells[slot].fit(img.width(), img.height());
            let maxpx = ((fit.w.max(fit.h) * f32::from(layout.dpi)) / 72.).ceil() as u32;
            if img.width().max(img.height()) > maxpx {
                img = image::DynamicImage::ImageRgb16(render::limit_edge(
                    img.into_rgb16(),
                    Some(maxpx.max(1)),
                )?);
            }
            let rgb = img.into_rgb8();
            let mut jpeg = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 95).encode_image(&rgb)?;
            let id = Ref::new(next);
            next += 1;
            let key = format!("Im{slot}");
            let mut xo = pdf.image_xobject(id, &jpeg);
            xo.filter(Filter::DctDecode);
            xo.width(rgb.width() as i32);
            xo.height(rgb.height() as i32);
            xo.color_space().device_rgb();
            xo.bits_per_component(8);
            xo.finish();
            content.save_state();
            content.transform([fit.w, 0., 0., fit.h, fit.x, h - fit.y - fit.h]);
            content.x_object(Name(key.as_bytes()));
            content.restore_state();
            refs.push((key, id));
        }
        let mut pg = pdf.page(page);
        pg.parent(root)
            .media_box(Rect::new(0., 0., w, h))
            .contents(content_id);
        {
            let mut resources = pg.resources();
            let mut x = resources.x_objects();
            for (n, id) in &refs {
                x.pair(Name(n.as_bytes()), *id);
            }
        }
        pg.finish();
        pdf.stream(content_id, &content.finish());
    }
    // Atomic output and no replacement; produce complete PDF or no destination.
    let parent = path.parent().ok_or("missing PDF destination folder")?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(&pdf.finish())?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path)?;
    Ok(page_count)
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
