use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::undo::Change;

pub const LIMIT: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecentKind {
    File,
    Folder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reason {
    Opened,
    Changed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub path: PathBuf,
    pub kind: RecentKind,
    pub at: i64,
    pub reason: Reason,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recent {
    entries: Vec<Entry>,
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

impl Recent {
    pub fn path() -> Option<PathBuf> {
        crate::services::fs_config::data_dir()
            .ok()
            .map(|d| d.join("recent.json"))
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        match serde_json::from_str::<Vec<Entry>>(&text) {
            Ok(mut entries) => {
                entries.sort_by_key(|e| std::cmp::Reverse(e.at));
                entries.truncate(LIMIT);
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

    pub fn push(&mut self, path: &Path, kind: RecentKind, reason: Reason, at: i64) {
        if crate::vfs::is_virtual(path) {
            return;
        }
        self.entries.retain(|e| e.path.as_path() != path);
        let place = self.entries.partition_point(|e| e.at > at);
        self.entries.insert(
            place,
            Entry {
                path: path.to_path_buf(),
                kind,
                at,
                reason,
            },
        );
        self.entries.truncate(LIMIT);
    }

    pub fn note_change(&mut self, change: &Change, at: i64) {
        match change {
            Change::Moved { to, .. } => self.note(to, to.is_dir(), at),
            Change::Copied { dst, .. } => self.note(dst, dst.is_dir(), at),
            Change::Created { path, folder, .. } => self.note(path, *folder, at),
            Change::Linked { link, .. } => self.note(link, link.is_dir(), at),
            Change::Renamed { dir, files, .. } => {
                for (_, new, _) in files {
                    let path = dir.join(new);
                    self.note(&path, path.is_dir(), at);
                }
            }
            #[cfg(not(target_os = "macos"))]
            Change::Trashed { .. } => {}
            Change::EmptyFolder { .. } => {}
            Change::Dated { .. } => {}
        }
    }

    fn note(&mut self, path: &Path, folder: bool, at: i64) {
        let kind = if folder {
            RecentKind::Folder
        } else {
            RecentKind::File
        };
        self.push(path, kind, Reason::Changed, at);
    }

    fn live(&self, kind: RecentKind) -> Vec<Entry> {
        self.entries
            .iter()
            .filter(|e| e.kind == kind && e.path.symlink_metadata().is_ok())
            .cloned()
            .collect()
    }

    pub fn files(&self) -> Vec<Entry> {
        self.live(RecentKind::File)
    }

    pub fn folders(&self) -> Vec<Entry> {
        self.live(RecentKind::Folder)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, name).unwrap();
        path
    }

    fn names(entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .map(|e| e.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn the_newest_file_comes_first() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (touch(dir.path(), "a"), touch(dir.path(), "b"));
        let mut recent = Recent::default();
        recent.push(&a, RecentKind::File, Reason::Opened, 1);
        recent.push(&b, RecentKind::File, Reason::Changed, 2);
        let files = recent.files();
        assert_eq!(names(&files), ["b", "a"]);
        assert_eq!(files[0].reason, Reason::Changed);
        assert_eq!(files[0].at, 2);
    }

    #[test]
    fn pushing_a_known_path_moves_it_to_the_front_without_a_copy() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (touch(dir.path(), "a"), touch(dir.path(), "b"));
        let mut recent = Recent::default();
        recent.push(&a, RecentKind::File, Reason::Opened, 1);
        recent.push(&b, RecentKind::File, Reason::Opened, 2);
        recent.push(&a, RecentKind::File, Reason::Changed, 3);
        assert_eq!(recent.len(), 2);
        let files = recent.files();
        assert_eq!(names(&files), ["a", "b"]);
        assert_eq!(files[0].reason, Reason::Changed);
    }

    #[test]
    fn it_keeps_the_last_200_entries_in_total() {
        let mut recent = Recent::default();
        for n in 0..201 {
            recent.push(
                Path::new(&format!("item{n}")),
                RecentKind::File,
                Reason::Opened,
                n,
            );
        }
        assert_eq!(recent.len(), 200);
        assert_eq!(recent.entries[0].path, Path::new("item200"));
        assert_eq!(recent.entries[199].path, Path::new("item1"));
    }

    #[test]
    fn files_and_folders_are_listed_apart() {
        let dir = tempfile::tempdir().unwrap();
        let file = touch(dir.path(), "a");
        let mut recent = Recent::default();
        recent.push(&file, RecentKind::File, Reason::Opened, 1);
        recent.push(dir.path(), RecentKind::Folder, Reason::Opened, 2);
        assert_eq!(names(&recent.files()), ["a"]);
        assert_eq!(recent.folders().len(), 1);
        assert_eq!(recent.folders()[0].path, dir.path());
    }

    #[test]
    fn a_path_that_no_longer_exists_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (touch(dir.path(), "a"), touch(dir.path(), "b"));
        let mut recent = Recent::default();
        recent.push(&a, RecentKind::File, Reason::Opened, 1);
        recent.push(&b, RecentKind::File, Reason::Opened, 2);
        fs::remove_file(&b).unwrap();
        assert_eq!(names(&recent.files()), ["a"]);
        assert_eq!(recent.len(), 2);
    }

    #[test]
    fn a_server_path_is_never_recorded() {
        let server = crate::services::remote::mount::remote_path("id", "/docs/a.txt");
        let mut recent = Recent::default();
        recent.push(&server, RecentKind::File, Reason::Opened, 1);
        assert!(recent.is_empty());
    }

    #[test]
    fn out_of_order_timestamps_still_list_newest_first_and_the_cap_drops_the_oldest() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b, c) = (
            touch(dir.path(), "a"),
            touch(dir.path(), "b"),
            touch(dir.path(), "c"),
        );
        let mut recent = Recent::default();
        recent.push(&a, RecentKind::File, Reason::Opened, 2000);
        recent.push(&c, RecentKind::File, Reason::Changed, 3000);
        recent.push(&b, RecentKind::File, Reason::Opened, 1000);
        assert_eq!(names(&recent.files()), ["c", "a", "b"]);

        let mut full = Recent::default();
        for n in 1..=200 {
            full.push(
                Path::new(&format!("item{n}")),
                RecentKind::File,
                Reason::Opened,
                n,
            );
        }
        full.push(Path::new("older"), RecentKind::File, Reason::Opened, 0);
        assert_eq!(full.len(), 200);
        assert!(full.entries.iter().all(|e| e.path != Path::new("older")));
        full.push(Path::new("tie"), RecentKind::File, Reason::Opened, 200);
        assert_eq!(full.entries[0].path, Path::new("tie"));
        assert_eq!(full.entries[1].path, Path::new("item200"));
    }

    #[test]
    fn clear_empties_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let mut recent = Recent::default();
        recent.push(&touch(dir.path(), "a"), RecentKind::File, Reason::Opened, 1);
        assert!(!recent.is_empty());
        recent.clear();
        assert!(recent.is_empty());
        assert!(recent.files().is_empty());
    }

    #[test]
    fn a_missing_file_loads_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Recent::load_from(&dir.path().join("recent.json")).is_empty());
    }

    #[test]
    fn a_broken_file_loads_as_empty_and_is_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recent.json");
        fs::write(&path, "{ not json").unwrap();
        assert!(Recent::load_from(&path).is_empty());
        assert!(dir.path().join("recent.json.bad").exists());
        assert!(!path.exists());
    }

    #[test]
    fn a_saved_store_loads_back_the_same_including_the_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("recent.json");
        let mut recent = Recent::default();
        recent.push(Path::new("a"), RecentKind::File, Reason::Opened, 1);
        recent.push(Path::new("b"), RecentKind::Folder, Reason::Changed, 2);
        recent.save_to(&path).unwrap();
        assert_eq!(Recent::load_from(&path), recent);
        assert!(!path.with_extension("json.tmp").exists());
    }

    #[test]
    fn a_file_over_the_cap_keeps_its_newest_entries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recent.json");
        let entries = (0..201)
            .map(|n| Entry {
                path: PathBuf::from(format!("item{n}")),
                kind: RecentKind::File,
                at: n,
                reason: Reason::Opened,
            })
            .collect();
        let recent = Recent { entries };
        recent.save_to(&path).unwrap();
        let loaded = Recent::load_from(&path);
        assert_eq!(loaded.len(), 200);
        assert_eq!(loaded.entries[0].path, Path::new("item200"));
        assert_eq!(loaded.entries[199].path, Path::new("item1"));
    }

    #[test]
    fn changes_are_noted_by_what_they_leave_behind() {
        let dir = tempfile::tempdir().unwrap();
        let (moved, copied, made) = (
            touch(dir.path(), "moved"),
            touch(dir.path(), "copied"),
            touch(dir.path(), "made"),
        );
        let folder = dir.path().join("folder");
        fs::create_dir(&folder).unwrap();
        let changes = [
            Change::Moved {
                from: dir.path().join("old"),
                to: moved,
                stamp: 0,
                case_only: false,
                was: None,
            },
            Change::Copied {
                src: dir.path().join("src"),
                dst: copied,
                src_stamp: 0,
                dst_stamp: 0,
                parked: None,
            },
            Change::Created {
                path: made,
                folder: false,
                stamp: 0,
                content: None,
                parked: None,
            },
            Change::Created {
                path: folder.clone(),
                folder: true,
                stamp: 0,
                content: None,
                parked: None,
            },
            Change::Moved {
                from: dir.path().join("older"),
                to: folder.clone(),
                stamp: 0,
                case_only: false,
                was: None,
            },
            Change::Copied {
                src: dir.path().join("src2"),
                dst: folder,
                src_stamp: 0,
                dst_stamp: 0,
                parked: None,
            },
        ];
        let mut recent = Recent::default();
        for (at, change) in changes.iter().enumerate() {
            recent.note_change(change, at as i64);
        }
        assert_eq!(names(&recent.files()), ["made", "copied", "moved"]);
        assert_eq!(names(&recent.folders()), ["folder"]);
        assert!(recent.files().iter().all(|e| e.reason == Reason::Changed));
    }

    #[test]
    fn a_batch_rename_notes_every_new_name() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "b");
        touch(dir.path(), "d");
        let change = Change::Renamed {
            dir: dir.path().to_path_buf(),
            files: vec![("a".into(), "b".into(), 0), ("c".into(), "d".into(), 0)],
            stranded: Vec::new(),
        };
        let mut recent = Recent::default();
        recent.note_change(&change, 1);
        assert_eq!(names(&recent.files()), ["d", "b"]);
    }

    #[test]
    fn a_changed_date_is_not_noted() {
        let mut recent = Recent::default();
        let at = std::time::UNIX_EPOCH;
        recent.note_change(&Change::dated(Path::new("old"), at, at), 1);
        assert!(recent.is_empty());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_trashed_item_is_not_noted() {
        let mut recent = Recent::default();
        recent.note_change(
            &Change::Trashed {
                path: PathBuf::from("gone"),
                stamp: 0,
                since: 0,
            },
            1,
        );
        assert!(recent.is_empty());
    }
}
