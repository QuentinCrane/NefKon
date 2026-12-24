//! Local independent settings. Explicit saves only; no Nikon preference files touched.
use crate::Result;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    pub version: u32,
    pub show_navigation: bool,
    pub show_toolbar: bool,
    pub show_inspector: bool,
    pub show_strip: bool,
    pub strip_vertical: bool,
    pub show_focus: bool,
    pub show_overlay: bool,
    pub show_grid: bool,
    pub histogram_open: bool,
    pub thumb_size: f32,
    pub automatic_engine: bool,
    pub favorites: Vec<PathBuf>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            version: 1,
            show_navigation: true,
            show_toolbar: true,
            show_inspector: true,
            show_strip: true,
            strip_vertical: true,
            show_focus: true,
            show_overlay: true,
            show_grid: false,
            histogram_open: false,
            thumb_size: 170.,
            automatic_engine: false,
            favorites: vec![],
        }
    }
}
impl Preferences {
    fn validate(&self) -> Result<()> {
        if self.version != 1
            || !(90.0..=250.).contains(&self.thumb_size)
            || self.favorites.len() > 1000
        {
            return Err("unsupported independent preferences".into());
        }
        Ok(())
    }
}
pub fn default_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)
        .map(|p| p.join("NefKon").join("preferences.toml"))
}
pub fn load(path: &Path) -> Result<Preferences> {
    let f = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Preferences::default()),
        Err(e) => return Err(e.into()),
    };
    let mut data = String::new();
    f.take(256 * 1024 + 1).read_to_string(&mut data)?;
    if data.len() > 256 * 1024 {
        return Err("preference file too large".into());
    }
    let p: Preferences = toml::from_str(&data)?;
    p.validate()?;
    Ok(p)
}
pub fn save(path: &Path, p: &Preferences) -> Result<()> {
    p.validate()?;
    let dir = path.parent().ok_or("missing preference folder")?;
    fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    lock.try_lock().map_err(|_| "preferences busy")?;
    if path.exists() {
        load(path)?;
    } // refuse unsupported existing preferences
    let data = toml::to_string_pretty(p)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(data.as_bytes())?;
    tmp.as_file().sync_all()?;
    if path.exists() {
        tmp.persist(path)?;
    } else {
        tmp.persist_noclobber(path)?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn previous_settings_keep_toolbar_visible_until_explicitly_hidden() {
        let old: Preferences = toml::from_str("version = 1\nshow_focus = false").unwrap();
        assert!(old.show_toolbar);
        assert!(!old.show_focus);
        let hidden = Preferences {
            show_toolbar: false,
            ..old
        };
        let encoded = toml::to_string(&hidden).unwrap();
        assert_eq!(toml::from_str::<Preferences>(&encoded).unwrap(), hidden);
    }
    #[test]
    fn preferences_restart_and_invalid_preserved() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("p.toml");
        assert_eq!(load(&f).unwrap(), Preferences::default());
        assert!(!f.exists());
        let p = Preferences {
            show_focus: false,
            favorites: vec![PathBuf::from("D:/测试")],
            ..Default::default()
        };
        save(&f, &p).unwrap();
        assert_eq!(load(&f).unwrap(), p);
        fs::write(&f, "version = 7").unwrap();
        assert!(save(&f, &p).is_err());
        assert_eq!(fs::read_to_string(f).unwrap(), "version = 7");
    }
}
