//! Bounded, local ISO base media/QuickTime metadata reader. No decoding or video editing.
use crate::Result;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};
#[derive(Debug, Clone, PartialEq)]
pub struct VideoInfo {
    pub duration_seconds: Option<f64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub size_bytes: u64,
}
#[derive(Clone, Copy)]
struct Atom {
    kind: [u8; 4],
    start: u64,
    end: u64,
}
fn boxes(f: &mut File, start: u64, end: u64) -> Result<Vec<Atom>> {
    let mut at = start;
    let mut out = Vec::new();
    while at < end {
        if end - at < 8 || out.len() >= 8192 {
            return Err("invalid or excessive media atoms".into());
        }
        f.seek(SeekFrom::Start(at))?;
        let mut h = [0u8; 8];
        f.read_exact(&mut h)?;
        let mut size = u64::from(u32::from_be_bytes(h[..4].try_into()?));
        let mut header = 8;
        let kind = h[4..8].try_into()?;
        if size == 1 {
            let mut x = [0; 8];
            f.read_exact(&mut x)?;
            size = u64::from_be_bytes(x);
            header = 16;
        }
        if size == 0 {
            size = end - at
        }
        let next = at
            .checked_add(size)
            .filter(|n| *n <= end)
            .ok_or("media atom outside file")?;
        if size < header {
            return Err("invalid media atom size".into());
        }
        out.push(Atom {
            kind,
            start: at + header,
            end: next,
        });
        at = next;
    }
    Ok(out)
}
fn head(f: &mut File, a: Atom, n: usize) -> Result<Vec<u8>> {
    let mut v = vec![0; usize::try_from((a.end - a.start).min(n as u64))?];
    f.seek(SeekFrom::Start(a.start))?;
    f.read_exact(&mut v)?;
    Ok(v)
}
fn u32be(v: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(v.get(at..at + 4)?.try_into().ok()?))
}
fn u64be(v: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(v.get(at..at + 8)?.try_into().ok()?))
}
fn duration(v: &[u8]) -> Option<f64> {
    let (scale, time) = match *v.first()? {
        0 => (u32be(v, 12)?, u64::from(u32be(v, 16)?)),
        1 => (u32be(v, 20)?, u64be(v, 24)?),
        _ => return None,
    };
    (scale != 0 && time != u64::MAX && !(v[0] == 0 && time == u64::from(u32::MAX)))
        .then_some(time as f64 / f64::from(scale))
}
fn dims(v: &[u8]) -> Option<(u32, u32)> {
    let at = match *v.first()? {
        0 => 76,
        1 => 88,
        _ => return None,
    };
    let w = u32be(v, at)? >> 16;
    let h = u32be(v, at + 4)? >> 16;
    (w > 0 && h > 0).then_some((w, h))
}
pub fn read(path: &Path) -> Result<VideoInfo> {
    if !path.extension().is_some_and(|e| {
        e.eq_ignore_ascii_case("mp4")
            || e.eq_ignore_ascii_case("mov")
            || e.eq_ignore_ascii_case("m4v")
    }) {
        return Err("only MP4/MOV/M4V is supported".into());
    }
    let mut f = File::open(path)?;
    let size = f.metadata()?.len();
    let top = boxes(&mut f, 0, size)?;
    let moov = top
        .into_iter()
        .find(|a| &a.kind == b"moov")
        .ok_or("no movie metadata atom")?;
    let children = boxes(&mut f, moov.start, moov.end)?;
    let mut info = VideoInfo {
        duration_seconds: None,
        width: None,
        height: None,
        size_bytes: size,
    };
    for a in children {
        if &a.kind == b"mvhd" {
            info.duration_seconds = duration(&head(&mut f, a, 32)?);
        }
        if &a.kind != b"trak" || info.width.is_some() {
            continue;
        }
        let tracks = boxes(&mut f, a.start, a.end)?;
        let Some(mdia) = tracks.iter().find(|a| &a.kind == b"mdia") else {
            continue;
        };
        let handler = boxes(&mut f, mdia.start, mdia.end)?
            .into_iter()
            .find(|a| &a.kind == b"hdlr");
        if let Some(h) = handler
            && head(&mut f, h, 12)?.get(8..12) == Some(b"vide")
            && let Some(tkhd) = tracks.iter().find(|a| &a.kind == b"tkhd")
            && let Some((w, h)) = dims(&head(&mut f, *tkhd, 100)?)
        {
            info.width = Some(w);
            info.height = Some(h);
        }
    }
    Ok(info)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn atom(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend(((data.len() + 8) as u32).to_be_bytes());
        b.extend(kind);
        b.extend(data);
        b
    }
    #[test]
    fn reads_standard_movie_atoms_and_rejects_truncation() {
        let mut mvhd = [0; 20];
        mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
        mvhd[16..20].copy_from_slice(&3500u32.to_be_bytes());
        let mut tkhd = [0; 84];
        tkhd[76..80].copy_from_slice(&(1920u32 << 16).to_be_bytes());
        tkhd[80..84].copy_from_slice(&(1080u32 << 16).to_be_bytes());
        let mut hdlr = [0; 12];
        hdlr[8..12].copy_from_slice(b"vide");
        let trak = [atom(b"tkhd", &tkhd), atom(b"mdia", &atom(b"hdlr", &hdlr))].concat();
        let file = [
            atom(b"ftyp", b"isom"),
            atom(
                b"moov",
                &[atom(b"mvhd", &mvhd), atom(b"trak", &trak)].concat(),
            ),
        ]
        .concat();
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("test.mp4");
        std::fs::write(&p, &file).unwrap();
        let info = read(&p).unwrap();
        assert_eq!(info.duration_seconds, Some(3.5));
        assert_eq!((info.width, info.height), (Some(1920), Some(1080)));
        std::fs::write(&p, &file[..file.len() - 4]).unwrap();
        assert!(read(&p).is_err());
    }
}
