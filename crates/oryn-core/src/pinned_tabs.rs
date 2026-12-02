use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::closed_tabs::ClosedTabs;

pub const SHORT_NAME: usize = 12;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedTabs {
    pub left: Vec<PathBuf>,
    pub right: Vec<PathBuf>,
}

impl PinnedTabs {
    pub fn path() -> Option<PathBuf> {
        crate::services::fs_config::data_dir()
            .ok()
            .map(|d| d.join("pinned_tabs.json"))
    }

    pub fn side(&self, side: usize) -> &[PathBuf] {
        if side == 0 {
            &self.left
        } else {
            &self.right
        }
    }

    pub fn side_mut(&mut self, side: usize) -> &mut Vec<PathBuf> {
        if side == 0 {
            &mut self.left
        } else {
            &mut self.right
        }
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_else(|_| {
            let _ = fs::rename(path, path.with_extension("json.bad"));
            Self::default()
        })
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        path.parent().map_or(Ok(()), fs::create_dir_all)?;
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, text)?;
        fs::rename(tmp, path)
    }

    pub fn load() -> Self {
        Self::path()
            .map(|p| Self::load_from(&p))
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = Self::path().map(|p| self.save_to(&p));
    }
}

pub fn nearest_existing(path: &Path) -> (PathBuf, bool) {
    let found = ClosedTabs::nearest_existing(path);
    let moved = found != path;
    (found, moved)
}

pub fn short_name(name: &str) -> String {
    if name.chars().count() <= SHORT_NAME {
        return name.to_string();
    }
    let head: String = name.chars().take(SHORT_NAME - 1).collect();
    format!("{head}\u{2026}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> PinnedTabs {
        PinnedTabs {
            left: vec![PathBuf::from("a"), PathBuf::from("b")],
            right: vec![PathBuf::from("c")],
        }
    }

    #[test]
    fn the_list_survives_a_save_and_load_in_order() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("deep").join("pinned_tabs.json");
        sample().save_to(&file).unwrap();
        assert_eq!(PinnedTabs::load_from(&file), sample());
    }

    #[test]
    fn a_missing_file_gives_an_empty_list() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(
            PinnedTabs::load_from(&tmp.path().join("none.json")),
            PinnedTabs::default()
        );
    }

    #[test]
    fn a_broken_file_is_set_aside_as_bad() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("pinned_tabs.json");
        fs::write(&file, "{not json").unwrap();
        assert_eq!(PinnedTabs::load_from(&file), PinnedTabs::default());
        assert!(!file.exists());
        assert!(tmp.path().join("pinned_tabs.json.bad").exists());
    }

    #[test]
    fn each_side_has_its_own_list() {
        let mut tabs = sample();
        assert_eq!(tabs.side(0), [PathBuf::from("a"), PathBuf::from("b")]);
        assert_eq!(tabs.side(1), [PathBuf::from("c")]);
        tabs.side_mut(1).push(PathBuf::from("d"));
        assert_eq!(tabs.right.len(), 2);
        tabs.side_mut(0).clear();
        assert!(tabs.left.is_empty());
    }

    #[test]
    fn an_existing_folder_stays_where_it_is() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(
            nearest_existing(tmp.path()),
            (tmp.path().to_path_buf(), false)
        );
    }

    #[test]
    fn a_missing_folder_moves_to_the_nearest_existing_parent() {
        let tmp = tempfile::tempdir().unwrap();
        let gone = tmp.path().join("x").join("y");
        assert_eq!(nearest_existing(&gone), (tmp.path().to_path_buf(), true));
    }

    #[test]
    fn short_names_keep_twelve_characters_at_most() {
        assert_eq!(short_name("Downloads"), "Downloads");
        assert_eq!(short_name("123456789012"), "123456789012");
        assert_eq!(short_name("1234567890123"), "12345678901\u{2026}");
        assert_eq!(short_name("\u{00e9}\u{00e9}\u{00e9}\u{00e9}\u{00e9}\u{00e9}\u{00e9}\u{00e9}\u{00e9}\u{00e9}\u{00e9}\u{00e9}\u{00e9}"), "\u{00e9}\u{00e9}\u{00e9}\u{00e9}\u{00e9}\u{00e9}\u{00e9}\u{00e9}\u{00e9}\u{00e9}\u{00e9}\u{2026}");
    }
}
