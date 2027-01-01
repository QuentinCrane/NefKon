//! Local independent settings. Favorites and UI scale save on change, other settings only on request; no Nikon preference files touched.
use crate::Result;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum AdjustmentLayout {
    #[default]
    Workshop,
    Lightroom,
}

/// Overall workspace appearance, independent of the adjustment panel layout.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceAppearance {
    #[default]
    Studio,
    Reference,
    Classic,
}

// Cocoa already uses logical points on Retina displays. A further 125%
// default enlarged only the custom workspace, not the native toolbar.
#[cfg(target_os = "macos")]
pub const DEFAULT_UI_SCALE: u16 = 100;
#[cfg(not(target_os = "macos"))]
pub const DEFAULT_UI_SCALE: u16 = 125;
pub const MIN_UI_SCALE: u16 = 80;
pub const MAX_UI_SCALE: u16 = 175;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CommandIcon {
    Import,
    Export,
    Print,
    Slides,
    External,
    Video,
    PixelShift,
    PictureControl,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MonitorRole {
    Inspector,
    Browser,
    Compare,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct MonitorPanel {
    pub role: MonitorRole,
    pub rect: [i32; 4],
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    pub version: u32,
    pub ui_scale_percent: u16,
    pub reduced_motion: bool,
    pub workspace_appearance: WorkspaceAppearance,
    pub show_navigation: bool,
    pub show_toolbar: bool,
    pub toolbar_icons_only: bool,
    pub hidden_commands: Vec<CommandIcon>,
    pub show_navigator: bool,
    pub show_favorites: bool,
    pub show_albums: bool,
    pub show_inspector: bool,
    pub show_strip: bool,
    pub strip_vertical: bool,
    pub show_focus: bool,
    pub show_overlay: bool,
    pub show_grid: bool,
    pub histogram_open: bool,
    pub tool_order: Vec<String>,
    pub adjustment_layout: AdjustmentLayout,
    pub thumb_size: f32,
    pub automatic_engine: bool,
    pub camera_matched_engine: bool,
    pub favorites: Vec<PathBuf>,
    pub monitor_panels: Vec<MonitorPanel>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            version: 1,
            ui_scale_percent: DEFAULT_UI_SCALE,
            reduced_motion: false,
            workspace_appearance: WorkspaceAppearance::Studio,
            show_navigation: true,
            show_toolbar: true,
            toolbar_icons_only: false,
            hidden_commands: Vec::new(),
            show_navigator: true,
            show_favorites: true,
            show_albums: true,
            show_inspector: true,
            show_strip: true,
            strip_vertical: false,
            show_focus: false,
            show_overlay: false,
            show_grid: false,
            histogram_open: true,
            tool_order: Vec::new(),
            adjustment_layout: AdjustmentLayout::Workshop,
            thumb_size: 168.,
            automatic_engine: false,
            camera_matched_engine: cfg!(windows),
            favorites: vec![],
            monitor_panels: Vec::new(),
        }
    }
}
impl Preferences {
    fn validate(&self) -> Result<()> {
        if self.version != 1
            || !(MIN_UI_SCALE..=MAX_UI_SCALE).contains(&self.ui_scale_percent)
            || !(90.0..=250.).contains(&self.thumb_size)
            || self.favorites.len() > 1000
            || self.monitor_panels.len() > 3
            || self.monitor_panels.iter().any(|p| {
                p.rect[2] < 100
                    || p.rect[3] < 100
                    || p.rect[2] > 20000
                    || p.rect[3] > 20000
                    || p.rect[0].unsigned_abs() > 100000
                    || p.rect[1].unsigned_abs() > 100000
            })
        {
            return Err("unsupported independent preferences".into());
        }
        Ok(())
    }
}
pub fn default_path() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    let root = std::env::home_dir().map(|p| p.join("Library/Application Support"));
    #[cfg(not(target_os = "macos"))]
    let root = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from);
    root.map(|p| p.join("NefKon").join("preferences.toml"))
}
fn read_snapshot(path: &Path) -> Result<Option<Vec<u8>>> {
    let f = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut data = Vec::new();
    f.take(256 * 1024 + 1).read_to_end(&mut data)?;
    if data.len() > 256 * 1024 {
        return Err("preference file too large".into());
    }
    Ok(Some(data))
}

fn decode_snapshot(data: Option<&[u8]>) -> Result<Preferences> {
    let Some(data) = data else {
        return Ok(Preferences::default());
    };
    let p: Preferences = toml::from_str(std::str::from_utf8(data)?)?;
    p.validate()?;
    Ok(p)
}

pub fn load(path: &Path) -> Result<Preferences> {
    decode_snapshot(read_snapshot(path)?.as_deref())
}
pub fn save(path: &Path, p: &Preferences) -> Result<()> {
    write_preferences(path, |_| p.clone()).map(|_| ())
}

pub fn update_tool_order(path: &Path, order: Vec<String>) -> Result<()> {
    write_preferences(path, |mut current| {
        current.tool_order = order;
        current
    })
    .map(|_| ())
}

pub fn update_adjustment_layout(path: &Path, layout: AdjustmentLayout) -> Result<()> {
    write_preferences(path, |mut current| {
        current.adjustment_layout = layout;
        current
    })
    .map(|_| ())
}

pub fn update_monitors(path: &Path, panels: Vec<MonitorPanel>) -> Result<()> {
    write_preferences(path, |mut p| {
        p.monitor_panels = panels;
        p
    })
    .map(|_| ())
}

/// Save only toolbar presentation; preserve unrelated settings on disk.
pub fn update_toolbar(path: &Path, shown: bool, icons_only: bool) -> Result<()> {
    write_preferences(path, |mut p| {
        p.show_toolbar = shown;
        p.toolbar_icons_only = icons_only;
        p
    })
    .map(|_| ())
}

/// Change just the interface size, including when another window saved a new layout.
pub fn update_ui_scale(path: &Path, percent: u16) -> Result<()> {
    write_preferences(path, |mut current| {
        current.ui_scale_percent = percent;
        current
    })
    .map(|_| ())
}

/// Persist the selected workspace appearance independently of photo tools.
pub fn update_workspace_appearance(path: &Path, appearance: WorkspaceAppearance) -> Result<()> {
    write_preferences(path, |mut current| {
        current.workspace_appearance = appearance;
        current
    })
    .map(|_| ())
}

/// Accessibility setting is saved immediately without rewriting unrelated options.
pub fn update_reduced_motion(path: &Path, reduced: bool) -> Result<()> {
    write_preferences(path, |mut current| {
        current.reduced_motion = reduced;
        current
    })
    .map(|_| ())
}

/// Reset interface/default options as a single locked write. Keep the user's
/// collections and saved monitor placement; they are not display defaults.
pub fn reset_options(path: &Path) -> Result<Preferences> {
    write_preferences(path, |current| Preferences {
        favorites: current.favorites,
        monitor_panels: current.monitor_panels,
        ..Default::default()
    })
}

/// Persist just the selected render mode while preserving unrelated preferences.
pub fn update_engine(path: &Path, automatic: bool, camera_matched: bool) -> Result<()> {
    write_preferences(path, |mut p| {
        p.automatic_engine = automatic;
        p.camera_matched_engine = camera_matched;
        p
    })
    .map(|_| ())
}
/// Preserve live settings changed by other windows.
pub fn save_options(path: &Path, options: Preferences) -> Result<Vec<PathBuf>> {
    save_options_with_engine(path, options, true)
}

/// A strictly selected session provider is not a startup preference. Preserve
/// the actual saved engine within the same locked write, even if another
/// instance changed it after this window opened.
pub fn save_options_with_engine(
    path: &Path,
    mut options: Preferences,
    save_engine: bool,
) -> Result<Vec<PathBuf>> {
    let saved = write_preferences(path, |current| {
        if !save_engine {
            options.automatic_engine = current.automatic_engine;
            options.camera_matched_engine = current.camera_matched_engine;
        }
        options.tool_order = current.tool_order;
        options.adjustment_layout = current.adjustment_layout;
        options.workspace_appearance = current.workspace_appearance;
        options.favorites = current.favorites;
        options.ui_scale_percent = current.ui_scale_percent;
        options.monitor_panels = current.monitor_panels;
        options
    })?;
    Ok(saved.favorites)
}

/// Only change the requested folder, retaining other options and concurrent additions.
pub fn update_favorite(path: &Path, folder: &Path, add: bool) -> Result<Vec<PathBuf>> {
    let saved = write_preferences(path, |mut data| {
        if !add {
            data.favorites.retain(|p| p != folder);
        } else if !data.favorites.iter().any(|p| p == folder) {
            data.favorites.push(folder.to_owned());
        }
        data
    })?;
    Ok(saved.favorites)
}

fn write_preferences(
    path: &Path,
    update: impl FnOnce(Preferences) -> Preferences,
) -> Result<Preferences> {
    let dir = path.parent().ok_or("missing preference folder")?;
    fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    lock.try_lock().map_err(|_| "preferences busy")?;
    let original = read_snapshot(path)?;
    let p = update(decode_snapshot(original.as_deref())?);
    p.validate()?;
    let data = toml::to_string_pretty(&p)?;
    if data.len() > 256 * 1024 {
        return Err("preference file too large".into());
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(data.as_bytes())?;
    tmp.as_file().sync_all()?;
    crate::atomic_save::publish(tmp, path, original.is_some(), || {
        if read_snapshot(path)? != original {
            return Err("设置已被其他程序修改，请重新打开设置".into());
        }
        Ok(())
    })?;
    Ok(p)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn appearance_defaults_to_studio_and_persists_separately_from_adjustments() -> Result<()> {
        let d = tempfile::tempdir()?;
        let path = d.path().join("preferences.toml");
        fs::write(
            &path,
            "version = 1
",
        )?;
        assert_eq!(
            load(&path)?.workspace_appearance,
            WorkspaceAppearance::Studio
        );
        update_workspace_appearance(&path, WorkspaceAppearance::Classic)?;
        update_adjustment_layout(&path, AdjustmentLayout::Lightroom)?;
        save_options(&path, Preferences::default())?;
        let p = load(&path)?;
        assert_eq!(p.workspace_appearance, WorkspaceAppearance::Classic);
        assert_eq!(p.adjustment_layout, AdjustmentLayout::Lightroom);
        update_workspace_appearance(&path, WorkspaceAppearance::Reference)?;
        assert_eq!(
            load(&path)?.workspace_appearance,
            WorkspaceAppearance::Reference
        );
        assert_eq!(
            reset_options(&path)?.workspace_appearance,
            WorkspaceAppearance::Studio
        );
        Ok(())
    }

    #[test]
    fn motion_and_default_reset_are_persistent_without_erasing_collections() -> Result<()> {
        let d = tempfile::tempdir()?;
        let path = d.path().join("preferences.toml");
        fs::write(
            &path,
            "version = 1
ui_scale_percent = 150
",
        )?;
        assert!(!load(&path)?.reduced_motion);
        update_reduced_motion(&path, true)?;
        update_favorite(&path, d.path(), true)?;
        update_tool_order(&path, vec!["Detail".into()])?;
        update_adjustment_layout(&path, AdjustmentLayout::Lightroom)?;
        let monitors = vec![MonitorPanel {
            role: MonitorRole::Inspector,
            rect: [0, 0, 300, 400],
        }];
        update_monitors(&path, monitors.clone())?;
        let mut options = load(&path)?;
        options.show_strip = false;
        save_options(&path, options)?;
        assert!(load(&path)?.reduced_motion);
        let reset = reset_options(&path)?;
        assert!(!reset.reduced_motion && reset.show_strip);
        assert_eq!(reset.ui_scale_percent, DEFAULT_UI_SCALE);
        assert_eq!(reset.adjustment_layout, AdjustmentLayout::Workshop);
        assert!(reset.tool_order.is_empty());
        assert_eq!(reset.favorites, [d.path().to_owned()]);
        assert_eq!(reset.monitor_panels, monitors);
        assert_eq!(load(&path)?, reset);
        Ok(())
    }

    #[test]
    fn session_engine_option_save_preserves_latest_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.toml");
        let stale = Preferences {
            show_strip: false,
            ..Default::default()
        };
        for (automatic, matched) in [(true, false), (false, true), (false, false)] {
            update_engine(&path, automatic, matched).unwrap();
            save_options_with_engine(&path, stale.clone(), false).unwrap();
            let saved = load(&path).unwrap();
            assert_eq!(
                (saved.automatic_engine, saved.camera_matched_engine),
                (automatic, matched)
            );
            assert!(!saved.show_strip);
        }
        save_options_with_engine(
            &path,
            Preferences {
                automatic_engine: true,
                camera_matched_engine: false,
                ..Default::default()
            },
            true,
        )
        .unwrap();
        assert!(load(&path).unwrap().automatic_engine);
    }

    #[test]
    fn monitor_layout_roundtrip_survives_other_option_saves() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.toml");
        let panels = vec![
            MonitorPanel {
                role: MonitorRole::Inspector,
                rect: [-865, 564, 522, 681],
            },
            MonitorPanel {
                role: MonitorRole::Browser,
                rect: [3546, 943, 1757, 1356],
            },
        ];
        update_monitors(&path, panels.clone()).unwrap();
        assert_eq!(load(&path).unwrap().monitor_panels, panels);
        save_options(&path, Preferences::default()).unwrap();
        assert_eq!(load(&path).unwrap().monitor_panels, panels);
    }
    #[test]
    fn panel_layout_upgrades_old_settings_and_survives_other_saves() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("preferences.toml");
        fs::write(&path, "version = 1\nui_scale_percent = 150").unwrap();
        assert_eq!(
            load(&path).unwrap().adjustment_layout,
            AdjustmentLayout::Workshop
        );
        update_tool_order(&path, vec!["Detail".into(), "Basic".into()]).unwrap();
        update_adjustment_layout(&path, AdjustmentLayout::Lightroom).unwrap();
        save_options(&path, Preferences::default()).unwrap();
        let restored = load(&path).unwrap();
        assert_eq!(restored.adjustment_layout, AdjustmentLayout::Lightroom);
        assert_eq!(restored.tool_order, ["Detail", "Basic"]);
        assert_eq!(restored.ui_scale_percent, 150);
    }
    #[test]
    fn previous_settings_keep_toolbar_visible_until_explicitly_hidden() {
        let old: Preferences = toml::from_str("version = 1\nshow_focus = false").unwrap();
        assert_eq!(old.ui_scale_percent, DEFAULT_UI_SCALE);
        assert!(old.show_toolbar && old.hidden_commands.is_empty());
        assert!(old.show_navigator && old.show_favorites && old.show_albums);
        assert!(!old.show_focus);
        let hidden = Preferences {
            show_toolbar: false,
            hidden_commands: vec![CommandIcon::Import, CommandIcon::PictureControl],
            show_albums: false,
            ..old
        };
        let encoded = toml::to_string(&hidden).unwrap();
        assert_eq!(toml::from_str::<Preferences>(&encoded).unwrap(), hidden);
    }
    #[test]
    fn scale_changes_are_isolated_and_reject_corrupt_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.toml");
        let mut stale = Preferences::default();
        update_favorite(&path, dir.path(), true).unwrap();
        update_ui_scale(&path, 150).unwrap();
        stale.show_strip = false;
        save_options(&path, stale).unwrap();
        let saved = load(&path).unwrap();
        assert_eq!(saved.ui_scale_percent, 150);
        assert!(!saved.show_strip);
        assert_eq!(saved.favorites, [dir.path()]);
        for invalid in [0, 79, 176, u16::MAX] {
            assert!(update_ui_scale(&path, invalid).is_err());
            assert_eq!(load(&path).unwrap(), saved);
        }
        fs::write(&path, "version = 1\nui_scale_percent = 0").unwrap();
        assert!(update_ui_scale(&path, 100).is_err());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "version = 1\nui_scale_percent = 0"
        );
    }
    #[test]
    fn favorites_and_layout_save_independently() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.toml");
        let a = dir.path().join("甲");
        let b = dir.path().join("乙");
        let mut options = load(&path).unwrap();
        options.show_toolbar = false;
        for folder in [&a, &a, &b] {
            update_favorite(&path, folder, true).unwrap();
        }
        let from_disk = load(&path).unwrap();
        assert_eq!(from_disk.favorites, [a.clone(), b.clone()]);
        assert!(from_disk.show_toolbar && !from_disk.show_focus);
        save_options(&path, options).unwrap();
        update_favorite(&path, &a, false).unwrap();
        let final_options = load(&path).unwrap();
        assert_eq!(final_options.favorites, std::slice::from_ref(&b));
        assert!(!final_options.show_toolbar);
        fs::write(&path, "version = 999").unwrap();
        assert!(update_favorite(&path, &b, false).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "version = 999");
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
