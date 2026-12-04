use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use super::{Ident, TrashEntry};
use crate::services::fs_config::data_dir;
use crate::services::fs_delete::remove_exact;

static STORE: Mutex<()> = Mutex::new(());

fn secs(time: std::io::Result<std::time::SystemTime>) -> i64 {
    time.ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64)
}

fn ident_of(meta: &fs::Metadata) -> Ident {
    Ident {
        inode: meta.ino(),
        created: secs(meta.created()),
    }
}

fn verify(entry: &TrashEntry) -> Result<(), String> {
    let changed = entry.ident.is_some_and(|ident| {
        fs::symlink_metadata(root().join(&entry.id)).is_ok_and(|meta| ident_of(&meta) != ident)
    });
    if changed {
        return Err("The item in the Trash changed. Reload and try again.".into());
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Origin {
    original: PathBuf,
    deleted: i64,
    ident: Ident,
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
    let text = serde_json::to_string(map).unwrap_or_default();
    let _ = store_path().map(|path| {
        let temp = path.with_extension("json.tmp");
        fs::write(&temp, text).and_then(|()| fs::rename(&temp, &path))
    });
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn record(trash_name: &str, original: &Path) {
    let Ok(meta) = fs::symlink_metadata(root().join(trash_name)) else {
        return;
    };
    let _lock = STORE.lock();
    let mut map = load();
    map.insert(
        trash_name.to_string(),
        Origin {
            original: original.to_path_buf(),
            deleted: now(),
            ident: ident_of(&meta),
        },
    );
    save(&map);
}

pub fn note_landed(landed: &Path, original: &Path) {
    if landed.parent() == Some(root().as_path()) {
        let original = super::normalized(&std::path::absolute(original).unwrap_or_default());
        record(
            &landed.file_name().unwrap_or_default().to_string_lossy(),
            &original,
        );
    }
}

fn entry_at(path: &Path, known: Option<&Origin>) -> Result<TrashEntry, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let trash_name = path.file_name().unwrap_or_default().to_os_string();
    let known = known.filter(|o| o.ident == ident_of(&meta));
    let original = known.map(|o| o.original.clone());
    let name = original
        .as_deref()
        .and_then(Path::file_name)
        .unwrap_or(&trash_name)
        .to_string_lossy()
        .into_owned();
    let modified = secs(meta.modified());
    let is_dir = meta.is_dir();
    let size = if is_dir {
        fs::read_dir(path).ok().map(|d| d.count() as u64)
    } else {
        Some(meta.len())
    };
    Ok(TrashEntry {
        ident: Some(ident_of(&meta)),
        id: trash_name,
        name,
        original,
        deleted: known.map_or(modified, |o| o.deleted),
        size,
        is_dir,
    })
}

fn recorded(store: &BTreeMap<String, Origin>) -> Vec<TrashEntry> {
    store
        .iter()
        .filter_map(|(name, origin)| entry_at(&root().join(name), Some(origin)).ok())
        .collect()
}

#[cfg(test)]
pub fn drop_recorded() {
    let _ = purge(&recorded(&load()));
}

pub fn list() -> Result<Vec<TrashEntry>, String> {
    let store = load();
    let dir = match fs::read_dir(root()) {
        Ok(dir) => dir,
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => return Ok(recorded(&store)),
        Err(e) => return Err(e.to_string()),
    };
    let mut found = Vec::new();
    for item in dir {
        let item = item.map_err(|e| e.to_string())?;
        if item.file_name() != ".DS_Store" {
            let known = store.get(&*item.file_name().to_string_lossy());
            found.push(entry_at(&item.path(), known)?);
        }
    }
    Ok(found)
}

pub fn restore_as(entry: &TrashEntry, name: &str) -> Result<(), String> {
    verify(entry)?;
    let parent = entry.folder().unwrap_or(Path::new(""));
    fs::rename(root().join(&entry.id), parent.join(name)).map_err(|e| e.to_string())?;
    forget(std::slice::from_ref(entry));
    Ok(())
}

fn forget(entries: &[TrashEntry]) {
    let _lock = STORE.lock();
    let mut map = load();
    entries
        .iter()
        .for_each(|e| drop(map.remove(&*e.id.to_string_lossy())));
    save(&map);
}

pub fn purge(entries: &[TrashEntry]) -> Result<(), String> {
    let trash = root();
    entries.iter().try_for_each(verify)?;
    entries
        .iter()
        .try_for_each(|e| remove_exact(&trash.join(&e.id)).map_err(|e| e.to_string()))?;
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

    fn isolated() -> (tempfile::TempDir, tempfile::TempDir) {
        let fake = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        std::env::set_var("ORYN_TRASH_DIR", fake.path());
        std::env::set_var("ORYN_DATA_DIR", data.path());
        set_scope(None);
        (fake, data)
    }

    #[test]
    fn an_origin_does_not_follow_a_different_item_with_the_same_name() {
        let _guard = crate::trash_view::tests::lock();
        let (fake, _data) = isolated();
        let item = fake.path().join("a.txt");
        fs::write(&item, "mine").unwrap();
        record("a.txt", Path::new("/work/a.txt"));
        assert_eq!(
            list().unwrap()[0].original.as_deref(),
            Some(Path::new("/work/a.txt"))
        );

        fs::remove_file(&item).unwrap();
        fs::write(&item, "someone else's").unwrap();
        let stranger = list().unwrap();
        assert_eq!(stranger[0].original, None);
        assert_eq!(stranger[0].name, "a.txt");
    }

    #[test]
    fn an_origin_for_an_item_that_is_not_there_is_not_recorded() {
        let _guard = crate::trash_view::tests::lock();
        let (_fake, _data) = isolated();
        record("ghost", Path::new("/work/ghost"));
        assert!(load().is_empty());
    }

    #[test]
    fn deleting_one_name_never_touches_a_name_that_differs_by_a_space() {
        let _guard = crate::trash_view::tests::lock();
        let (fake, _data) = isolated();
        fs::write(fake.path().join("report"), "a").unwrap();
        fs::write(fake.path().join("report "), "b").unwrap();
        let spaced: Vec<_> = list()
            .unwrap()
            .into_iter()
            .filter(|e| e.name == "report ")
            .collect();
        assert_eq!(spaced.len(), 1);
        purge(&spaced).unwrap();
        assert!(fake.path().join("report").exists());
        assert!(!fake.path().join("report ").exists());
    }

    #[test]
    fn a_folder_keeps_its_origin_when_something_inside_it_changes() {
        let _guard = crate::trash_view::tests::lock();
        let (fake, _data) = isolated();
        let folder = fake.path().join("pics");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("a"), "1").unwrap();
        record("pics", Path::new("/work/pics"));
        fs::remove_file(folder.join("a")).unwrap();
        assert_eq!(
            list().unwrap()[0].original.as_deref(),
            Some(Path::new("/work/pics"))
        );
    }

    #[test]
    fn an_item_swapped_after_listing_is_neither_deleted_nor_restored() {
        let _guard = crate::trash_view::tests::lock();
        let (fake, _data) = isolated();
        let item = fake.path().join("a.txt");
        fs::write(&item, "mine").unwrap();
        record("a.txt", Path::new("/work/a.txt"));
        let listed = list().unwrap();
        fs::remove_file(&item).unwrap();
        fs::write(&item, "someone else's").unwrap();
        assert!(purge(&listed).is_err());
        assert!(restore_as(&listed[0], "a.txt").is_err());
        assert_eq!(fs::read_to_string(&item).unwrap(), "someone else's");
        let fresh = list().unwrap();
        assert!(purge(&fresh).is_ok());
        assert!(!item.exists());
    }

    #[test]
    fn records_written_at_the_same_time_all_survive() {
        let _guard = crate::trash_view::tests::lock();
        let (fake, data) = isolated();
        let names: Vec<String> = (0..16).map(|n| format!("f{n}")).collect();
        names
            .iter()
            .for_each(|n| fs::write(fake.path().join(n), "x").unwrap());
        std::thread::scope(|scope| {
            for n in &names {
                scope.spawn(move || record(n, &Path::new("/work").join(n)));
            }
        });
        assert_eq!(load().len(), 16);
        let leftovers: Vec<_> = fs::read_dir(data.path()).unwrap().flatten().collect();
        assert_eq!(leftovers.len(), 1);
    }

    #[test]
    fn an_item_that_cannot_be_read_fails_the_listing_instead_of_vanishing() {
        let err = entry_at(Path::new("/no/such/place/x"), None).unwrap_err();
        assert!(err.contains("/no/such/place/x"));
    }

    #[test]
    fn a_trash_folder_that_cannot_be_read_still_lists_the_items_oryn_put_there() {
        use std::os::unix::fs::PermissionsExt;
        let _guard = crate::trash_view::tests::lock();
        let fake = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        std::env::set_var("ORYN_TRASH_DIR", fake.path());
        std::env::set_var("ORYN_DATA_DIR", data.path());
        set_scope(None);
        fs::write(fake.path().join("kept.txt"), "abc").unwrap();
        fs::write(fake.path().join("stranger.txt"), "x").unwrap();
        record("kept.txt", Path::new("/work/kept.txt"));
        record("gone.txt", Path::new("/work/gone.txt"));
        fs::set_permissions(fake.path(), fs::Permissions::from_mode(0o300)).unwrap();
        let found = list();
        fs::set_permissions(fake.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let found = found.unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].name, "kept.txt");
        assert_eq!(found[0].size, Some(3));
        assert_eq!(
            found[0].original.as_deref(),
            Some(Path::new("/work/kept.txt"))
        );
        std::env::set_var("ORYN_TRASH_DIR", fake.path().join("missing"));
        assert!(list().is_err());
    }

    #[test]
    fn an_item_that_landed_in_this_trash_gets_its_origin_and_one_elsewhere_does_not() {
        let _guard = crate::trash_view::tests::lock();
        let fake = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        std::env::set_var("ORYN_TRASH_DIR", fake.path());
        std::env::set_var("ORYN_DATA_DIR", data.path());
        set_scope(None);
        fs::write(fake.path().join("a 10.20.30.txt"), "x").unwrap();
        note_landed(
            &fake.path().join("a 10.20.30.txt"),
            Path::new("/work/a.txt"),
        );
        let found = list().unwrap();
        assert_eq!(found[0].name, "a.txt");
        assert_eq!(found[0].original.as_deref(), Some(Path::new("/work/a.txt")));

        fs::write(fake.path().join("b"), "x").unwrap();
        fs::write(other.path().join("b"), "x").unwrap();
        note_landed(&other.path().join("b"), Path::new("/work/b"));
        assert!(list()
            .unwrap()
            .iter()
            .filter(|e| e.name == "b")
            .all(|e| e.original.is_none()));
    }
}
