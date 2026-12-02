use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use super::TrashEntry;
use crate::services::fs_config::data_dir;
use crate::services::fs_delete::delete_path;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Origin {
    original: PathBuf,
    deleted: i64,
}

pub fn root() -> PathBuf {
    std::env::var_os("ORYN_TRASH_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join(".Trash"))
}

fn store_path() -> Option<PathBuf> {
    data_dir().ok().map(|dir| dir.join("trash_origins.json"))
}

fn load() -> BTreeMap<String, Origin> {
    store_path()
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save(map: &BTreeMap<String, Origin>) {
    if let (Some(path), Ok(text)) = (store_path(), serde_json::to_string(map)) {
        let _ = fs::write(path, text);
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn record(trash_name: &str, original: &Path) {
    let mut map = load();
    map.insert(
        trash_name.to_string(),
        Origin {
            original: original.to_path_buf(),
            deleted: now(),
        },
    );
    save(&map);
}

pub fn names() -> HashSet<OsString> {
    fs::read_dir(root())
        .map(|dir| dir.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default()
}

pub fn note_trashed(before: &HashSet<OsString>, original: &Path) {
    let added: Vec<_> = names().difference(before).cloned().collect();
    if let [only] = added.as_slice() {
        let original = std::path::absolute(original).unwrap_or_else(|_| original.to_path_buf());
        record(&only.to_string_lossy(), &original);
    }
}

fn entry_at(path: &Path, known: Option<&Origin>) -> Option<TrashEntry> {
    let meta = fs::symlink_metadata(path).ok()?;
    let trash_name = path.file_name()?.to_os_string();
    let original = known.map(|o| o.original.clone());
    let name = original
        .as_deref()
        .and_then(Path::file_name)
        .unwrap_or(&trash_name)
        .to_string_lossy()
        .into_owned();
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64);
    let is_dir = meta.is_dir();
    let size = if is_dir {
        fs::read_dir(path).ok().map(|d| d.count() as u64)
    } else {
        Some(meta.len())
    };
    Some(TrashEntry {
        id: trash_name,
        name,
        original,
        deleted: known.map_or(modified, |o| o.deleted),
        size,
        is_dir,
    })
}

pub fn list() -> Result<Vec<TrashEntry>, String> {
    let store = load();
    let dir = fs::read_dir(root()).map_err(|e| e.to_string())?;
    Ok(dir
        .flatten()
        .filter(|e| e.file_name() != ".DS_Store")
        .filter_map(|e| entry_at(&e.path(), store.get(&*e.file_name().to_string_lossy())))
        .collect())
}

pub fn restore_as(entry: &TrashEntry, name: &str) -> Result<(), String> {
    let parent = entry.folder().unwrap_or(Path::new(""));
    fs::rename(root().join(&entry.id), parent.join(name)).map_err(|e| e.to_string())?;
    forget(std::slice::from_ref(entry));
    Ok(())
}

fn forget(entries: &[TrashEntry]) {
    let mut map = load();
    entries
        .iter()
        .for_each(|e| drop(map.remove(&*e.id.to_string_lossy())));
    save(&map);
}

pub fn purge(entries: &[TrashEntry]) -> Result<(), String> {
    let trash = root();
    entries.iter().try_for_each(|e| {
        delete_path(&trash.join(&e.id).to_string_lossy(), false, None).map_err(|e| e.to_string())
    })?;
    forget(entries);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trash_view::{list, restore, set_scope, OnClash};

    #[test]
    fn an_item_without_a_record_is_listed_but_cannot_be_restored() {
        let _guard = crate::trash_view::tests::lock();
        let fake = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        std::env::set_var("ORYN_TRASH_DIR", fake.path());
        std::env::set_var("ORYN_DATA_DIR", data.path());
        set_scope(None);
        fs::write(fake.path().join("mystery.txt"), "abc").unwrap();
        fs::write(fake.path().join(".DS_Store"), "").unwrap();
        let found = list().unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "mystery.txt");
        assert_eq!(found[0].size, Some(3));
        assert!(!found[0].restorable());
        assert_eq!(
            restore(&found, OnClash::Skip),
            Err(crate::trash_view::UNKNOWN_ORIGIN.to_string())
        );
    }

    #[test]
    fn exactly_one_new_item_gets_its_origin_recorded() {
        let _guard = crate::trash_view::tests::lock();
        let fake = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        std::env::set_var("ORYN_TRASH_DIR", fake.path());
        std::env::set_var("ORYN_DATA_DIR", data.path());
        set_scope(None);
        let before = names();
        fs::write(fake.path().join("a 10.20.30.txt"), "x").unwrap();
        note_trashed(&before, Path::new("/work/a.txt"));
        let found = list().unwrap();
        assert_eq!(found[0].name, "a.txt");
        assert_eq!(found[0].original.as_deref(), Some(Path::new("/work/a.txt")));

        let before = names();
        fs::write(fake.path().join("b"), "x").unwrap();
        fs::write(fake.path().join("c"), "x").unwrap();
        note_trashed(&before, Path::new("/work/b"));
        assert!(list()
            .unwrap()
            .iter()
            .filter(|e| e.name == "b" || e.name == "c")
            .all(|e| e.original.is_none()));
    }
}
