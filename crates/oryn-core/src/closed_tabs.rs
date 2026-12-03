use std::path::{Path, PathBuf};

use crate::json_store;
use serde::{Deserialize, Serialize};

pub const LIMIT: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedTab {
    pub side: u8,
    pub index: usize,
    pub path: PathBuf,
    pub back: Vec<PathBuf>,
    pub forward: Vec<PathBuf>,
    pub view: String,
    pub cursor_name: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedTabs {
    pub left: Vec<ClosedTab>,
    pub right: Vec<ClosedTab>,
}

impl ClosedTabs {
    pub fn path() -> Option<PathBuf> {
        crate::services::fs_config::data_dir()
            .ok()
            .map(|d| d.join("closed_tabs.json"))
    }

    fn side_mut(&mut self, side: u8) -> &mut Vec<ClosedTab> {
        if side == 0 {
            &mut self.left
        } else {
            &mut self.right
        }
    }

    pub fn push(&mut self, tab: ClosedTab) {
        let list = self.side_mut(tab.side);
        list.push(tab);
        if list.len() > LIMIT {
            list.remove(0);
        }
    }

    pub fn pop(&mut self, side: u8) -> Option<ClosedTab> {
        self.side_mut(side).pop()
    }

    pub fn nearest_existing(path: &Path) -> PathBuf {
        path.ancestors()
            .find(|p| p.is_dir())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_default())
    }

    pub fn load_from(path: &Path) -> Self {
        json_store::load::<Self>(path, |_| true).unwrap_or_default()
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
        let _ = Self::path().map(|p| self.save_to(&p));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tab(side: u8, n: usize) -> ClosedTab {
        ClosedTab {
            side,
            index: n,
            path: PathBuf::from(format!("t{n}")),
            back: vec![PathBuf::from("old")],
            forward: Vec::new(),
            view: "grid".into(),
            cursor_name: Some(format!("n{n}")),
        }
    }

    #[test]
    fn pop_returns_the_newest_first_per_side() {
        let mut tabs = ClosedTabs::default();
        tabs.push(tab(0, 1));
        tabs.push(tab(1, 2));
        tabs.push(tab(0, 3));
        assert_eq!(tabs.pop(0).unwrap().index, 3);
        assert_eq!(tabs.pop(0).unwrap().index, 1);
        assert_eq!(tabs.pop(0), None);
        assert_eq!(tabs.pop(1).unwrap().index, 2);
    }

    #[test]
    fn the_list_keeps_the_last_twenty_per_side() {
        let mut tabs = ClosedTabs::default();
        for n in 0..25 {
            tabs.push(tab(1, n));
        }
        assert_eq!(tabs.right.len(), LIMIT);
        assert_eq!(tabs.right[0].index, 5);
        assert_eq!(tabs.pop(1).unwrap().index, 24);
        assert!(tabs.left.is_empty());
    }

    #[test]
    fn a_missing_folder_falls_back_to_the_nearest_existing_parent() {
        let tmp = tempfile::tempdir().unwrap();
        let gone = tmp.path().join("x").join("y").join("z");
        assert_eq!(ClosedTabs::nearest_existing(&gone), tmp.path());
        assert_eq!(ClosedTabs::nearest_existing(tmp.path()), tmp.path());
    }

    #[test]
    fn a_path_with_no_existing_parent_falls_back_to_home() {
        let home = dirs::home_dir().unwrap_or_default();
        assert_eq!(
            ClosedTabs::nearest_existing(Path::new("oryn-no-such-root/sub")),
            home
        );
    }

    #[test]
    fn the_list_survives_a_save_and_load() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("deep").join("closed_tabs.json");
        let mut tabs = ClosedTabs::default();
        tabs.push(tab(0, 1));
        tabs.push(tab(1, 2));
        tabs.save_to(&file).unwrap();
        assert_eq!(ClosedTabs::load_from(&file), tabs);
    }

    #[test]
    fn a_missing_file_gives_an_empty_list() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(
            ClosedTabs::load_from(&tmp.path().join("none.json")),
            ClosedTabs::default()
        );
    }

    #[test]
    fn a_broken_file_is_set_aside_as_bad() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("closed_tabs.json");
        fs::write(&file, "{not json").unwrap();
        assert_eq!(ClosedTabs::load_from(&file), ClosedTabs::default());
        assert!(!file.exists());
        assert!(tmp.path().join("closed_tabs.json.bad").exists());
    }
}
