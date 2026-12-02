use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::ui::arrange::{SortOrder, ViewMode};

const LIMIT: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderView {
    pub view: ViewMode,
    pub order: SortOrder,
}

impl Default for FolderView {
    fn default() -> Self {
        Self {
            view: ViewMode::List,
            order: SortOrder::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    path: PathBuf,
    #[serde(flatten)]
    state: FolderView,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderViews {
    entries: Vec<Entry>,
}

impl FolderViews {
    pub fn path() -> Option<PathBuf> {
        crate::services::fs_config::data_dir()
            .ok()
            .map(|d| d.join("folder_views.json"))
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        match serde_json::from_str::<Vec<Entry>>(&text) {
            Ok(mut entries) => {
                let excess = entries.len().saturating_sub(LIMIT);
                entries.drain(..excess);
                Self { entries }
            }
            Err(_) => {
                let _ = fs::rename(path, path.with_extension("json.bad"));
                Self::default()
            }
        }
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        path.parent().map_or(Ok(()), fs::create_dir_all)?;
        let text = serde_json::to_string_pretty(&self.entries).map_err(std::io::Error::other)?;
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

    pub fn get(&mut self, folder: &Path) -> Option<FolderView> {
        let at = self
            .entries
            .iter()
            .position(|e| e.path.as_path() == folder)?;
        let entry = self.entries.remove(at);
        let state = entry.state;
        self.entries.push(entry);
        Some(state)
    }

    pub fn set(&mut self, folder: &Path, state: FolderView) {
        self.forget(folder);
        self.entries.push(Entry {
            path: folder.to_path_buf(),
            state,
        });
        let excess = self.entries.len().saturating_sub(LIMIT);
        self.entries.drain(..excess);
    }

    pub fn forget(&mut self, folder: &Path) {
        self.entries.retain(|e| e.path.as_path() != folder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::arrange::SortField;
    use std::path::PathBuf;

    fn grid_by_date() -> FolderView {
        FolderView {
            view: ViewMode::Grid,
            order: SortOrder {
                field: SortField::Date,
                ascending: false,
            },
        }
    }

    fn folder(n: usize) -> PathBuf {
        PathBuf::from(format!("/photos/{n}"))
    }

    #[test]
    fn a_saved_view_comes_back_for_its_folder_only() {
        let mut store = FolderViews::default();
        store.set(Path::new("/photos"), grid_by_date());
        assert_eq!(store.get(Path::new("/photos")), Some(grid_by_date()));
        assert_eq!(store.get(Path::new("/code")), None);
    }

    #[test]
    fn forget_removes_the_saved_view() {
        let mut store = FolderViews::default();
        store.set(Path::new("/photos"), grid_by_date());
        store.forget(Path::new("/photos"));
        assert_eq!(store.get(Path::new("/photos")), None);
        store.forget(Path::new("/never-saved"));
        assert!(store.entries.is_empty());
    }

    #[test]
    fn setting_a_folder_again_replaces_its_view() {
        let mut store = FolderViews::default();
        store.set(Path::new("/photos"), grid_by_date());
        store.set(Path::new("/photos"), FolderView::default());
        assert_eq!(store.entries.len(), 1);
        assert_eq!(store.get(Path::new("/photos")), Some(FolderView::default()));
    }

    #[test]
    fn the_store_keeps_at_most_500_folders_and_drops_the_least_recently_used() {
        let mut store = FolderViews::default();
        for n in 0..501 {
            store.set(&folder(n), grid_by_date());
        }
        assert_eq!(store.entries.len(), 500);
        assert_eq!(store.get(&folder(0)), None);
        assert_eq!(store.get(&folder(1)), Some(grid_by_date()));
    }

    #[test]
    fn reading_a_folder_keeps_it_from_being_evicted() {
        let mut store = FolderViews::default();
        for n in 0..500 {
            store.set(&folder(n), grid_by_date());
        }
        assert!(store.get(&folder(0)).is_some());
        store.set(&folder(500), grid_by_date());
        assert!(store.get(&folder(0)).is_some());
        assert_eq!(store.get(&folder(1)), None);
    }

    #[test]
    fn a_missing_file_loads_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        let store = FolderViews::load_from(&dir.path().join("folder_views.json"));
        assert!(store.entries.is_empty());
    }

    #[test]
    fn a_broken_file_loads_as_empty_and_is_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("folder_views.json");
        std::fs::write(&path, "{ not json").unwrap();
        let store = FolderViews::load_from(&path);
        assert!(store.entries.is_empty());
        assert!(dir.path().join("folder_views.json.bad").exists());
        assert!(!path.exists());
    }

    #[test]
    fn a_saved_store_loads_back_the_same_including_the_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("folder_views.json");
        let mut store = FolderViews::default();
        store.set(Path::new("/photos"), grid_by_date());
        store.set(Path::new("/code"), FolderView::default());
        store.save_to(&path).unwrap();
        let loaded = FolderViews::load_from(&path);
        assert_eq!(loaded, store);
        assert!(!dir
            .path()
            .join("nested")
            .join("folder_views.json.tmp")
            .exists());
    }

    #[test]
    fn a_file_over_the_cap_keeps_its_most_recent_folders() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("folder_views.json");
        let mut store = FolderViews::default();
        for n in 0..501 {
            store.entries.push(Entry {
                path: folder(n),
                state: grid_by_date(),
            });
        }
        store.save_to(&path).unwrap();
        let loaded = FolderViews::load_from(&path);
        assert_eq!(loaded.entries.len(), 500);
        assert_eq!(loaded.entries[0].path, folder(1));
    }
}
