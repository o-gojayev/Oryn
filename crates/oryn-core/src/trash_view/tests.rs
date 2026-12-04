use std::fs;
use std::path::{Path, PathBuf};

use parking_lot::{Mutex, MutexGuard};

use super::*;

static LOCK: Mutex<()> = Mutex::new(());

#[cfg(target_os = "macos")]
pub struct Locked {
    _guard: MutexGuard<'static, ()>,
}

#[cfg(target_os = "macos")]
impl Drop for Locked {
    fn drop(&mut self) {
        super::mac::drop_recorded();
    }
}

#[cfg(target_os = "macos")]
pub fn lock() -> Locked {
    static DATA: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let guard = LOCK.lock();
    let data = DATA.get_or_init(|| tempfile::tempdir().unwrap());
    std::env::set_var("ORYN_DATA_DIR", data.path());
    std::env::remove_var("ORYN_TRASH_DIR");
    Locked { _guard: guard }
}

struct Sandbox {
    _guard: MutexGuard<'static, ()>,
    _tmp: tempfile::TempDir,
    #[cfg(target_os = "macos")]
    _fake: tempfile::TempDir,
    #[cfg(target_os = "macos")]
    _data: tempfile::TempDir,
    dir: PathBuf,
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        set_scope(Some(&self.dir));
        let _ = empty();
        set_scope(None);
    }
}

fn sandbox() -> Sandbox {
    let guard = LOCK.lock();
    let tmp = tempfile::tempdir().unwrap();
    let dir = crate::undo::strip_verbatim(fs::canonicalize(tmp.path()).unwrap());
    #[cfg(target_os = "macos")]
    let (fake, data) = {
        let (fake, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::env::set_var("ORYN_TRASH_DIR", fake.path());
        std::env::set_var("ORYN_DATA_DIR", data.path());
        (fake, data)
    };
    set_scope(Some(&dir));
    Sandbox {
        _guard: guard,
        _tmp: tmp,
        #[cfg(target_os = "macos")]
        _fake: fake,
        #[cfg(target_os = "macos")]
        _data: data,
        dir,
    }
}

fn put(path: &Path) {
    #[cfg(not(target_os = "macos"))]
    trash::delete(path).unwrap();
    #[cfg(target_os = "macos")]
    {
        let mut name = path.file_name().unwrap().to_string_lossy().into_owned();
        while root().join(&name).exists() {
            name.push('_');
        }
        fs::create_dir_all(root()).unwrap();
        fs::rename(path, root().join(&name)).unwrap();
        record(&name, path);
    }
}

fn trashed(path: &Path, content: &str) -> TrashEntry {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
    put(path);
    list()
        .unwrap()
        .into_iter()
        .find(|e| e.original.as_deref().is_some_and(|o| same_path(o, path)))
        .unwrap()
}

fn entry(name: &str, original: Option<&Path>, deleted: i64) -> TrashEntry {
    TrashEntry {
        ident: None,
        id: name.into(),
        name: name.into(),
        original: original.map(Path::to_path_buf),
        deleted,
        size: None,
        is_dir: false,
    }
}

#[test]
fn a_trashed_file_is_listed_with_its_original_place_and_size() {
    let sb = sandbox();
    let file = sb.dir.join("a.txt");
    let found = trashed(&file, "hello");
    assert_eq!(found.name, "a.txt");
    assert_eq!(found.size, Some(5));
    assert!(!found.is_dir);
    assert_eq!(found.folder(), Some(sb.dir.as_path()));
    assert_eq!(found.place(), sb.dir.display().to_string());
    assert!(found.restorable());
    assert!(found.deleted > 0);
    assert!(!file.exists());
}

#[test]
fn a_trashed_folder_is_listed_with_its_entry_count() {
    let sb = sandbox();
    let folder = sb.dir.join("stuff");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("one"), "1").unwrap();
    fs::write(folder.join("two"), "2").unwrap();
    put(&folder);
    let found = list().unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].is_dir);
    assert_eq!(found[0].size, Some(2));
}

#[test]
fn restore_puts_the_same_bytes_back() {
    let sb = sandbox();
    let file = sb.dir.join("a.bin");
    fs::write(&file, [0u8, 1, 2, 255]).unwrap();
    put(&file);
    let items = list().unwrap();
    assert_eq!(clashes(&items), Vec::<String>::new());
    restore(&items, OnClash::Skip).unwrap();
    assert_eq!(fs::read(&file).unwrap(), vec![0u8, 1, 2, 255]);
    assert!(list().unwrap().is_empty());
}

#[test]
fn restore_creates_a_missing_folder() {
    let sb = sandbox();
    let file = sb.dir.join("gone/deep/a.txt");
    let found = trashed(&file, "kept");
    fs::remove_dir_all(sb.dir.join("gone")).unwrap();
    restore(&[found], OnClash::Skip).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "kept");
}

#[test]
fn a_clash_is_reported_by_name() {
    let sb = sandbox();
    let file = sb.dir.join("a.txt");
    let found = trashed(&file, "old");
    fs::write(&file, "new").unwrap();
    assert_eq!(clashes(&[found]), vec!["a.txt".to_string()]);
}

#[test]
fn skip_leaves_the_clashing_item_in_the_trash() {
    let sb = sandbox();
    let file = sb.dir.join("a.txt");
    let found = trashed(&file, "old");
    fs::write(&file, "new").unwrap();
    restore(&[found], OnClash::Skip).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "new");
    assert_eq!(list().unwrap().len(), 1);
}

#[test]
fn replace_swaps_the_existing_item_for_the_trashed_one() {
    let sb = sandbox();
    let file = sb.dir.join("a.txt");
    let found = trashed(&file, "old");
    fs::write(&file, "new").unwrap();
    restore(&[found], OnClash::Replace).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "old");
    assert!(list().unwrap().is_empty());
}

#[test]
fn restore_counts_only_the_items_that_came_back() {
    let sb = sandbox();
    let first = trashed(&sb.dir.join("a.txt"), "1");
    let second = trashed(&sb.dir.join("b.txt"), "2");
    fs::write(sb.dir.join("a.txt"), "taken").unwrap();
    let both = [first.clone(), second.clone()];
    assert_eq!(restore(&both, OnClash::Skip), Ok(1));
    assert_eq!(list().unwrap().len(), 1);
    assert_eq!(restore(&[first], OnClash::Skip), Ok(0));
    assert_eq!(restore(&[], OnClash::Skip), Ok(0));
}

#[test]
fn replace_keeps_the_existing_item_when_the_trashed_one_is_gone() {
    let sb = sandbox();
    let file = sb.dir.join("a.txt");
    let found = trashed(&file, "old");
    fs::write(&file, "new").unwrap();
    purge(std::slice::from_ref(&found)).unwrap();
    assert!(restore(&[found], OnClash::Replace).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "new");
    let names: Vec<_> = fs::read_dir(&sb.dir).unwrap().flatten().collect();
    assert_eq!(names.len(), 1);
}

#[test]
fn replace_leaves_no_backup_behind() {
    let sb = sandbox();
    let folder = sb.dir.join("pics");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("x"), "old").unwrap();
    put(&folder);
    let items = list().unwrap();
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("y"), "new").unwrap();
    assert_eq!(restore(&items, OnClash::Replace), Ok(1));
    assert!(folder.join("x").exists());
    assert!(!folder.join("y").exists());
    assert_eq!(fs::read_dir(&sb.dir).unwrap().count(), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn a_name_that_is_not_utf8_comes_back_byte_for_byte() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let sb = sandbox();
    let file = sb.dir.join(OsStr::from_bytes(b"odd-\xff-name.txt"));
    fs::write(&file, "raw").unwrap();
    put(&file);
    let items = list().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(restore(&items, OnClash::Skip), Ok(1));
    assert_eq!(fs::read_to_string(&file).unwrap(), "raw");
}

#[test]
fn paths_are_compared_by_their_real_parent_even_when_the_item_is_gone() {
    let sb = sandbox();
    fs::create_dir(sb.dir.join("sub")).unwrap();
    let plain = sb.dir.join("a.txt");
    let roundabout = sb.dir.join("sub").join("..").join("a.txt");
    assert_eq!(normalized(&roundabout), plain);
    assert!(same_path(&roundabout, &plain));
    assert!(!same_path(&plain, &sb.dir.join("b.txt")));
    let missing = sb.dir.join("nope/a.txt");
    assert_eq!(normalized(&missing), missing);
    assert_eq!(normalized(Path::new("")), Path::new(""));
}

#[test]
fn purge_and_empty_say_how_many_items_they_removed() {
    let sb = sandbox();
    let first = trashed(&sb.dir.join("a.txt"), "1");
    trashed(&sb.dir.join("b.txt"), "2");
    trashed(&sb.dir.join("c.txt"), "3");
    assert_eq!(purge(&[first]), Ok(1));
    assert_eq!(empty(), Ok(2));
    assert_eq!(empty(), Ok(0));
}

#[test]
fn keep_both_restores_under_a_free_name() {
    let sb = sandbox();
    let file = sb.dir.join("a.txt");
    let found = trashed(&file, "old");
    fs::write(&file, "new").unwrap();
    restore(&[found], OnClash::KeepBoth).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "new");
    assert_eq!(fs::read_to_string(sb.dir.join("a (2).txt")).unwrap(), "old");
    assert!(list().unwrap().is_empty());
}

#[test]
fn keep_both_numbers_a_folder_without_an_extension_split() {
    let sb = sandbox();
    let folder = sb.dir.join("pics.v1");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("x"), "x").unwrap();
    put(&folder);
    let items = list().unwrap();
    fs::create_dir_all(&folder).unwrap();
    restore(&items, OnClash::KeepBoth).unwrap();
    assert!(sb.dir.join("pics.v1 (2)/x").exists());
}

#[test]
fn replace_never_swaps_out_an_item_restored_earlier_in_the_same_call() {
    let sb = sandbox();
    let file = sb.dir.join("a.txt");
    trashed(&file, "one");
    trashed(&file, "two");
    let items = list().unwrap();
    assert_eq!(items.len(), 2);
    fs::write(&file, "new").unwrap();
    assert_eq!(restore(&items, OnClash::Replace), Ok(2));
    let mut texts: Vec<String> = fs::read_dir(&sb.dir)
        .unwrap()
        .map(|e| fs::read_to_string(e.unwrap().path()).unwrap())
        .collect();
    texts.sort();
    assert_eq!(texts, ["one", "two"]);
    assert!(list().unwrap().is_empty());
}

#[test]
fn purge_removes_an_item_for_good() {
    let sb = sandbox();
    let found = trashed(&sb.dir.join("a.txt"), "x");
    purge(std::slice::from_ref(&found)).unwrap();
    assert!(list().unwrap().is_empty());
    assert!(restore(&[found], OnClash::Skip).is_err());
    assert!(!sb.dir.join("a.txt").exists());
}

#[test]
fn empty_purges_only_what_the_scope_allows() {
    let sb = sandbox();
    let inside = sb.dir.join("in/a.txt");
    let outside = sb.dir.join("out/b.txt");
    trashed(&inside, "a");
    trashed(&outside, "b");
    set_scope(Some(&sb.dir.join("in")));
    empty().unwrap();
    assert!(list().unwrap().is_empty());
    set_scope(Some(&sb.dir.join("out")));
    let left = list().unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].name, "b.txt");
    empty().unwrap();
    assert!(list().unwrap().is_empty());
}

#[test]
fn actions_ignore_entries_outside_the_scope() {
    let sb = sandbox();
    let stranger = entry("x", Some(Path::new("/nowhere/x")), 1);
    let nameless = entry("y", None, 1);
    assert!(clashes(std::slice::from_ref(&stranger)).is_empty());
    restore(&[stranger.clone(), nameless.clone()], OnClash::Replace).unwrap();
    purge(&[stranger, nameless]).unwrap();
    assert!(list().unwrap().is_empty());
    drop(sb);
}

#[test]
fn an_unknown_origin_cannot_be_restored() {
    let sb = sandbox();
    set_scope(None);
    let nameless = entry("y", None, 1);
    assert!(!nameless.restorable());
    assert_eq!(nameless.folder(), None);
    assert_eq!(nameless.place(), UNKNOWN_ORIGIN);
    assert_eq!(
        restore(&[nameless], OnClash::Skip),
        Err(UNKNOWN_ORIGIN.to_string())
    );
    drop(sb);
}

#[test]
fn the_newest_deletion_comes_first_then_by_name() {
    let mut items = vec![
        entry("b", None, 5),
        entry("a", None, 5),
        entry("old", None, 1),
        entry("new", None, 9),
    ];
    newest_first(&mut items);
    let names: Vec<_> = items.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["new", "a", "b", "old"]);
}

#[test]
fn scope_matches_folders_not_name_prefixes() {
    let sb = sandbox();
    let near = sb.dir.with_file_name(format!(
        "{}-sibling",
        sb.dir.file_name().unwrap().to_string_lossy()
    ));
    assert!(in_scope(&entry("x", Some(&sb.dir.join("x")), 1)));
    assert!(!in_scope(&entry("x", Some(&near.join("x")), 1)));
}

#[test]
fn sizes_read_as_bytes_for_files_and_entries_for_folders() {
    let mut item = entry("x", None, 1);
    assert_eq!(item.size_text(), "");
    item.size = Some(2048);
    assert_eq!(item.size_text(), "2 kB");
    item.is_dir = true;
    item.size = Some(1);
    assert_eq!(item.size_text(), "1 item");
    item.size = Some(3);
    assert_eq!(item.size_text(), "3 items");
}

#[test]
fn a_deletion_time_reads_as_a_date_and_a_missing_one_as_blank() {
    let mut item = entry("x", None, 86_400 * 400);
    assert!(item.deleted_text().contains("1971"));
    item.deleted = -1;
    assert_eq!(item.deleted_text(), "");
    item.deleted = 0;
    assert_eq!(item.deleted_text(), "");
}

#[test]
fn a_scope_that_does_not_exist_is_kept_as_given() {
    let _sb = sandbox();
    let ghost = Path::new("/no/such/place");
    set_scope(Some(ghost));
    assert!(in_scope(&entry("x", Some(&ghost.join("x")), 1)));
    assert!(!in_scope(&entry("x", Some(Path::new("/elsewhere/x")), 1)));
}
