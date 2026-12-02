use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shelf {
    pub items: Vec<PathBuf>,
}

impl Shelf {
    pub fn path() -> Option<PathBuf> {
        crate::services::fs_config::data_dir()
            .ok()
            .map(|d| d.join("shelf.json"))
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        match serde_json::from_str(&text) {
            Ok(shelf) => shelf,
            Err(_) => {
                let _ = fs::rename(path, path.with_extension("json.bad"));
                Self::default()
            }
        }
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

    pub fn add(&mut self, paths: &[PathBuf]) -> usize {
        let before = self.items.len();
        for path in paths {
            if !self.items.contains(path) {
                self.items.push(path.clone());
            }
        }
        self.items.len() - before
    }

    pub fn remove(&mut self, path: &Path) -> bool {
        let before = self.items.len();
        self.items.retain(|p| p != path);
        self.items.len() != before
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn missing(path: &Path) -> bool {
        fs::symlink_metadata(path).is_err()
    }

    pub fn present(&self) -> Vec<PathBuf> {
        self.items
            .iter()
            .filter(|p| !Self::missing(p))
            .cloned()
            .collect()
    }

    pub fn drop_gone(&mut self, paths: &[PathBuf]) -> usize {
        let before = self.items.len();
        self.items
            .retain(|item| !(paths.contains(item) && Self::missing(item)));
        before - self.items.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(dir: &Path, names: &[&str]) -> Vec<PathBuf> {
        names
            .iter()
            .map(|n| {
                let p = dir.join(n);
                fs::write(&p, n).unwrap();
                p
            })
            .collect()
    }

    #[test]
    fn add_keeps_order_and_ignores_duplicates() {
        let tmp = tempfile::tempdir().unwrap();
        let [a, b, c] = files(tmp.path(), &["a", "b", "c"]).try_into().unwrap();
        let mut shelf = Shelf::default();
        assert_eq!(shelf.add(&[b.clone(), a.clone(), b.clone()]), 2);
        assert_eq!(shelf.add(&[a.clone(), c.clone()]), 1);
        assert_eq!(shelf.add(std::slice::from_ref(&c)), 0);
        assert_eq!(shelf.items, [b, a, c]);
    }

    #[test]
    fn remove_takes_one_item_and_clear_takes_all() {
        let tmp = tempfile::tempdir().unwrap();
        let [a, b] = files(tmp.path(), &["a", "b"]).try_into().unwrap();
        let mut shelf = Shelf::default();
        shelf.add(&[a.clone(), b.clone()]);
        assert!(shelf.remove(&a));
        assert!(!shelf.remove(&a));
        assert_eq!(shelf.items, [b]);
        shelf.clear();
        assert!(shelf.items.is_empty());
    }

    #[test]
    fn an_item_is_missing_once_it_is_gone_from_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let [a] = files(tmp.path(), &["a"]).try_into().unwrap();
        assert!(!Shelf::missing(&a));
        assert!(!Shelf::missing(tmp.path()));
        fs::remove_file(&a).unwrap();
        assert!(Shelf::missing(&a));
    }

    #[cfg(unix)]
    #[test]
    fn a_broken_link_is_not_missing_because_the_link_itself_exists() {
        let tmp = tempfile::tempdir().unwrap();
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(tmp.path().join("nowhere"), &link).unwrap();
        assert!(!Shelf::missing(&link));
    }

    #[test]
    fn present_skips_missing_items() {
        let tmp = tempfile::tempdir().unwrap();
        let [a, b] = files(tmp.path(), &["a", "b"]).try_into().unwrap();
        let mut shelf = Shelf::default();
        shelf.add(&[a.clone(), b.clone()]);
        fs::remove_file(&a).unwrap();
        assert_eq!(shelf.present(), std::slice::from_ref(&b));
        assert_eq!(shelf.items.len(), 2);
    }

    #[test]
    fn drop_gone_only_removes_listed_items_that_left_the_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let [a, b, c] = files(tmp.path(), &["a", "b", "c"]).try_into().unwrap();
        let mut shelf = Shelf::default();
        shelf.add(&[a.clone(), b.clone(), c.clone()]);
        fs::remove_file(&a).unwrap();
        fs::remove_file(&c).unwrap();
        assert_eq!(shelf.drop_gone(&[a.clone(), b.clone()]), 1);
        assert_eq!(shelf.items, [b, c]);
        assert_eq!(shelf.drop_gone(&[]), 0);
    }

    #[test]
    fn items_survive_a_round_trip_through_the_file() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("nested/shelf.json");
        assert_eq!(Shelf::load_from(&file), Shelf::default());
        let [a, b] = files(tmp.path(), &["a", "b"]).try_into().unwrap();
        let mut shelf = Shelf::default();
        shelf.add(&[b.clone(), a.clone()]);
        shelf.save_to(&file).unwrap();
        assert_eq!(Shelf::load_from(&file).items, [b, a]);
    }

    #[test]
    fn a_broken_file_is_set_aside_and_the_shelf_starts_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("shelf.json");
        fs::write(&file, "{not json").unwrap();
        assert_eq!(Shelf::load_from(&file), Shelf::default());
        assert!(!file.exists());
        assert_eq!(
            fs::read_to_string(tmp.path().join("shelf.json.bad")).unwrap(),
            "{not json"
        );
    }
}
