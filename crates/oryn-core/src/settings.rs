use crate::json_store;
use crate::shown::{Shown, SidebarSection, ToolbarButton};
use crate::spring::Delay;
use crate::ui::arrange::FoldersOnTop;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub const TEXT_SIZES: [u16; 3] = [12, 14, 16];
pub const DEFAULT_TEXT_SIZE: u16 = 14;

pub fn step_text_size(current: u16, steps: i32) -> u16 {
    let at = TEXT_SIZES
        .iter()
        .position(|&s| s >= current)
        .unwrap_or(TEXT_SIZES.len() - 1) as i32;
    TEXT_SIZES[(at + steps).clamp(0, TEXT_SIZES.len() as i32 - 1) as usize]
}

fn text_size_of_scale(percent: u64) -> u16 {
    match percent {
        80..=90 => 12,
        125..=150 => 16,
        _ => DEFAULT_TEXT_SIZE,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    Light,
    #[default]
    Dark,
    System,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RowHeight {
    Compact,
    #[default]
    Normal,
    Roomy,
}

impl RowHeight {
    pub fn pixels(self) -> f32 {
        match self {
            Self::Compact => 24.0,
            Self::Normal => 30.0,
            Self::Roomy => 38.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowPlace {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
    pub display: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub tray: usize,
    pub view: String,
    pub show_hidden: bool,
    pub confirm_delete: bool,
    pub use_trash: bool,
    pub verify_copies: bool,
    pub speed_limit: u32,
    pub start_on_home: bool,
    pub auto_folder_sizes: bool,
    pub spring_loading: bool,
    pub spring_delay: Delay,
    pub dual: bool,
    pub sidebar: bool,
    pub folders_on_top: FoldersOnTop,
    pub check_updates: bool,
    pub left: Option<String>,
    pub right: Option<String>,
    pub collapsed: Vec<String>,
    pub editor: String,
    pub open_with: Vec<String>,
    pub text_size: u16,
    pub theme: ThemeChoice,
    pub row_height: RowHeight,
    pub type_chips: bool,
    pub show_dimensions: bool,
    pub show_length: bool,
    pub preview_panel: bool,
    pub selection_bar: bool,
    pub sidebar_sections: Shown<SidebarSection>,
    pub toolbar_buttons: Shown<ToolbarButton>,
    pub window: Option<WindowPlace>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tray: 0,
            view: "list".into(),
            show_hidden: true,
            confirm_delete: true,
            use_trash: true,
            verify_copies: false,
            speed_limit: 0,
            start_on_home: false,
            auto_folder_sizes: false,
            spring_loading: true,
            spring_delay: Delay::Normal,
            dual: true,
            sidebar: true,
            folders_on_top: FoldersOnTop::Always,
            check_updates: true,
            left: None,
            right: None,
            collapsed: Vec::new(),
            editor: String::new(),
            open_with: Vec::new(),
            text_size: DEFAULT_TEXT_SIZE,
            theme: ThemeChoice::Dark,
            row_height: RowHeight::Normal,
            type_chips: false,
            show_dimensions: false,
            show_length: false,
            preview_panel: false,
            selection_bar: true,
            sidebar_sections: Shown::default(),
            toolbar_buttons: Shown::default(),
            window: None,
        }
    }
}

impl Settings {
    pub fn path() -> Option<PathBuf> {
        crate::services::fs_config::data_dir()
            .ok()
            .map(|d| d.join("settings.json"))
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(bytes) = fs::read(path) else {
            return Self::default();
        };
        let mut loaded = match serde_json::from_slice(&bytes) {
            Ok(Value::Object(map)) => Self::from_map(map),
            _ => {
                let _ = fs::copy(path, path.with_extension("json.bad"));
                Self::default()
            }
        };
        if !TEXT_SIZES.contains(&loaded.text_size) {
            loaded.text_size = DEFAULT_TEXT_SIZE;
        }
        loaded
    }

    fn from_map(mut map: Map<String, Value>) -> Self {
        if let Some(percent) = map.remove("uiScale").and_then(|v| v.as_u64()) {
            map.entry("textSize")
                .or_insert_with(|| text_size_of_scale(percent).into());
        }
        let mut good = Map::new();
        for (key, value) in map {
            good.insert(key.clone(), value);
            if serde_json::from_value::<Self>(Value::Object(good.clone())).is_err() {
                good.remove(&key);
            }
        }
        serde_json::from_value(Value::Object(good)).unwrap_or_default()
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        json_store::save(path, self)
    }

    pub fn load() -> Self {
        Self::path()
            .map(|p| Self::load_from(&p))
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Some(p) = Self::path() {
            let _ = self.save_to(&p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_file_starts_on_the_folders_and_the_flag_survives_a_save() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        fs::write(&path, r#"{"tray": 1}"#).unwrap();
        assert!(!Settings::load_from(&path).start_on_home);
        let on = Settings {
            start_on_home: true,
            ..Default::default()
        };
        on.save_to(&path).unwrap();
        assert!(Settings::load_from(&path).start_on_home);
    }

    #[test]
    fn folder_sizes_are_manual_for_an_old_file_and_the_flag_survives_a_save() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        fs::write(&path, r#"{"tray": 1}"#).unwrap();
        assert!(!Settings::load_from(&path).auto_folder_sizes);
        let on = Settings {
            auto_folder_sizes: true,
            ..Default::default()
        };
        on.save_to(&path).unwrap();
        assert!(Settings::load_from(&path).auto_folder_sizes);
    }

    #[test]
    fn round_trips_and_fills_defaults() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("nested/settings.json");
        assert_eq!(Settings::load_from(&path), Settings::default());
        let s = Settings {
            tray: 3,
            view: "grid".into(),
            show_hidden: false,
            ..Default::default()
        };
        s.save_to(&path).unwrap();
        assert_eq!(Settings::load_from(&path), s);
        fs::write(&path, r#"{"tray": 2}"#).unwrap();
        let partial = Settings::load_from(&path);
        assert_eq!(partial.tray, 2);
        assert!(partial.use_trash);
        assert_eq!(partial.folders_on_top, FoldersOnTop::Always);
        fs::write(&path, r#"{"foldersOnTop": "exceptDate"}"#).unwrap();
        assert_eq!(
            Settings::load_from(&path).folders_on_top,
            FoldersOnTop::ExceptDate
        );
        let never = Settings {
            folders_on_top: FoldersOnTop::Never,
            ..Default::default()
        };
        never.save_to(&path).unwrap();
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains(r#""foldersOnTop": "never""#));
        assert_eq!(Settings::load_from(&path), never);
        fs::write(&path, "not json").unwrap();
        assert_eq!(Settings::load_from(&path), Settings::default());
        assert!(Settings::path().is_some());
    }

    #[test]
    fn keeps_editor_and_recent_apps_and_loads_old_files() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        fs::write(&path, r#"{"tray": 4, "collapsed": ["Tags"]}"#).unwrap();
        let old = Settings::load_from(&path);
        assert_eq!(old.tray, 4);
        assert_eq!(old.editor, "");
        assert!(old.open_with.is_empty());
        let s = Settings {
            editor: "code -w".into(),
            open_with: vec!["gimp".into(), "vlc".into()],
            ..Default::default()
        };
        s.save_to(&path).unwrap();
        assert!(fs::read_to_string(&path).unwrap().contains(r#""openWith""#));
        assert_eq!(Settings::load_from(&path), s);
    }

    #[test]
    fn verify_after_copy_is_off_until_chosen_and_is_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        assert!(!Settings::default().verify_copies);
        fs::write(&path, r#"{"tray": 1}"#).unwrap();
        assert!(!Settings::load_from(&path).verify_copies);
        let on = Settings {
            verify_copies: true,
            ..Default::default()
        };
        on.save_to(&path).unwrap();
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains(r#""verifyCopies": true"#));
        assert!(Settings::load_from(&path).verify_copies);
    }

    #[test]
    fn the_speed_limit_is_off_until_chosen_and_is_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        assert_eq!(Settings::default().speed_limit, 0);
        fs::write(&path, r#"{"tray": 1}"#).unwrap();
        assert_eq!(Settings::load_from(&path).speed_limit, 0);
        let limited = Settings {
            speed_limit: 50,
            ..Default::default()
        };
        limited.save_to(&path).unwrap();
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains(r#""speedLimit": 50"#));
        assert_eq!(Settings::load_from(&path).speed_limit, 50);
    }

    #[test]
    fn the_text_size_steps_through_12_14_and_16_and_stops_at_both_ends() {
        assert_eq!(step_text_size(14, 1), 16);
        assert_eq!(step_text_size(16, 1), 16);
        assert_eq!(step_text_size(14, -1), 12);
        assert_eq!(step_text_size(12, -1), 12);
    }

    #[test]
    fn the_text_size_is_14_until_chosen_and_only_known_values_load() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        assert_eq!(Settings::default().text_size, 14);
        fs::write(&path, r#"{"tray": 1}"#).unwrap();
        assert_eq!(Settings::load_from(&path).text_size, 14);
        for size in TEXT_SIZES {
            let s = Settings {
                text_size: size,
                ..Default::default()
            };
            s.save_to(&path).unwrap();
            assert_eq!(Settings::load_from(&path).text_size, size);
        }
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains(r#""textSize": 16"#));
        for bad in ["0", "13", "300", "65535"] {
            fs::write(&path, format!(r#"{{"textSize": {bad}, "tray": 2}}"#)).unwrap();
            let loaded = Settings::load_from(&path);
            assert_eq!(loaded.text_size, 14, "{bad}");
            assert_eq!(loaded.tray, 2);
        }
    }

    #[test]
    fn an_old_interface_scale_becomes_the_nearest_text_size() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        for (scale, size) in [
            (80, 12),
            (90, 12),
            (100, 14),
            (110, 14),
            (125, 16),
            (150, 16),
        ] {
            fs::write(&path, format!(r#"{{"uiScale": {scale}}}"#)).unwrap();
            assert_eq!(Settings::load_from(&path).text_size, size, "{scale}");
        }
        fs::write(&path, r#"{"textSize": 12, "uiScale": 150}"#).unwrap();
        assert_eq!(Settings::load_from(&path).text_size, 12);
    }

    #[test]
    fn spring_loading_is_on_with_a_normal_delay_for_an_old_file_and_both_are_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        fs::write(&path, r#"{"tray": 1}"#).unwrap();
        let old = Settings::load_from(&path);
        assert!(old.spring_loading);
        assert_eq!(old.spring_delay, Delay::Normal);
        let s = Settings {
            spring_loading: false,
            spring_delay: Delay::Long,
            ..Default::default()
        };
        s.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#""springLoading": false"#));
        assert!(text.contains(r#""springDelay": "long""#));
        assert_eq!(Settings::load_from(&path), s);
    }

    #[test]
    fn type_chips_are_hidden_until_shown_and_old_files_keep_their_choice() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        assert!(!Settings::default().type_chips);
        fs::write(&path, r#"{"tray": 1}"#).unwrap();
        assert!(!Settings::load_from(&path).type_chips);
        fs::write(&path, r#"{"typeChips": true}"#).unwrap();
        assert!(Settings::load_from(&path).type_chips);
        let on = Settings {
            type_chips: true,
            ..Default::default()
        };
        on.save_to(&path).unwrap();
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains(r#""typeChips": true"#));
        assert!(Settings::load_from(&path).type_chips);
    }

    #[test]
    fn media_columns_are_hidden_until_chosen_and_old_files_keep_them_hidden() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        let defaults = Settings::default();
        assert!(!defaults.show_dimensions && !defaults.show_length);
        fs::write(&path, r#"{"tray": 1}"#).unwrap();
        let old = Settings::load_from(&path);
        assert!(!old.show_dimensions && !old.show_length);
        let on = Settings {
            show_dimensions: true,
            show_length: true,
            ..Default::default()
        };
        on.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#""showDimensions": true"#));
        assert!(text.contains(r#""showLength": true"#));
        assert_eq!(Settings::load_from(&path), on);
    }

    #[test]
    fn one_value_that_cannot_be_read_resets_only_its_own_setting() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        fs::write(
            &path,
            r#"{"tray": 2, "view": 3, "showLength": true, "springDelay": "huge"}"#,
        )
        .unwrap();
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.tray, 2);
        assert_eq!(loaded.view, "list");
        assert!(loaded.show_length);
        assert_eq!(loaded.spring_delay, Delay::Normal);
    }

    #[test]
    fn a_file_that_is_not_json_is_kept_as_bad_and_survives_the_next_save() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        let bad = tmp.path().join("settings.json.bad");
        fs::write(&path, "{ not json").unwrap();
        assert_eq!(Settings::load_from(&path), Settings::default());
        assert_eq!(fs::read_to_string(&bad).unwrap(), "{ not json");
        let s = Settings {
            tray: 3,
            ..Default::default()
        };
        s.save_to(&path).unwrap();
        assert_eq!(fs::read_to_string(&bad).unwrap(), "{ not json");
        assert_eq!(Settings::load_from(&path), s);
    }

    #[test]
    fn json_that_is_not_an_object_is_kept_as_bad() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        let bad = tmp.path().join("settings.json.bad");
        fs::write(&path, "[1, 2]").unwrap();
        assert_eq!(Settings::load_from(&path), Settings::default());
        assert_eq!(fs::read_to_string(&bad).unwrap(), "[1, 2]");
    }

    #[test]
    fn a_readable_or_missing_file_makes_no_backup() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        let bad = tmp.path().join("settings.json.bad");
        assert_eq!(Settings::load_from(&path), Settings::default());
        assert!(!bad.exists());
        fs::write(&path, r#"{"tray": 1}"#).unwrap();
        assert_eq!(Settings::load_from(&path).tray, 1);
        assert!(!bad.exists());
    }

    #[test]
    fn the_preview_panel_is_off_until_chosen_and_old_files_keep_it_off() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        assert!(!Settings::default().preview_panel);
        fs::write(&path, r#"{"tray": 1}"#).unwrap();
        assert!(!Settings::load_from(&path).preview_panel);
        let on = Settings {
            preview_panel: true,
            ..Default::default()
        };
        on.save_to(&path).unwrap();
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains(r#""previewPanel": true"#));
        assert_eq!(Settings::load_from(&path), on);
    }

    #[test]
    fn the_theme_is_dark_until_chosen_and_each_choice_survives_a_save() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        assert_eq!(Settings::default().theme, ThemeChoice::Dark);
        fs::write(&path, r#"{"tray": 1}"#).unwrap();
        assert_eq!(Settings::load_from(&path).theme, ThemeChoice::Dark);
        for choice in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::System] {
            let s = Settings {
                theme: choice,
                ..Default::default()
            };
            s.save_to(&path).unwrap();
            assert_eq!(Settings::load_from(&path).theme, choice);
        }
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#""theme": "system""#));
    }

    #[test]
    fn an_unknown_theme_resets_only_the_theme() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        fs::write(&path, r#"{"theme": "purple", "showLength": true}"#).unwrap();
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.theme, ThemeChoice::Dark);
        assert!(loaded.show_length);
    }

    #[test]
    fn the_selection_bar_is_on_until_switched_off_and_survives_a_save() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        assert!(Settings::default().selection_bar);
        fs::write(&path, r#"{"tray": 1}"#).unwrap();
        assert!(Settings::load_from(&path).selection_bar);
        fs::write(&path, r#"{"selectionBar": "maybe", "tray": 2}"#).unwrap();
        let bad = Settings::load_from(&path);
        assert!(bad.selection_bar);
        assert_eq!(bad.tray, 2);
        let off = Settings {
            selection_bar: false,
            ..Default::default()
        };
        off.save_to(&path).unwrap();
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains(r#""selectionBar": false"#));
        assert_eq!(Settings::load_from(&path), off);
    }

    #[test]
    fn rows_are_normal_until_chosen_and_each_choice_survives_a_save() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        assert_eq!(Settings::default().row_height, RowHeight::Normal);
        fs::write(&path, r#"{"tray": 1}"#).unwrap();
        assert_eq!(Settings::load_from(&path).row_height, RowHeight::Normal);
        for choice in [RowHeight::Compact, RowHeight::Normal, RowHeight::Roomy] {
            let s = Settings {
                row_height: choice,
                ..Default::default()
            };
            s.save_to(&path).unwrap();
            assert_eq!(Settings::load_from(&path).row_height, choice);
        }
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#""rowHeight": "roomy""#));
    }

    #[test]
    fn an_unknown_row_height_resets_only_the_row_height() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        fs::write(&path, r#"{"rowHeight": "huge", "showLength": true}"#).unwrap();
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.row_height, RowHeight::Normal);
        assert!(loaded.show_length);
    }

    #[test]
    fn the_three_row_heights_are_24_30_and_38_pixels() {
        assert_eq!(RowHeight::Compact.pixels(), 24.0);
        assert_eq!(RowHeight::Normal.pixels(), 30.0);
        assert_eq!(RowHeight::Roomy.pixels(), 38.0);
    }

    #[test]
    fn extra_sidebar_sections_and_toolbar_buttons_start_hidden_and_survive_a_save() {
        use crate::shown::Visibility;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        fs::write(&path, r#"{"tray": 1}"#).unwrap();
        let old = Settings::load_from(&path);
        assert!(!old.sidebar_sections.shows(SidebarSection::Tags));
        assert!(!old.toolbar_buttons.shows(ToolbarButton::Shelf));
        let mut on = Settings::default();
        on.sidebar_sections.set(SidebarSection::Tags, true);
        on.toolbar_buttons.set(ToolbarButton::Shelf, true);
        on.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#""sidebarSections": ["#));
        assert!(text.contains(r#""toolbarButtons": ["#));
        assert_eq!(Settings::load_from(&path), on);
        fs::write(
            &path,
            r#"{"sidebarSections": ["nope"], "showLength": true}"#,
        )
        .unwrap();
        let bad = Settings::load_from(&path);
        assert_eq!(bad.sidebar_sections, Shown::default());
        assert!(bad.show_length);
    }
}
