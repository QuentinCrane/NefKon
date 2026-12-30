//! Read standard TIFF/Exif and selected documented Nikon shooting and AFInfo2 fields.
//! ExifTool Nikon AFInfo2V0300/V0400: image dimensions, AF centre and area size.
//! GPS is read separately only on explicit local inspection; no private lens data, Nikon SDK or external executable.
use crate::Result;
use std::{fs::File, io::Read, path::Path};
#[derive(Debug, Default, Clone)]
pub struct Photo {
    pub make: String,
    pub model: String,
    pub lens: String,
    pub time: String,
    pub subsecond: String,
    pub file_bytes: Option<u64>,
    pub dimensions: Option<[u32; 2]>,
    pub exposure_bias: Option<f64>,
    pub auto_white_balance: Option<bool>,
    pub nikon: NikonShooting,
    pub iso: Option<u32>,
    pub shutter: Option<f64>,
    pub aperture: Option<f64>,
    pub focal: Option<f64>,
    pub focus: Option<Focus>,
    pub orientation: u16,
}
/// Optional, read-only capture metadata. No changes to the source file.
#[derive(Debug, Default, Clone)]
pub struct NikonShooting {
    pub raw_size: Option<u16>,
    pub image_area: Option<u16>,
    pub shutter_mode: Option<u16>,
    pub white_balance: String,
    pub fine_tune: Option<[f64; 2]>,
    pub auto_kelvin: Option<u16>,
    pub picture_control: Option<PictureControl>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PictureControl {
    pub name: String,
    pub base: String,
    pub contrast: Option<f32>,
    pub brightness: Option<f32>,
    pub saturation: Option<f32>,
    pub hue: Option<f32>,
}

impl PictureControl {
    // Only this capture configuration has paired full-resolution references.
    // Never infer the source look from the camera model or from a custom name.
    pub(crate) fn low_contrast_portrait(&self) -> bool {
        self.name == "PORTRAIT"
            && self.base == "PORTRAIT"
            && self.contrast == Some(-3.)
            && self.brightness == Some(0.)
            && self.saturation == Some(-1.)
            && self.hue == Some(0.)
    }
}
impl Photo {
    pub fn image_dimensions(&self) -> Option<[u32; 2]> {
        self.dimensions
            .or_else(|| self.focus.map(|f| f.frame.map(u32::from)))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Focus {
    pub frame: [u16; 2],
    pub center: [u16; 2],
    pub size: [u16; 2],
}
#[derive(Debug, Clone, Copy)]
pub struct FocusGeometry {
    pub bounds: [f32; 4],
    pub point: Option<[f32; 2]>,
}
/// Independent projective and radial screen mapping, applied after manual rotation/straighten.
pub fn manual_geometry(point: [f32; 2], e: &crate::catalog::Edits, inverse: bool) -> [f32; 2] {
    let calibrated = |p| {
        e.camera_fit
            .map_or(p, |fit| fit.map(p, e.turns % 2 == 1, inverse))
    };
    if e.perspective == [0.; 2] && e.distortion == 0. {
        return calibrated(point);
    }
    let point = if inverse { point } else { calibrated(point) };
    let [kx, ky] = e.perspective.map(|v| v * 0.30);
    let k = e.distortion * 0.12;
    let mut x = 2. * point[0] - 1.;
    let mut y = 2. * point[1] - 1.;
    if inverse {
        let d = 1. - kx * x - ky * y;
        if d <= 0.001 {
            return [f32::INFINITY; 2];
        }
        x /= d;
        y /= d;
        if k != 0. {
            let rd = (x * x + y * y).sqrt();
            if rd > 0. {
                let mut lo = 0.;
                let mut hi = 1.42;
                if hi * (1. + k * hi * hi) < rd {
                    return [f32::INFINITY; 2];
                }
                for _ in 0..20 {
                    let r = (lo + hi) / 2.;
                    if r * (1. + k * r * r) < rd {
                        lo = r;
                    } else {
                        hi = r;
                    }
                }
                let scale = (lo + hi) / 2. / rd;
                x *= scale;
                y *= scale;
            }
        }
    } else {
        let d = 1. + k * (x * x + y * y);
        x *= d;
        y *= d;
        let d = 1. + kx * x + ky * y;
        if d <= 0.001 {
            return [f32::INFINITY; 2];
        }
        x /= d;
        y /= d;
    }
    let p = [0.5 + x / 2., 0.5 + y / 2.];
    if inverse { calibrated(p) } else { p }
}
impl Focus {
    /// Orientation, manual clockwise quarter turns, straighten, then display crop.
    pub fn geometry(
        self,
        orientation: u16,
        edits: &crate::catalog::Edits,
    ) -> Option<FocusGeometry> {
        let e = edits.effective();
        let [w, h] = self.frame.map(f32::from);
        let [x, y] = self.center.map(f32::from);
        let [dw, dh] = self.size.map(f32::from);
        if w * h * dw * dh == 0.
            || x > w
            || y > h
            || dw > w
            || dh > h
            || !(1..=8).contains(&orientation)
            || e.validate().is_err()
        {
            return None;
        }
        let (mut fw, mut fh) = if orientation >= 5 { (h, w) } else { (w, h) };
        if e.turns % 2 == 1 {
            std::mem::swap(&mut fw, &mut fh);
        }
        let (s, c) = e.straighten.to_radians().sin_cos();
        let [l, t, r, b] = e.crop;
        let cw = 1. - l - r;
        let ch = 1. - t - b;
        let transform = |x: f32, y: f32| {
            let (mut u, mut v) = match orientation {
                1 => (x, y),
                2 => (1. - x, y),
                3 => (1. - x, 1. - y),
                4 => (x, 1. - y),
                5 => (y, x),
                6 => (1. - y, x),
                7 => (1. - y, 1. - x),
                8 => (y, 1. - x),
                _ => (x, y),
            };
            for _ in 0..e.turns {
                (u, v) = (1. - v, u);
            }
            let dx = (u - 0.5) * fw;
            let dy = (v - 0.5) * fh;
            let xx = (c * dx - s * dy) / fw + 0.5;
            let yy = (s * dx + c * dy) / fh + 0.5;
            let [xx, yy] = manual_geometry([xx, yy], &e, false);
            [(xx - l) / cw, (yy - t) / ch]
        };
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for (px, py) in [
            ((x - dw / 2.) / w, (y - dh / 2.) / h),
            ((x + dw / 2.) / w, (y - dh / 2.) / h),
            ((x - dw / 2.) / w, (y + dh / 2.) / h),
            ((x + dw / 2.) / w, (y + dh / 2.) / h),
            (x / w, (y - dh / 2.) / h),
            (x / w, (y + dh / 2.) / h),
            ((x - dw / 2.) / w, y / h),
            ((x + dw / 2.) / w, y / h),
            (x / w, y / h),
        ] {
            let a = transform(px, py);
            if a.iter().any(|v| !v.is_finite()) {
                continue;
            }
            for i in 0..2 {
                min[i] = min[i].min(a[i]);
                max[i] = max[i].max(a[i]);
            }
        }
        let boxv = [min[0], min[1], max[0], max[1]].map(|z| z.clamp(0., 1.));
        if boxv[2] <= boxv[0] || boxv[3] <= boxv[1] {
            return None;
        }
        let center = transform(x / w, y / h);
        let point = center
            .iter()
            .all(|v| (0.0..=1.).contains(v))
            .then_some(center);
        Some(FocusGeometry {
            bounds: boxv,
            point,
        })
    }
    pub fn rect(self, orientation: u16, crop: [f32; 4]) -> Option<[f32; 4]> {
        self.geometry(
            orientation,
            &crate::catalog::Edits {
                crop,
                ..Default::default()
            },
        )
        .map(|v| v.bounds)
    }
}
#[derive(Clone, Copy)]
struct Tif<'a> {
    b: &'a [u8],
    le: bool,
}
impl<'a> Tif<'a> {
    fn new(b: &'a [u8]) -> Option<Self> {
        let le = match b.get(..2)? {
            b"II" => true,
            b"MM" => false,
            _ => return None,
        };
        let s = Self { b, le };
        (s.u16(2)? == 42).then_some(s)
    }
    fn u16(self, o: usize) -> Option<u16> {
        self.short(self.b.get(o..o.checked_add(2)?)?)
    }
    fn short(self, b: &[u8]) -> Option<u16> {
        let x = b.get(..2)?.try_into().ok()?;
        Some(if self.le {
            u16::from_le_bytes(x)
        } else {
            u16::from_be_bytes(x)
        })
    }
    fn long(self, b: &[u8]) -> Option<u32> {
        let x = b.get(..4)?.try_into().ok()?;
        Some(if self.le {
            u32::from_le_bytes(x)
        } else {
            u32::from_be_bytes(x)
        })
    }
    fn root(self) -> Option<usize> {
        Some(self.long(self.b.get(4..)?)? as usize)
    }
    fn tag(self, dir: usize, id: u16, kind: u16) -> Option<&'a [u8]> {
        let n = usize::from(self.u16(dir)?);
        if n > 4096 {
            return None;
        }
        for i in 0..n {
            let j = dir.checked_add(2 + i * 12)?;
            let e = self.b.get(j..j.checked_add(12)?)?;
            if self.short(e)? != id {
                continue;
            }
            if self.short(&e[2..])? != kind {
                return None;
            }
            let width = match kind {
                1 | 2 | 7 => 1,
                3 | 8 => 2,
                4 => 4,
                5 | 10 => 8,
                _ => return None,
            };
            let len = (self.long(&e[4..])? as usize).checked_mul(width)?;
            if len <= 4 {
                return e.get(8..8 + len);
            }
            let start = self.long(&e[8..])? as usize;
            return self.b.get(start..start.checked_add(len)?);
        }
        None
    }
    fn asc(self, d: usize, k: u16) -> String {
        self.tag(d, k, 2)
            .and_then(|v| std::str::from_utf8(v.split(|x| *x == 0).next()?).ok())
            .unwrap_or("")
            .trim()
            .chars()
            .take(150)
            .collect()
    }
    fn scalar(self, d: usize, k: u16) -> Option<u16> {
        let b = self.tag(d, k, 3)?;
        (b.len() == 2).then(|| self.short(b))?
    }
    fn dimension(self, d: usize, k: u16) -> Option<u32> {
        self.scalar(d, k)
            .map(u32::from)
            .or_else(|| {
                let b = self.tag(d, k, 4)?;
                (b.len() == 4).then(|| self.long(b))?
            })
            .filter(|v| *v > 0)
    }
    fn signed_ratio(self, b: &[u8]) -> Option<f64> {
        let n = self.long(b)? as i32;
        let den = self.long(b.get(4..)?)? as i32;
        (den != 0).then(|| f64::from(n) / f64::from(den))
    }
    fn rational(self, d: usize, k: u16) -> Option<f64> {
        let b = self.tag(d, k, 5)?;
        let den = self.long(b.get(4..)?)?;
        if den == 0 {
            return None;
        }
        Some(self.long(b)? as f64 / den as f64)
    }
}
fn packet(b: &[u8]) -> Option<&[u8]> {
    if !b.starts_with(&[255, 216]) {
        return Some(b);
    }
    let mut pos = 2;
    while b.get(pos) == Some(&255) {
        while b.get(pos) == Some(&255) {
            pos += 1;
        }
        let m = *b.get(pos)?;
        pos += 1;
        if matches!(m, 0xda | 0xd9) {
            break;
        }
        if m == 1 || (0xd0..=0xd7).contains(&m) {
            continue;
        }
        let n = u16::from_be_bytes(b.get(pos..pos + 2)?.try_into().ok()?) as usize;
        if n < 2 {
            return None;
        }
        let seg = b.get(pos + 2..pos + n)?;
        pos += n;
        if m == 0xe1 && seg.starts_with(b"Exif\0\0") {
            return seg.get(6..);
        }
    }
    None
}
fn nikon_ifd(b: &[u8]) -> Option<Tif<'_>> {
    if !b.starts_with(b"Nikon\0\x02") {
        return None;
    }
    Tif::new(b.get(10..)?)
}

// ExifTool Nikon PictureControl and PictureControl3, MakerNote 0x0023.
// V1 uses whole steps, V3 uses quarter steps. No custom curve or profile payload.
fn picture_control(data: &[u8]) -> Option<PictureControl> {
    let (text_start, controls, divisor) = match data.len() {
        58 if data.starts_with(b"0100") => (4, [51, 52, 53, 54], 1.),
        108 if matches!(&data[..8], b"03000300" | b"03020302" | b"03100310") => {
            (8, [63, 65, 67, 69], 4.)
        }
        _ => return None,
    };
    let name = |field: &[u8]| -> Option<String> {
        let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
        let text = field[..end].trim_ascii();
        if text.is_empty()
            || !text.iter().all(|b| (32..=126).contains(b))
            || field[end..].iter().any(|b| *b != 0)
        {
            return None;
        }
        Some(std::str::from_utf8(text).ok()?.to_owned())
    };
    let setting = |i: usize, max: f32| {
        let value = (f32::from(data[i]) - 128.) / divisor;
        (value.abs() <= max).then_some(value)
    };
    Some(PictureControl {
        name: name(&data[text_start..text_start + 20])?,
        base: name(&data[text_start + 20..text_start + 40])?,
        contrast: setting(controls[0], 3.),
        brightness: setting(controls[1], 1.5),
        saturation: setting(controls[2], 3.),
        hue: setting(controls[3], 3.),
    })
}

// ExifTool Nikon tags 0x0005/0x000b, 0x001b, 0x0034, 0x003e/3f, 0x0045 and 0x004f.
// MakerNote offsets and byte order are relative to its own TIFF header.
fn shooting(p: &mut Photo, s: Tif<'_>, d: usize) {
    let mut n = NikonShooting {
        white_balance: s.asc(d, 5),
        picture_control: s.tag(d, 0x23, 7).and_then(picture_control),
        raw_size: s.scalar(d, 0x3e),
        shutter_mode: s.scalar(d, 0x34),
        auto_kelvin: s.scalar(d, 0x4f).filter(|v| (1000..=50000).contains(v)),
        ..Default::default()
    };
    let area = s.tag(d, 0x1b, 3).filter(|v| v.len() == 14).map(|bytes| {
        // CropHiSpeed: mode, full sensor, recorded area, and its origin.
        let mut fields = [0; 7];
        for (field, &pair) in fields.iter_mut().zip(bytes.as_chunks::<2>().0) {
            *field = if s.le {
                u16::from_le_bytes(pair)
            } else {
                u16::from_be_bytes(pair)
            };
        }
        fields
    });
    n.image_area = area.map(|a| a[0]);
    if let Some(crop) = s.tag(d, 0x45, 3).filter(|v| v.len() == 8)
        && let (Some(w), Some(h)) = (s.short(&crop[4..]), s.short(&crop[6..]))
        && w > 0
        && h > 0
    {
        p.dimensions = Some([u32::from(w), u32::from(h)]);
    }
    n.fine_tune = s
        .tag(d, 0x3f, 10)
        .filter(|v| v.len() == 16)
        .and_then(|b| Some([s.signed_ratio(b)?, s.signed_ratio(&b[8..])?]))
        .or_else(|| {
            let b = s.tag(d, 0x0b, 8).filter(|v| v.len() == 4)?;
            Some([
                f64::from(s.short(b)? as i16),
                f64::from(s.short(&b[2..])? as i16),
            ])
        });
    p.focus = s.tag(d, 0xb7, 7).and_then(|a| af(s, a, p.dimensions, area));
    p.nikon = n;
}
fn af(s: Tif<'_>, a: &[u8], dimensions: Option<[u32; 2]>, area: Option<[u16; 7]>) -> Option<Focus> {
    if a.get(7) != Some(&1) {
        return None;
    }
    let offset = match a.get(..4)? {
        b"0300" | b"0301" => 42,
        b"0400" | b"0401" | b"0402" => 62,
        _ => return None,
    };
    let v = |i: usize| s.short(a.get(i..)?);
    let mut f = Focus {
        frame: [v(offset)?, v(offset + 2)?],
        center: [v(offset + 4)?, v(offset + 6)?],
        size: [v(offset + 8)?, v(offset + 10)?],
    };
    if f.center == [0, 0] {
        return None;
    }
    if let Some([w, h]) = dimensions
        && [w, h] != f.frame.map(u32::from)
    {
        // On some cameras AF coordinates refer to the full image even when the NEF
        // contains a centred crop. Sensor borders can differ between those images.
        // Only translate when both sensor and output dimensions confirm the crop.
        let [mode, fw, fh, cw, ch, x, y] = area?;
        let output = [u16::try_from(w).ok()?, u16::try_from(h).ok()?];
        match mode {
            17 | 18 if w == h && output[1] == f.frame[1] && cw == ch && ch == fh => {}
            6 | 9 if output[0] == f.frame[0] && cw == fw && output[1] < f.frame[1] => {}
            _ => return None,
        }
        for (i, (full, cropped, origin)) in [(fw, cw, x), (fh, ch, y)].into_iter().enumerate() {
            let delta = f.frame[i].checked_sub(output[i])?;
            if full.checked_sub(cropped)? != origin.checked_mul(2)?
                || full.checked_sub(f.frame[i])? > 64
                || cropped.checked_sub(output[i])? > 64
                || delta % 2 != 0
            {
                return None;
            }
            f.center[i] = f.center[i].checked_sub(delta / 2)?;
            if f.center[i] >= output[i] {
                return None;
            }
        }
        f.frame = output;
    }
    f.rect(1, [0.; 4])?;
    Some(f)
}
fn parse(b: &[u8]) -> Option<Photo> {
    let s = Tif::new(packet(b)?)?;
    let d = s.root()?;
    let orient = s.tag(d, 274, 3).and_then(|b| s.short(b)).unwrap_or(1);
    let mut p = Photo {
        make: s.asc(d, 271),
        model: s.asc(d, 272),
        orientation: orient,
        ..Default::default()
    };
    if let Some(ex) = s
        .tag(d, 0x8769, 4)
        .and_then(|b| s.long(b))
        .map(|i| i as usize)
    {
        p.time = s.asc(ex, 0x9003);
        let digits = s.asc(ex, 0x9291);
        if digits.len() <= 9 && digits.bytes().all(|b| b.is_ascii_digit()) {
            p.subsecond = digits;
        }
        p.lens = s.asc(ex, 0xa434);
        p.shutter = s.rational(ex, 0x829a);
        p.aperture = s.rational(ex, 0x829d);
        p.focal = s.rational(ex, 0x920a);
        p.iso = s.tag(ex, 0x8827, 3).and_then(|b| s.short(b)).map(u32::from);
        p.exposure_bias = s
            .tag(ex, 0x9204, 10)
            .filter(|v| v.len() == 8)
            .and_then(|v| s.signed_ratio(v));
        p.auto_white_balance = match s.scalar(ex, 0xa403) {
            Some(0) => Some(true),
            Some(1) => Some(false),
            _ => None,
        };
        if let (Some(w), Some(h)) = (s.dimension(ex, 0xa002), s.dimension(ex, 0xa003)) {
            p.dimensions = Some([w, h]);
        }
        if let Some(note) = s.tag(ex, 0x927c, 7).and_then(nikon_ifd)
            && let Some(root) = note.root()
        {
            shooting(&mut p, note, root);
        }
    }
    Some(p)
}
fn parse_head_complete(b: &[u8]) -> bool {
    let Some(pkt) = packet(b) else {
        return false;
    };
    let Some(s) = Tif::new(pkt) else {
        return false;
    };
    let Some(d) = s.root() else {
        return false;
    };
    if let Some(ex) = s
        .tag(d, 0x8769, 4)
        .and_then(|v| s.long(v))
        .map(|i| i as usize)
    {
        // Confirm the Exif IFD header fits inside the prefix and, if a MakerNote
        // entry exists, its full payload is already inside the prefix.
        let Some(count) = s.u16(ex).map(usize::from) else {
            return false;
        };
        if count > 4096 || ex + 2 + count * 12 > pkt.len() {
            return false;
        }
        for i in 0..count {
            let j = ex + 2 + i * 12;
            let e = &pkt[j..j + 12];
            if s.short(e) == Some(0x927c) {
                return s.tag(ex, 0x927c, 7).is_some();
            }
        }
    }
    true
}

pub fn read_file(file: File, is_tiff: bool) -> Result<Photo> {
    let file_bytes = file.metadata().ok().map(|meta| meta.len());
    let mut p = if is_tiff {
        read_tiff(file)?
    } else {
        // EXIF + Nikon MakerNote sit inside the first 128 KiB on almost every NEF/JPEG.
        // Only read up to 2 MiB when ExifIFD or MakerNote extends beyond 128 KiB.
        const HEAD: usize = 128 * 1024;
        let mut reader = file.take(2 * 1024 * 1024);
        let mut v = Vec::with_capacity(HEAD);
        (&mut reader).take(HEAD as u64).read_to_end(&mut v)?;
        if v.len() == HEAD && !parse_head_complete(&v) {
            reader.read_to_end(&mut v)?;
        }
        parse(&v).ok_or("unsupported or missing EXIF header")?
    };
    p.file_bytes = file_bytes;
    Ok(p)
}

pub fn read(path: &Path) -> Result<Photo> {
    let file = File::open(path)?;
    let is_tiff = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("tiff") || e.eq_ignore_ascii_case("tif"));
    read_file(file, is_tiff)
}
/// Read TIFF tag 700 from a small, complete root IFD. Only a well-formed
/// directory with no such entry counts as proof that XMP was absent.
pub(crate) fn nef_camera_xmp(path: &Path) -> Result<(String, Option<String>)> {
    let mut head = Vec::new();
    File::open(path)?.take(128 * 1024).read_to_end(&mut head)?;
    let tif = Tif::new(&head).ok_or("无法核对 NEF 目录")?;
    let dir = tif.root().ok_or("缺少 NEF 目录")?;
    let count = usize::from(tif.u16(dir).ok_or("NEF 目录不完整")?);
    if !(1..=4096).contains(&count) || tif.asc(dir, 271).trim() != "NIKON CORPORATION" {
        return Err("无法确认尼康原片".into());
    }
    let entries = head
        .get(dir + 2..dir + 2 + 12 * count + 4)
        .ok_or("NEF 目录越界")?;
    let mut tags = entries[..12 * count]
        .as_chunks::<12>()
        .0
        .iter()
        .filter(|entry| tif.short(*entry) == Some(700));
    let xmp = if tags.next().is_some() {
        if tags.next().is_some() {
            return Err("NEF 包含多个 XMP 记录".into());
        }
        let bytes = tif.tag(dir, 700, 1).ok_or("无法核对 NEF 内嵌 XMP")?;
        Some(std::str::from_utf8(bytes)?.to_owned())
    } else {
        None
    };
    Ok((tif.asc(dir, 272).trim().to_owned(), xmp))
}

/// Public TIFF directory reader can seek to trailing IFDs without loading pixel bytes.
fn read_tiff(file: File) -> Result<Photo> {
    use tiff::{
        decoder::{Decoder, ifd::Value},
        tags::Tag,
    };
    let mut d = Decoder::new(file)?;
    let mut p = Photo {
        dimensions: d.dimensions().ok().map(|(w, h)| [w, h]),
        make: d.get_tag_ascii_string(Tag::Make).unwrap_or_default(),
        model: d.get_tag_ascii_string(Tag::Model).unwrap_or_default(),
        orientation: d.get_tag_unsigned(Tag::Orientation).unwrap_or(1),
        ..Default::default()
    };
    if let Ok(ptr) = d
        .get_tag(Tag::ExifDirectory)
        .and_then(Value::into_ifd_pointer)
    {
        let dir = d.read_directory(ptr)?;
        let mut ex = d.read_directory_tags(&dir);
        p.time = ex
            .get_tag_ascii_string(Tag::Unknown(0x9003))
            .unwrap_or_default();
        p.lens = ex
            .get_tag_ascii_string(Tag::Unknown(0xa434))
            .unwrap_or_default();
        p.iso = ex.get_tag_unsigned(Tag::Unknown(0x8827)).ok();
        if let Ok(digits) = ex.get_tag_ascii_string(Tag::Unknown(0x9291))
            && digits.len() <= 9
            && digits.bytes().all(|b| b.is_ascii_digit())
        {
            p.subsecond = digits;
        }
        if let Ok(Value::SRational(n, den)) = ex.get_tag(Tag::Unknown(0x9204))
            && den != 0
        {
            p.exposure_bias = Some(f64::from(n) / f64::from(den));
        }
        p.auto_white_balance = match ex.get_tag_unsigned::<u16>(Tag::Unknown(0xa403)) {
            Ok(0) => Some(true),
            Ok(1) => Some(false),
            _ => None,
        };
        let mut rat = |tag| match ex.get_tag(Tag::Unknown(tag)).ok()? {
            Value::Rational(n, d) if d != 0 => Some(f64::from(n) / f64::from(d)),
            _ => None,
        };
        p.shutter = rat(0x829a);
        p.aperture = rat(0x829d);
        p.focal = rat(0x920a);
    }
    Ok(p)
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gps {
    pub latitude: f64,
    pub longitude: f64,
    pub altitude_m: Option<f64>,
}
fn gps_dms(v: [f64; 3], limit: f64, reference: &str, pos: &str, neg: &str) -> Option<f64> {
    let sign = if reference == pos {
        1.
    } else if reference == neg {
        -1.
    } else {
        return None;
    };
    if !v.iter().all(|x| x.is_finite() && *x >= 0.) || v[1] >= 60. || v[2] >= 60. {
        return None;
    }
    let val = v[0] + v[1] / 60. + v[2] / 3600.;
    (val <= limit).then_some(val * sign)
}
fn gps_packet(bytes: &[u8]) -> Option<Gps> {
    let s = Tif::new(packet(bytes)?)?;
    let d = s.long(s.tag(s.root()?, 0x8825, 4)?)? as usize;
    let triple = |key| {
        let v = s.tag(d, key, 5)?;
        if v.len() != 24 {
            return None;
        }
        let rational = |i| {
            let n = s.long(v.get(i..)?)?;
            let den = s.long(v.get(i + 4..)?)?;
            (den != 0).then_some(f64::from(n) / f64::from(den))
        };
        Some([rational(0)?, rational(8)?, rational(16)?])
    };
    let latitude = gps_dms(triple(2)?, 90., &s.asc(d, 1), "N", "S")?;
    let longitude = gps_dms(triple(4)?, 180., &s.asc(d, 3), "E", "W")?;
    let altitude = s.rational(d, 6).map(|a| {
        if s.tag(d, 5, 1).and_then(|v| v.first()) == Some(&1) {
            -a
        } else {
            a
        }
    });
    Some(Gps {
        latitude,
        longitude,
        altitude_m: altitude,
    })
}
/// Explicit local-only GPS lookup. Not included in Photo, debug metadata, previews, exports or network requests.
pub fn read_gps(path: &Path) -> Result<Option<Gps>> {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("tiff") || e.eq_ignore_ascii_case("tif"))
    {
        use tiff::{
            decoder::{Decoder, ifd::Value},
            tags::Tag,
        };
        let mut d = Decoder::new(File::open(path)?)?;
        let Ok(ptr) = d
            .get_tag(Tag::GpsDirectory)
            .and_then(Value::into_ifd_pointer)
        else {
            return Ok(None);
        };
        let dir = d.read_directory(ptr)?;
        let mut ex = d.read_directory_tags(&dir);
        let lat_ref = ex.get_tag_ascii_string(Tag::Unknown(1))?;
        let lon_ref = ex.get_tag_ascii_string(Tag::Unknown(3))?;
        let read_triple = |v: Value| -> Option<[f64; 3]> {
            let Value::List(v) = v else { return None };
            let v: Vec<f64> = v
                .into_iter()
                .map(|v| match v {
                    Value::Rational(n, d) if d != 0 => Some(f64::from(n) / f64::from(d)),
                    _ => None,
                })
                .collect::<Option<_>>()?;
            v.try_into().ok()
        };
        let latitude = ex
            .get_tag(Tag::Unknown(2))
            .ok()
            .and_then(read_triple)
            .and_then(|v| gps_dms(v, 90., &lat_ref, "N", "S"));
        let longitude = ex
            .get_tag(Tag::Unknown(4))
            .ok()
            .and_then(read_triple)
            .and_then(|v| gps_dms(v, 180., &lon_ref, "E", "W"));
        let altitude = match ex.get_tag(Tag::Unknown(6)).ok() {
            Some(Value::Rational(n, d)) if d != 0 => Some(f64::from(n) / f64::from(d)),
            _ => None,
        }
        .map(|a| {
            if ex.get_tag_unsigned::<u8>(Tag::Unknown(5)).ok() == Some(1) {
                -a
            } else {
                a
            }
        });
        return Ok(latitude.zip(longitude).map(|(latitude, longitude)| Gps {
            latitude,
            longitude,
            altitude_m: altitude,
        }));
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(2 * 1024 * 1024)
        .read_to_end(&mut bytes)?;
    Ok(gps_packet(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn af_record(version: &[u8; 4], start: usize, center: [u16; 2], le: bool) -> [u8; 80] {
        let mut bytes = [0; 80];
        bytes[..4].copy_from_slice(version);
        bytes[7] = 1;
        for (pair, v) in bytes[start..]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip([5568, 3712, center[0], center[1], 278, 276])
        {
            pair.copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
        }
        bytes
    }

    #[test]
    fn af_uses_the_recorded_frame_before_exif_orientation() {
        let s = Tif { b: &[], le: true };
        let square = [18, 5600, 3728, 3728, 3728, 936, 0];
        let a = af_record(b"0402", 62, [2792, 1868], true);
        let f = af(s, &a, Some([3712; 2]), Some(square)).unwrap();
        assert_eq!(f.frame, [3712; 2]);
        assert_eq!(f.center, [1864, 1868]);
        assert_eq!(f.size, [278, 276]);
        let wide = [9, 5600, 3728, 5600, 3144, 0, 292];
        let a = af_record(b"0402", 62, [2789, 1865], true);
        let f = af(s, &a, Some([5568, 3128]), Some(wide)).unwrap();
        assert_eq!(f.center, [2789, 1573]);
        let point = f.geometry(6, &Default::default()).unwrap().point.unwrap();
        assert!((point[0] - (1. - 1573. / 3128.)).abs() < 1e-6);
        assert!((point[1] - 2789. / 5568.).abs() < 1e-6);
    }

    #[test]
    fn af_rejects_bad_records_and_unconfirmed_or_clipped_crops() {
        let s = Tif { b: &[], le: true };
        let dims = Some([3712; 2]);
        let area = [18, 5600, 3728, 3728, 3728, 936, 0];
        for x in [927, 4640, 65535] {
            let a = af_record(b"0402", 62, [x, 1868], true);
            assert!(af(s, &a, dims, Some(area)).is_none());
        }
        let mut a = af_record(b"0402", 62, [2792, 1868], true);
        assert!(af(s, &a, dims, None).is_none());
        for i in 0..7 {
            let mut bad = area;
            bad[i] += 1;
            assert!(af(s, &a, dims, Some(bad)).is_none());
        }
        for n in 0..74 {
            assert!(af(s, &a[..n], None, None).is_none());
        }
        a[7] = 0;
        assert!(af(s, &a, None, None).is_none());
        assert!(af(s, &af_record(b"0400", 62, [0, 0], true), None, None).is_none());
        assert!(af(s, &af_record(b"0499", 62, [123, 123], true), None, None).is_none());
    }

    #[test]
    fn af_dimensions_and_offsets_respect_the_makernote_byte_order() {
        for (version, start) in [
            (b"0300", 42),
            (b"0301", 42),
            (b"0400", 62),
            (b"0401", 62),
            (b"0402", 62),
        ] {
            for le in [false, true] {
                let s = Tif { b: &[], le };
                let a = af_record(version, start, [1107, 1277], le);
                let f = af(s, &a, Some([5568, 3712]), None).unwrap();
                assert_eq!(f.center, [1107, 1277]);
                assert_eq!(f.size, [278, 276]);
            }
        }
    }

    #[test]
    fn focus_manual_rotation_and_clipping() {
        let f = Focus {
            frame: [1000, 500],
            center: [200, 100],
            size: [80, 80],
        };
        let a = f
            .geometry(
                1,
                &crate::catalog::Edits {
                    turns: 1,
                    ..Default::default()
                },
            )
            .unwrap();
        let q = a.point.unwrap();
        assert!((q[0] - 0.8).abs() < 1e-5 && (q[1] - 0.2).abs() < 1e-5);
        let b = f
            .geometry(
                1,
                &crate::catalog::Edits {
                    crop: [0.22, 0., 0., 0.],
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(b.point.is_none());
        assert_eq!(b.bounds[0], 0.);
        assert!(
            f.geometry(
                1,
                &crate::catalog::Edits {
                    crop: [0.4, 0., 0., 0.],
                    ..Default::default()
                }
            )
            .is_none()
        );
    }
    #[test]
    fn vertical_and_cropped() {
        let f = Focus {
            frame: [1000, 500],
            center: [200, 200],
            size: [100, 100],
        };
        let r = f.rect(8, [0.; 4]).unwrap();
        for (a, b) in r.into_iter().zip([0.3, 0.75, 0.5, 0.85]) {
            assert!((a - b).abs() < 0.00001)
        }
        assert!(f.rect(1, [0.3, 0., 0., 0.]).is_none());
        for i in 1..=8 {
            assert!(f.rect(i, [0.; 4]).is_some())
        }
        assert!(f.rect(99, [0.; 4]).is_none());
    }
    #[test]
    fn standard_gps_is_local_separate_and_validated() {
        use tiff::{
            encoder::{Rational, TiffEncoder, colortype::RGB8},
            tags::Tag,
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("synthetic-gps.tif");
        let mut f = File::create(&path).unwrap();
        let mut t = TiffEncoder::new(&mut f).unwrap();
        let mut gps = t.extra_directory().unwrap();
        gps.write_tag(Tag::Unknown(1), "S").unwrap();
        gps.write_tag(
            Tag::Unknown(2),
            &[
                Rational { n: 12, d: 1 },
                Rational { n: 30, d: 1 },
                Rational { n: 0, d: 1 },
            ][..],
        )
        .unwrap();
        gps.write_tag(Tag::Unknown(3), "E").unwrap();
        gps.write_tag(
            Tag::Unknown(4),
            &[
                Rational { n: 45, d: 1 },
                Rational { n: 15, d: 1 },
                Rational { n: 0, d: 1 },
            ][..],
        )
        .unwrap();
        gps.write_tag(Tag::Unknown(5), 1u8).unwrap();
        gps.write_tag(Tag::Unknown(6), Rational { n: 5, d: 1 })
            .unwrap();
        let off = gps.finish_with_offsets().unwrap().offset;
        let mut page = t.new_image::<RGB8>(2, 2).unwrap();
        page.encoder().write_tag(Tag::GpsDirectory, off).unwrap();
        page.write_data(&[0u8; 12]).unwrap();
        drop(f);
        let gps = read_gps(&path).unwrap().unwrap();
        assert_eq!(
            gps,
            Gps {
                latitude: -12.5,
                longitude: 45.25,
                altitude_m: Some(-5.)
            }
        );
        assert!(gps_dms([90., 1., 0.], 90., "N", "N", "S").is_none());
        assert!(gps_dms([1., 60., 0.], 90., "N", "N", "S").is_none());
        let bytes = std::fs::read(&path).unwrap();
        let mut jpeg = vec![255, 216, 255, 225];
        jpeg.extend(((bytes.len() + 8) as u16).to_be_bytes());
        jpeg.extend(b"Exif\0\0");
        jpeg.extend(bytes);
        jpeg.extend([255, 217]);
        assert_eq!(gps_packet(&jpeg), Some(gps));
    }
    #[test]
    fn subsecond_original_preserves_leading_zero_and_ignores_non_digits() {
        let mut bytes = *b"II\x2a\0\x08\0\0\0\x01\0\x69\x87\x04\0\x01\0\0\0\x1a\0\0\0\0\0\0\0\x01\0\x91\x92\x02\0\x03\0\0\x0004\0\0";
        assert_eq!(parse(&bytes).unwrap().subsecond, "04");
        bytes[36] = b'x';
        assert!(parse(&bytes).unwrap().subsecond.is_empty());
    }
    #[test]
    fn signed_exposure_bias_and_zero_denominators() {
        let mut bytes = *b"II\x2a\0\x08\0\0\0\x01\0\x69\x87\x04\0\x01\0\0\0\x1a\0\0\0\0\0\0\0\x01\0\x04\x92\x0a\0\x01\0\0\0\x2c\0\0\0\0\0\0\0\xfd\xff\xff\xff\x06\0\0\0";
        assert_eq!(parse(&bytes).unwrap().exposure_bias, Some(-0.5));
        bytes[48] = 0;
        assert!(parse(&bytes).unwrap().exposure_bias.is_none());
        assert!(parse(&bytes[..51]).unwrap().exposure_bias.is_none());
    }
    #[test]
    fn picture_control_versions_use_distinct_text_offsets_and_steps() {
        let mut legacy = [0; 58];
        legacy[..12].copy_from_slice(b"0100STANDARD");
        legacy[24..32].copy_from_slice(b"STANDARD");
        legacy[51..55].copy_from_slice(&[126, 129, 128, 255]);
        let pc = picture_control(&legacy).unwrap();
        assert_eq!(pc.name, "STANDARD");
        assert_eq!(pc.base, "STANDARD");
        assert_eq!(pc.contrast, Some(-2.));
        assert_eq!(pc.brightness, Some(1.));
        assert_eq!(pc.saturation, Some(0.));
        assert_eq!(pc.hue, None);
        legacy[1] = b'2';
        assert!(picture_control(&legacy).is_none());
        for version in [b"03020302", b"03100310"] {
            let mut current = [0; 108];
            current[..8].copy_from_slice(version);
            current[8..12].copy_from_slice(b"AUTO");
            current[28..32].copy_from_slice(b"AUTO");
            current[63] = 126;
            let pc = picture_control(&current).unwrap();
            assert_eq!(pc.name, "AUTO");
            assert_eq!(pc.contrast, Some(-0.5));
            assert!(pc.brightness.is_none());
        }
    }
    #[test]
    fn portrait_requires_known_tag_version_and_explicit_settings() {
        let mut b = [0u8; 108];
        b[..8].copy_from_slice(b"03000300");
        b[8..16].copy_from_slice(b"PORTRAIT");
        b[28..36].copy_from_slice(b"PORTRAIT");
        b[63] = 116;
        b[65] = 128;
        b[67] = 124;
        b[69] = 128;
        let pc = picture_control(&b).unwrap();
        assert!(pc.low_contrast_portrait());
        for (i, x) in [
            (8, b'X'),
            (28, b'X'),
            (63, 128),
            (65, 129),
            (67, 255),
            (69, 0),
        ] {
            let mut alt = b;
            alt[i] = x;
            assert!(!picture_control(&alt).unwrap().low_contrast_portrait());
        }
        assert!(picture_control(&b[..69]).is_none());
        for (i, x) in [(1, b'4'), (8, 255), (20, b'X')] {
            let mut alt = b;
            alt[i] = x;
            assert!(picture_control(&alt).is_none());
        }
    }
    #[test]
    fn nikon_maker_note_uses_its_own_endianness_without_autofocus() {
        let mut bytes = *b"Nikon\0\x02\x11\0\0MM\0\x2a\0\0\0\x08\0\x02\0\x4f\0\x03\0\0\0\x01\x10\x90\0\0\0\x0b\0\x08\0\0\0\x02\xff\xff\0\x02\0\0\0\0";
        let mut p = Photo::default();
        let note = nikon_ifd(&bytes).unwrap();
        shooting(&mut p, note, note.root().unwrap());
        assert_eq!(p.nikon.auto_kelvin, Some(4240));
        assert_eq!(p.nikon.fine_tune, Some([-1., 2.]));
        assert!(p.focus.is_none());
        bytes[28] = 0;
        bytes[29] = 0;
        let note = nikon_ifd(&bytes).unwrap();
        shooting(&mut p, note, note.root().unwrap());
        assert!(p.nikon.auto_kelvin.is_none());
    }
    #[test]
    fn truncated_and_unknown() {
        for n in 0..70 {
            assert!(nikon_ifd(&vec![0; n]).is_none());
            assert!(parse(&vec![255; n]).is_none());
        }
        assert!(packet(&[255, 216, 255, 225, 0, 1]).is_none());
    }
}
