use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Keymap {
    overrides: BTreeMap<String, Vec<String>>,
}

impl Keymap {
    pub fn path() -> Option<PathBuf> {
        crate::services::fs_config::data_dir()
            .ok()
            .map(|d| d.join("keymap.json"))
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

    pub fn get(&self, command: &str) -> Option<&[String]> {
        self.overrides.get(command).map(Vec::as_slice)
    }

    pub fn set(&mut self, command: &str, keys: Vec<String>) {
        self.overrides.insert(command.to_string(), keys);
    }

    pub fn reset(&mut self, command: &str) {
        self.overrides.remove(command);
    }

    pub fn reset_all(&mut self) {
        self.overrides.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(list: &[&str]) -> Vec<String> {
        list.iter().map(|k| k.to_string()).collect()
    }

    #[test]
    fn a_command_has_no_override_until_one_is_set() {
        let mut map = Keymap::default();
        assert_eq!(map.get("Rename"), None);
        map.set("Rename", keys(&["ctrl-r"]));
        assert_eq!(map.get("Rename"), Some(&keys(&["ctrl-r"])[..]));
        map.set("Rename", keys(&["f2", "alt-r"]));
        assert_eq!(map.get("Rename"), Some(&keys(&["f2", "alt-r"])[..]));
    }

    #[test]
    fn a_command_can_be_set_to_no_keys_at_all() {
        let mut map = Keymap::default();
        map.set("Rename", Vec::new());
        assert_eq!(map.get("Rename"), Some(&[][..]));
    }

    #[test]
    fn reset_drops_one_command_and_reset_all_drops_every_one() {
        let mut map = Keymap::default();
        map.set("Rename", keys(&["ctrl-r"]));
        map.set("Duplicate", keys(&["ctrl-d"]));
        map.reset("Rename");
        assert_eq!(map.get("Rename"), None);
        assert_eq!(map.get("Duplicate"), Some(&keys(&["ctrl-d"])[..]));
        map.reset("Never set");
        map.reset_all();
        assert_eq!(map, Keymap::default());
    }

    #[test]
    fn a_saved_keymap_loads_back_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("keymap.json");
        let mut map = Keymap::default();
        map.set("Rename", keys(&["ctrl-r"]));
        map.set("Trash", Vec::new());
        map.save_to(&path).unwrap();
        assert_eq!(Keymap::load_from(&path), map);
        assert!(!dir.path().join("nested").join("keymap.json.tmp").exists());
    }

    #[test]
    fn the_file_is_a_plain_object_of_command_to_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keymap.json");
        fs::write(
            &path,
            r#"{"Rename": ["ctrl-r"], "Unknown command": ["f1"]}"#,
        )
        .unwrap();
        let map = Keymap::load_from(&path);
        assert_eq!(map.get("Rename"), Some(&keys(&["ctrl-r"])[..]));
        assert_eq!(map.get("Unknown command"), Some(&keys(&["f1"])[..]));
    }

    #[test]
    fn a_missing_file_gives_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keymap.json");
        assert_eq!(Keymap::load_from(&path), Keymap::default());
        assert!(!dir.path().join("keymap.json.bad").exists());
    }

    #[test]
    fn a_broken_file_is_kept_as_bad_and_the_defaults_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keymap.json");
        fs::write(&path, "{ not json").unwrap();
        assert_eq!(Keymap::load_from(&path), Keymap::default());
        assert!(!path.exists());
        assert_eq!(
            fs::read_to_string(dir.path().join("keymap.json.bad")).unwrap(),
            "{ not json"
        );
    }

    #[test]
    fn a_file_of_the_wrong_shape_counts_as_broken() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keymap.json");
        fs::write(&path, r#"{"Rename": "ctrl-r"}"#).unwrap();
        assert_eq!(Keymap::load_from(&path), Keymap::default());
        assert!(dir.path().join("keymap.json.bad").exists());
    }
}
