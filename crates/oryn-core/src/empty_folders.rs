use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use walkdir::WalkDir;

use crate::services::fs_delete::delete_path;
use crate::undo::Change;

const SYSTEM_FILES: [&str; 3] = [".DS_Store", "Thumbs.db", "desktop.ini"];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Scan {
    pub empty: Vec<PathBuf>,
    pub skipped: Vec<PathBuf>,
    pub stopped: bool,
}

#[derive(Debug, Default)]
pub struct Trashed {
    pub done: Vec<PathBuf>,
    pub changes: Vec<Change>,
    pub kept: Vec<PathBuf>,
    pub failed: Vec<(PathBuf, String)>,
}

fn is_system_file(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy();
    SYSTEM_FILES.iter().any(|s| s.eq_ignore_ascii_case(&name))
}

fn deepest_first(paths: &mut [PathBuf]) {
    paths.sort_by(|a, b| {
        b.components()
            .count()
            .cmp(&a.components().count())
            .then_with(|| a.cmp(b))
    });
}

pub fn scan(
    roots: &[PathBuf],
    ignore_system: bool,
    stop: &AtomicBool,
    count: &AtomicUsize,
) -> Scan {
    let mut found = Scan::default();
    let mut empty = HashSet::new();
    let mut skipped = HashSet::new();
    for root in roots {
        let mut occupied: HashSet<PathBuf> = HashSet::new();
        for step in WalkDir::new(root).follow_links(false).contents_first(true) {
            if stop.load(Ordering::Relaxed) {
                found.stopped = true;
                break;
            }
            let entry = match step {
                Ok(entry) => entry,
                Err(err) => {
                    for path in err.path() {
                        occupied.insert(path.to_path_buf());
                        skipped.insert(path.to_path_buf());
                    }
                    continue;
                }
            };
            let path = entry.path();
            let hollow = if entry.file_type().is_dir() {
                count.fetch_add(1, Ordering::Relaxed);
                !occupied.remove(path)
            } else {
                ignore_system && is_system_file(entry.file_name())
            };
            if hollow && entry.file_type().is_dir() && entry.depth() > 0 {
                empty.insert(path.to_path_buf());
            }
            if !hollow {
                occupied.extend(path.parent().map(Path::to_path_buf));
            }
        }
        if found.stopped {
            break;
        }
    }
    found.empty = empty.into_iter().collect();
    deepest_first(&mut found.empty);
    found.skipped = skipped.into_iter().collect();
    found.skipped.sort();
    found
}

fn holds_only_system_files(path: &Path, ignore_system: bool) -> std::io::Result<bool> {
    for entry in fs::read_dir(path)? {
        if !(ignore_system && is_system_file(&entry?.file_name())) {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn trash(paths: &[PathBuf], ignore_system: bool) -> Trashed {
    let mut ordered = paths.to_vec();
    deepest_first(&mut ordered);
    let mut out = Trashed::default();
    for path in ordered {
        match holds_only_system_files(&path, ignore_system) {
            Ok(true) => {}
            Ok(false) => {
                out.kept.push(path);
                continue;
            }
            Err(e) => {
                out.failed.push((path, e.to_string()));
                continue;
            }
        }
        match delete_path(&path.to_string_lossy(), true, None) {
            Ok(()) => {
                out.changes.push(Change::emptied(&path));
                out.done.push(path);
            }
            Err(e) => out.failed.push((path, e.to_string())),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::Ordering;

    fn run(roots: &[PathBuf], ignore_system: bool) -> Scan {
        scan(
            roots,
            ignore_system,
            &AtomicBool::new(false),
            &AtomicUsize::new(0),
        )
    }

    fn names(root: &Path, scan: &Scan) -> Vec<String> {
        scan.empty
            .iter()
            .map(|p| {
                p.strip_prefix(root)
                    .unwrap()
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/")
            })
            .collect()
    }

    fn tree() -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        fs::create_dir_all(r.join("nested/inner/deep")).unwrap();
        fs::create_dir_all(r.join("full")).unwrap();
        fs::write(r.join("full/photo.jpg"), "x").unwrap();
        fs::create_dir_all(r.join("junk")).unwrap();
        fs::write(r.join("junk/.DS_Store"), "x").unwrap();
        fs::create_dir_all(r.join("lone")).unwrap();
        t
    }

    #[test]
    fn nested_empty_folders_are_all_listed_deepest_first() {
        let t = tree();
        let found = run(&[t.path().to_path_buf()], true);
        assert_eq!(
            names(t.path(), &found),
            [
                "nested/inner/deep",
                "nested/inner",
                "junk",
                "lone",
                "nested"
            ]
        );
        assert!(found.skipped.is_empty() && !found.stopped);
    }

    #[test]
    fn system_files_keep_a_folder_when_the_option_is_off() {
        let t = tree();
        let found = run(&[t.path().to_path_buf()], false);
        assert_eq!(
            names(t.path(), &found),
            ["nested/inner/deep", "nested/inner", "lone", "nested"]
        );
    }

    #[test]
    fn thumbs_db_and_desktop_ini_count_as_system_files() {
        let t = tempfile::tempdir().unwrap();
        for (dir, file) in [("a", "Thumbs.db"), ("b", "desktop.ini"), ("c", "THUMBS.DB")] {
            fs::create_dir(t.path().join(dir)).unwrap();
            fs::write(t.path().join(dir).join(file), "x").unwrap();
        }
        fs::create_dir(t.path().join("d")).unwrap();
        fs::write(t.path().join("d").join("notes.ini"), "x").unwrap();
        let on = run(&[t.path().to_path_buf()], true);
        assert_eq!(names(t.path(), &on), ["a", "b", "c"]);
        assert!(run(&[t.path().to_path_buf()], false).empty.is_empty());
    }

    #[test]
    fn the_root_is_never_listed_even_when_empty() {
        let t = tempfile::tempdir().unwrap();
        assert!(run(&[t.path().to_path_buf()], true).empty.is_empty());
    }

    #[test]
    fn several_roots_are_scanned_and_overlaps_are_listed_once() {
        let t = tree();
        let r = t.path();
        let found = run(
            &[r.join("nested"), r.join("nested/inner"), r.join("lone")],
            true,
        );
        assert_eq!(names(r, &found), ["nested/inner/deep", "nested/inner"]);
    }

    #[test]
    fn a_file_root_is_ignored() {
        let t = tree();
        let file = t.path().join("full/photo.jpg");
        assert!(run(&[file], true).empty.is_empty());
    }

    #[test]
    fn the_count_follows_every_folder_seen() {
        let t = tree();
        let count = AtomicUsize::new(0);
        scan(
            &[t.path().to_path_buf()],
            true,
            &AtomicBool::new(false),
            &count,
        );
        assert_eq!(count.load(Ordering::Relaxed), 7);
    }

    #[test]
    fn a_stop_request_ends_the_scan_early() {
        let t = tree();
        let stop = AtomicBool::new(true);
        let found = scan(&[t.path().to_path_buf()], true, &stop, &AtomicUsize::new(0));
        assert!(found.stopped && found.empty.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_folder_is_not_followed_and_keeps_its_parent() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        fs::create_dir_all(r.join("elsewhere/hollow")).unwrap();
        fs::create_dir(r.join("holder")).unwrap();
        std::os::unix::fs::symlink(r.join("elsewhere"), r.join("holder/link")).unwrap();
        let found = run(&[r.join("holder")], true);
        assert!(found.empty.is_empty());
        let all = run(&[r.to_path_buf()], true);
        assert_eq!(names(r, &all), ["elsewhere/hollow", "elsewhere"]);
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_folder_is_skipped_and_keeps_its_parents() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        fs::create_dir_all(r.join("outer/locked")).unwrap();
        fs::create_dir(r.join("free")).unwrap();
        fs::set_permissions(r.join("outer/locked"), fs::Permissions::from_mode(0o000)).unwrap();
        let readable = fs::read_dir(r.join("outer/locked")).is_ok();
        let found = run(&[r.to_path_buf()], true);
        fs::set_permissions(r.join("outer/locked"), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(readable || names(r, &found) == ["free"]);
        assert!(readable || found.skipped == [r.join("outer/locked")]);
    }

    #[cfg(unix)]
    #[test]
    fn trash_reports_a_folder_the_system_cannot_move() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        fs::create_dir_all(r.join("fixed/oryn-pinned")).unwrap();
        fs::set_permissions(r.join("fixed"), fs::Permissions::from_mode(0o555)).unwrap();
        let writable = fs::File::create(r.join("fixed/probe")).is_ok();
        let out = trash(&[r.join("fixed/oryn-pinned")], true);
        fs::set_permissions(r.join("fixed"), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(writable || out.failed.len() == 1);
        assert!(writable || out.changes.is_empty());
    }

    #[test]
    fn trash_keeps_a_folder_that_gained_a_file_and_one_that_holds_a_kept_folder() {
        let t = tree();
        let r = t.path();
        fs::write(r.join("lone/late.txt"), "x").unwrap();
        let out = trash(
            &[
                r.join("lone"),
                r.join("nested"),
                r.join("nested/inner/deep"),
            ],
            true,
        );
        assert_eq!(out.kept, [r.join("lone"), r.join("nested")]);
        assert!(r.join("lone/late.txt").is_file());
        assert!(r.join("nested/inner").is_dir() && !r.join("nested/inner/deep").exists());
        assert_eq!(out.done, [r.join("nested/inner/deep")]);
        assert_eq!(out.changes.len(), 1);
        assert!(out.failed.is_empty());
    }

    #[test]
    fn trash_refuses_a_folder_with_system_files_when_the_option_is_off() {
        let t = tree();
        let out = trash(&[t.path().join("junk")], false);
        assert_eq!(out.kept, [t.path().join("junk")]);
        assert!(t.path().join("junk/.DS_Store").is_file());
    }

    #[test]
    fn trash_reports_a_folder_that_is_gone() {
        let t = tempfile::tempdir().unwrap();
        let out = trash(&[t.path().join("missing")], true);
        assert_eq!(out.failed.len(), 1);
        assert!(out.changes.is_empty() && out.kept.is_empty());
    }
}
