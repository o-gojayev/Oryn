use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::json_store;

pub type Shortcuts = BTreeMap<String, Vec<String>>;

pub fn path() -> Option<PathBuf> {
    crate::services::fs_config::data_dir()
        .ok()
        .map(|d| d.join("keymap.json"))
}

pub fn load_from(path: &Path) -> Shortcuts {
    json_store::load(path, |_| true).unwrap_or_default()
}

pub fn load() -> Shortcuts {
    path().map(|p| load_from(&p)).unwrap_or_default()
}

pub fn save(shortcuts: &Shortcuts) {
    let _ = path().map(|p| json_store::save(&p, shortcuts));
}

pub fn pretty(stroke: &str) -> String {
    let (mods, key) = match stroke.rsplit_once('-') {
        Some((mods, "")) => (mods.strip_suffix('-').unwrap_or(mods), "-"),
        Some(pair) => pair,
        None => ("", stroke),
    };
    mods.split('-')
        .filter(|m| !m.is_empty())
        .map(|m| match m {
            "cmd" => "Cmd".to_string(),
            "ctrl" => "Ctrl".to_string(),
            other => capital(other),
        })
        .chain(std::iter::once(capital(key)))
        .collect::<Vec<_>>()
        .join("+")
}

fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn keys_read_as_words_joined_by_plus() {
        assert_eq!(pretty("cmd-shift-k"), "Cmd+Shift+K");
        assert_eq!(pretty("ctrl-alt-n"), "Ctrl+Alt+N");
        assert_eq!(pretty("f12"), "F12");
        assert_eq!(pretty("ctrl-`"), "Ctrl+`");
        assert_eq!(pretty("cmd--"), "Cmd+-");
        assert_eq!(pretty("-"), "-");
        assert_eq!(pretty("alt-enter"), "Alt+Enter");
    }

    #[test]
    fn shortcuts_survive_a_save_and_a_load() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("keymap.json");
        let mut keys = Shortcuts::new();
        keys.insert("oryn::SwapPanes".into(), vec!["f12".into()]);
        keys.insert("oryn::RefreshPanes".into(), Vec::new());
        json_store::save(&file, &keys).unwrap();
        assert_eq!(load_from(&file), keys);
    }

    #[test]
    fn a_broken_keymap_gives_no_shortcuts_and_is_kept_as_bad() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("keymap.json");
        fs::write(&file, "{ \"oryn::SwapPanes\": 12 }").unwrap();
        assert!(load_from(&file).is_empty());
        assert!(!file.exists());
        assert!(tmp.path().join("keymap.json.bad").exists());
    }
}
