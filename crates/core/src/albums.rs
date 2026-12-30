//! Independent virtual albums; no photo files are moved, deleted or rewritten.
use crate::Result;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct Album {
    pub name: String,
    pub files: Vec<PathBuf>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Book {
    pub version: u32,
    pub albums: Vec<Album>,
}
impl Default for Book {
    fn default() -> Self {
        Self {
            version: 1,
            albums: vec![],
        }
    }
}
impl Book {
    fn validate(&self) -> Result<()> {
        if self.version != 1 || self.albums.len() > 2000 {
            return Err("invalid album library".into());
        }
        let mut names = std::collections::HashSet::new();
        for a in &self.albums {
            if a.name.trim().is_empty()
                || a.name.len() > 200
                || !names.insert(a.name.to_lowercase())
                || a.files.len() > 100000
            {
                return Err("invalid album name or size".into());
            }
        }
        Ok(())
    }
    pub fn create(&mut self, name: &str) -> Result<()> {
        if name.trim().is_empty()
            || name.len() > 200
            || self
                .albums
                .iter()
                .any(|a| a.name.eq_ignore_ascii_case(name))
        {
            return Err("album name is empty or already exists".into());
        }
        self.albums.push(Album {
            name: name.to_owned(),
            files: vec![],
        });
        Ok(())
    }
    pub fn add(&mut self, name: &str, files: &[PathBuf]) -> Result<usize> {
        let a = self
            .albums
            .iter_mut()
            .find(|a| a.name == name)
            .ok_or("album not found")?;
        let mut n = 0;
        for p in files {
            if !a.files.contains(p) {
                a.files.push(p.clone());
                n += 1;
            }
        }
        Ok(n)
    }
    pub fn remove(&mut self, name: &str, paths: &[PathBuf]) -> Result<usize> {
        let a = self
            .albums
            .iter_mut()
            .find(|a| a.name == name)
            .ok_or("album not found")?;
        let old = a.files.len();
        a.files.retain(|p| !paths.contains(p));
        Ok(old - a.files.len())
    }
    /// Preserve the source's position unless the destination already occurs
    /// in this album (for example, a previously offline entry).
    pub fn relocate(&mut self, source: &Path, target: &Path) -> bool {
        if source == target {
            return false;
        }
        let mut changed = false;
        for album in &mut self.albums {
            let mut present = album.files.iter().any(|p| p == target);
            album.files.retain_mut(|p| {
                if p != source {
                    return true;
                }
                changed = true;
                if present {
                    return false;
                }
                *p = target.to_owned();
                present = true;
                true
            });
        }
        changed
    }
    pub fn delete(&mut self, name: &str) {
        self.albums.retain(|a| a.name != name);
    }
}
pub fn load(path: &Path) -> Result<Book> {
    let f = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Book::default()),
        Err(e) => return Err(e.into()),
    };
    let mut s = String::new();
    f.take(16 * 1024 * 1024 + 1).read_to_string(&mut s)?;
    if s.len() > 16 * 1024 * 1024 {
        return Err("album index exceeds limit".into());
    }
    let b: Book = toml::from_str(&s)?;
    b.validate()?;
    Ok(b)
}
pub fn save(path: &Path, book: &Book) -> Result<()> {
    book.validate()?;
    let dir = path.parent().ok_or("album directory missing")?;
    fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    lock.try_lock().map_err(|_| "album library busy")?;
    if path.exists() {
        load(path)?;
    }
    let s = toml::to_string_pretty(book)?;
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    f.write_all(s.as_bytes())?;
    f.as_file().sync_all()?;
    if path.exists() {
        f.persist(path)?;
    } else {
        f.persist_noclobber(path)?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relocation_updates_all_albums_without_duplicating_offline_targets() -> Result<()> {
        let mut book = Book::default();
        let old = PathBuf::from("A/photo.NEF");
        let new = PathBuf::from("B/photo.NEF");
        let other = PathBuf::from("A/photo.JPG");
        for name in ["one", "two"] {
            book.create(name)?;
            book.add(name, &[old.clone(), other.clone()])?;
        }
        book.add("two", std::slice::from_ref(&new))?;
        assert!(book.relocate(&old, &new));
        assert_eq!(book.albums[0].files, [new.clone(), other.clone()]);
        assert!(!book.relocate(&old, &new));
        assert_eq!(book.albums[1].files, [other, new]);
        Ok(())
    }
    #[test]
    fn virtual_membership_without_mutation() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.jpg");
        fs::write(&f, b"source").unwrap();
        let p = d.path().join("albums.toml");
        let mut b = load(&p).unwrap();
        b.create("相册").unwrap();
        assert_eq!(b.add("相册", std::slice::from_ref(&f)).unwrap(), 1);
        assert_eq!(b.add("相册", std::slice::from_ref(&f)).unwrap(), 0);
        save(&p, &b).unwrap();
        assert_eq!(load(&p).unwrap(), b);
        b.remove("相册", std::slice::from_ref(&f)).unwrap();
        b.delete("相册");
        save(&p, &b).unwrap();
        assert_eq!(fs::read(f).unwrap(), b"source");
    }
}
