use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use walkdir::WalkDir;

use crate::batch::Progress;
use crate::services::fs_delete::delete_path;
use crate::services::fs_transfer::{copy, move_path, OverwritePolicy, TransferOut};

const LIMIT: usize = 200;

pub fn stamp(path: &Path) -> Option<u64> {
    path.symlink_metadata().ok()?;
    let mut hasher = DefaultHasher::new();
    for entry in WalkDir::new(path)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .flatten()
    {
        let meta = entry.metadata().ok()?;
        entry
            .path()
            .strip_prefix(path)
            .unwrap_or(entry.path())
            .hash(&mut hasher);
        meta.is_dir().hash(&mut hasher);
        meta.len().hash(&mut hasher);
        meta.modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .hash(&mut hasher);
    }
    Some(hasher.finish())
}

#[cfg(not(target_os = "macos"))]
fn now_secs() -> i64 {
    let secs = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    secs - 2
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn expect_stamp(path: &Path, want: u64) -> Result<(), String> {
    if stamp(path) == Some(want) {
        return Ok(());
    }
    Err(format!(
        "\u{201c}{}\u{201d} was changed after this operation. Nothing was changed.",
        name_of(path)
    ))
}

fn expect_free(path: &Path) -> Result<(), String> {
    check_free(path, path.symlink_metadata().map(drop))
}

fn check_free(path: &Path, found: std::io::Result<()>) -> Result<(), String> {
    match found {
        Ok(()) => Err(format!(
            "\u{201c}{}\u{201d} is in the way. Nothing was changed.",
            name_of(path)
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!(
            "Could not check \u{201c}{}\u{201d}: {e}. Nothing was changed.",
            name_of(path)
        )),
    }
}

fn stamp_now(path: &Path) -> Result<u64, String> {
    stamp(path).ok_or_else(|| format!("\u{201c}{}\u{201d} is missing.", name_of(path)))
}

fn engine(out: TransferOut) -> Result<(), String> {
    match out.ok {
        true => Ok(()),
        false => Err(out.error.unwrap_or_else(|| "failed".into())),
    }
}

fn listed(path: &Path) -> bool {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return false;
    };
    fs::read_dir(parent).is_ok_and(|dir| dir.flatten().any(|e| e.file_name() == name))
}

fn is_case_alias(from: &Path, to: &Path) -> bool {
    from.to_string_lossy().to_lowercase() == to.to_string_lossy().to_lowercase()
        && from.symlink_metadata().is_ok()
        && !listed(from)
}

fn move_to(from: &Path, to: &Path) -> Result<(), String> {
    if is_case_alias(to, from) {
        return fs::rename(from, to).map_err(|e| e.to_string());
    }
    let out = move_path(&Progress::default(), from, to, OverwritePolicy::Skip);
    if out.src_kept == Some(true) {
        return Err(format!("\u{201c}{}\u{201d} is in the way.", name_of(to)));
    }
    engine(out)
}

fn copy_to(src: &Path, dst: &Path) -> Result<(), String> {
    engine(copy(&Progress::default(), src, dst, OverwritePolicy::Skip))
}

fn remove(path: &Path, use_trash: bool) -> Result<(), String> {
    delete_path(&path.to_string_lossy(), use_trash, None).map_err(|e| e.to_string())
}

#[cfg(not(target_os = "macos"))]
fn not_in_trash(path: &Path) -> String {
    format!(
        "\u{201c}{}\u{201d} is no longer in the Trash, so undo stopped.",
        name_of(path)
    )
}

#[cfg(not(target_os = "macos"))]
fn find_in_trash(path: &Path, since: i64) -> Result<trash::TrashItem, String> {
    trash::os_limited::list()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|i| i.original_path() == path && i.time_deleted >= since)
        .max_by_key(|i| i.time_deleted)
        .ok_or_else(|| not_in_trash(path))
}

#[cfg(not(target_os = "macos"))]
fn trash_present(path: &Path, since: i64) -> Result<(), String> {
    find_in_trash(path, since).map(drop)
}

#[cfg(not(target_os = "macos"))]
fn trash_restore(path: &Path, since: i64) -> Result<(), String> {
    let item = find_in_trash(path, since)?;
    trash::os_limited::restore_all([item]).map_err(|e| e.to_string())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Moved {
        from: PathBuf,
        to: PathBuf,
        stamp: u64,
    },
    Copied {
        src: PathBuf,
        dst: PathBuf,
        src_stamp: u64,
        dst_stamp: u64,
    },
    Created {
        path: PathBuf,
        folder: bool,
        stamp: u64,
    },
    #[cfg(not(target_os = "macos"))]
    Trashed {
        path: PathBuf,
        stamp: u64,
        since: i64,
    },
}

impl Change {
    pub fn moved(from: &Path, to: &Path) -> Option<Change> {
        let stamp = stamp(to)?;
        Some(Change::Moved {
            from: from.to_path_buf(),
            to: to.to_path_buf(),
            stamp,
        })
    }

    pub fn copied(src: &Path, dst: &Path) -> Option<Change> {
        let src_stamp = stamp(src)?;
        let dst_stamp = stamp(dst)?;
        Some(Change::Copied {
            src: src.to_path_buf(),
            dst: dst.to_path_buf(),
            src_stamp,
            dst_stamp,
        })
    }

    pub fn created(path: &Path, folder: bool) -> Option<Change> {
        let stamp = stamp(path)?;
        Some(Change::Created {
            path: path.to_path_buf(),
            folder,
            stamp,
        })
    }

    #[cfg(target_os = "macos")]
    pub fn trashed(_path: &Path) -> Option<Change> {
        None
    }

    #[cfg(not(target_os = "macos"))]
    pub fn trashed(path: &Path) -> Option<Change> {
        let stamp = stamp(path)?;
        Some(Change::Trashed {
            path: path.to_path_buf(),
            stamp,
            since: now_secs(),
        })
    }

    fn undo_check(&self) -> Result<(), String> {
        match self {
            Change::Moved { from, to, stamp } => {
                expect_stamp(to, *stamp)?;
                if is_case_alias(from, to) {
                    return Ok(());
                }
                expect_free(from)
            }
            Change::Copied { dst, dst_stamp, .. } => expect_stamp(dst, *dst_stamp),
            Change::Created { path, stamp, .. } => expect_stamp(path, *stamp),
            #[cfg(not(target_os = "macos"))]
            Change::Trashed { path, since, .. } => {
                expect_free(path)?;
                trash_present(path, *since)
            }
        }
    }

    fn undo_act(&mut self) -> Result<(), String> {
        match self {
            Change::Moved { from, to, stamp } => {
                move_to(to, from)?;
                *stamp = stamp_now(from)?;
            }
            Change::Copied { dst, .. } => remove(dst, false)?,
            Change::Created { path, .. } => remove(path, false)?,
            #[cfg(not(target_os = "macos"))]
            Change::Trashed { path, since, .. } => trash_restore(path, *since)?,
        }
        Ok(())
    }

    fn redo_check(&self) -> Result<(), String> {
        match self {
            Change::Moved { from, stamp, .. } => expect_stamp(from, *stamp),
            Change::Copied {
                src,
                dst,
                src_stamp,
                ..
            } => {
                expect_stamp(src, *src_stamp)?;
                expect_free(dst)
            }
            Change::Created { path, .. } => expect_free(path),
            #[cfg(not(target_os = "macos"))]
            Change::Trashed { path, stamp, .. } => expect_stamp(path, *stamp),
        }
    }

    fn redo_act(&mut self) -> Result<(), String> {
        match self {
            Change::Moved { from, to, stamp } => {
                move_to(from, to)?;
                *stamp = stamp_now(to)?;
            }
            Change::Copied {
                src,
                dst,
                dst_stamp,
                ..
            } => {
                copy_to(src, dst)?;
                *dst_stamp = stamp_now(dst)?;
            }
            Change::Created {
                path,
                folder,
                stamp,
            } => {
                if *folder {
                    fs::create_dir(&*path).map_err(|e| e.to_string())?;
                } else {
                    fs::File::create_new(&*path).map_err(|e| e.to_string())?;
                }
                *stamp = stamp_now(path)?;
            }
            #[cfg(not(target_os = "macos"))]
            Change::Trashed { path, since, .. } => {
                *since = now_secs();
                remove(path, true)?;
            }
        }
        Ok(())
    }
}

fn apply(changes: &mut [Change], undo: bool) -> Result<(), String> {
    let order: Vec<usize> = if undo {
        (0..changes.len()).rev().collect()
    } else {
        (0..changes.len()).collect()
    };
    type Step = fn(&mut Change) -> Result<(), String>;
    let (act, back): (Step, Step) = if undo {
        (Change::undo_act, Change::redo_act)
    } else {
        (Change::redo_act, Change::undo_act)
    };
    for (n, &i) in order.iter().enumerate() {
        if let Err(e) = act(&mut changes[i]) {
            let failed: Vec<String> = order[..n]
                .iter()
                .rev()
                .filter_map(|&j| back(&mut changes[j]).err())
                .collect();
            return Err(match failed.is_empty() {
                true => e,
                false => format!("{e} Putting things back also failed: {}", failed.join(" ")),
            });
        }
    }
    Ok(())
}

#[derive(Clone, Debug)]
struct Entry {
    label: String,
    changes: Vec<Change>,
}

#[derive(Debug, Default)]
pub struct Journal {
    done: Vec<Entry>,
    undone: Vec<Entry>,
}

impl Journal {
    pub fn record(&mut self, label: impl Into<String>, changes: Vec<Change>) {
        if changes.is_empty() {
            return;
        }
        self.done.push(Entry {
            label: label.into(),
            changes,
        });
        if self.done.len() > LIMIT {
            self.done.remove(0);
        }
        self.undone.clear();
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.done.last().map(|e| e.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.undone.last().map(|e| e.label.as_str())
    }

    pub fn undo(&mut self) -> Result<String, String> {
        let last = self.done.last().ok_or("Nothing to undo.")?;
        last.changes.iter().try_for_each(Change::undo_check)?;
        let mut entry = self.done.pop().ok_or("Nothing to undo.")?;
        match apply(&mut entry.changes, true) {
            Ok(()) => {
                let text = format!("Undid {}.", entry.label);
                self.undone.push(entry);
                Ok(text)
            }
            Err(e) => {
                self.done.push(entry);
                Err(e)
            }
        }
    }

    pub fn redo(&mut self) -> Result<String, String> {
        let last = self.undone.last().ok_or("Nothing to redo.")?;
        last.changes.iter().try_for_each(Change::redo_check)?;
        let mut entry = self.undone.pop().ok_or("Nothing to redo.")?;
        match apply(&mut entry.changes, false) {
            Ok(()) => {
                let text = format!("Redid {}.", entry.label);
                self.done.push(entry);
                Ok(text)
            }
            Err(e) => {
                self.undone.push(entry);
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn move_undo_redo_round_trips_and_keeps_the_label() {
        let t = tmp();
        let (a, b) = (t.path().join("a.txt"), t.path().join("b.txt"));
        fs::write(&a, "one").unwrap();
        fs::rename(&a, &b).unwrap();
        let mut j = Journal::default();
        j.record("Rename \"a.txt\"", vec![Change::moved(&a, &b).unwrap()]);
        assert_eq!(j.undo_label(), Some("Rename \"a.txt\""));
        assert_eq!(j.undo().unwrap(), "Undid Rename \"a.txt\".");
        assert!(a.is_file() && !b.exists());
        assert_eq!(j.redo_label(), Some("Rename \"a.txt\""));
        assert_eq!(j.redo().unwrap(), "Redid Rename \"a.txt\".");
        assert!(b.is_file() && !a.exists());
    }

    #[test]
    fn a_case_only_rename_undoes_to_the_old_name() {
        let t = tmp();
        let (a, upper) = (t.path().join("case.txt"), t.path().join("Case.txt"));
        fs::write(&a, "c").unwrap();
        fs::rename(&a, &upper).unwrap();
        let mut j = Journal::default();
        j.record(
            "Rename \"case.txt\"",
            vec![Change::moved(&a, &upper).unwrap()],
        );
        j.undo().unwrap();
        assert_eq!(fs::read_to_string(&a).unwrap(), "c");
        let names: Vec<_> = fs::read_dir(t.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["case.txt".to_string()]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_case_only_rename_does_not_undo_over_a_new_file_with_the_old_name() {
        let t = tmp();
        let (old, new) = (t.path().join("Foo.txt"), t.path().join("foo.txt"));
        fs::write(&old, "first").unwrap();
        fs::rename(&old, &new).unwrap();
        let mut j = Journal::default();
        j.record("Rename", vec![Change::moved(&old, &new).unwrap()]);
        fs::write(&old, "second").unwrap();
        assert!(j.undo().unwrap_err().contains("in the way"));
        assert_eq!(fs::read_to_string(&old).unwrap(), "second");
        assert_eq!(fs::read_to_string(&new).unwrap(), "first");
    }

    #[test]
    fn a_move_back_never_replaces_a_name_that_appeared_meanwhile() {
        let t = tmp();
        let (a, b) = (t.path().join("a.txt"), t.path().join("b.txt"));
        fs::write(&a, "newcomer").unwrap();
        fs::write(&b, "moved").unwrap();
        let err = move_to(&b, &a).unwrap_err();
        assert!(err.contains("a.txt") && err.contains("in the way"), "{err}");
        assert_eq!(fs::read_to_string(&a).unwrap(), "newcomer");
        assert_eq!(fs::read_to_string(&b).unwrap(), "moved");
    }

    #[test]
    fn only_a_missing_path_counts_as_free() {
        let p = Path::new("x.txt");
        assert!(check_free(p, Err(std::io::ErrorKind::NotFound.into())).is_ok());
        assert!(check_free(p, Ok(())).unwrap_err().contains("in the way"));
        let err = check_free(p, Err(std::io::ErrorKind::PermissionDenied.into())).unwrap_err();
        assert!(
            err.contains("Could not check") && err.contains("x.txt"),
            "{err}"
        );
    }

    #[test]
    fn a_failed_step_puts_back_what_the_entry_already_did_on_undo() {
        let t = tmp();
        let (a, b) = (t.path().join("a.txt"), t.path().join("b.txt"));
        fs::write(&b, "one").unwrap();
        let bad = Change::moved(&t.path().join("gone/x.txt"), &b).unwrap();
        let good = Change::Moved {
            from: a.clone(),
            to: b.clone(),
            stamp: stamp(&b).unwrap(),
        };
        let c = t.path().join("c.txt");
        fs::write(&c, "two").unwrap();
        let good_two = Change::Moved {
            from: t.path().join("c-old.txt"),
            to: c.clone(),
            stamp: stamp(&c).unwrap(),
        };
        let mut j = Journal::default();
        j.record("Move of 2 items", vec![bad, good_two, good]);
        assert!(j.undo().is_err());
        assert_eq!(fs::read_to_string(&b).unwrap(), "one");
        assert_eq!(fs::read_to_string(&c).unwrap(), "two");
        assert!(!a.exists() && !t.path().join("c-old.txt").exists());
        assert_eq!(j.undo_label(), Some("Move of 2 items"));
    }

    #[test]
    fn a_failed_step_puts_back_what_the_entry_already_did_on_redo() {
        let t = tmp();
        let (a, b) = (t.path().join("a.txt"), t.path().join("b.txt"));
        fs::write(&a, "one").unwrap();
        let sub = t.path().join("sub");
        fs::create_dir(&sub).unwrap();
        let (c, d) = (t.path().join("c.txt"), sub.join("d.txt"));
        fs::write(&c, "two").unwrap();
        fs::rename(&a, &b).unwrap();
        fs::rename(&c, &d).unwrap();
        let mut j = Journal::default();
        j.record(
            "Move of 2 items",
            vec![
                Change::moved(&a, &b).unwrap(),
                Change::moved(&c, &d).unwrap(),
            ],
        );
        j.undo().unwrap();
        fs::remove_dir(&sub).unwrap();
        fs::write(&sub, "a file, not a folder").unwrap();
        assert!(j.redo().is_err());
        assert_eq!(fs::read_to_string(&a).unwrap(), "one");
        assert_eq!(fs::read_to_string(&c).unwrap(), "two");
        assert!(!b.exists());
        assert_eq!(j.redo_label(), Some("Move of 2 items"));
    }

    #[test]
    fn both_errors_are_reported_when_putting_things_back_fails_too() {
        let t = tmp();
        let (gone_src, dst) = (t.path().join("gone.txt"), t.path().join("copy.txt"));
        fs::write(&dst, "copy").unwrap();
        let b = t.path().join("b.txt");
        fs::write(&b, "one").unwrap();
        let first = Change::moved(&t.path().join("nowhere/x.txt"), &b).unwrap();
        let second = Change::Copied {
            src: gone_src,
            dst: dst.clone(),
            src_stamp: 0,
            dst_stamp: stamp(&dst).unwrap(),
        };
        let mut j = Journal::default();
        j.record("Mixed", vec![first, second]);
        let err = j.undo().unwrap_err();
        assert!(err.contains("Putting things back also failed"), "{err}");
        assert_eq!(j.undo_label(), Some("Mixed"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_move_to_trash_is_not_recorded_on_macos() {
        let t = tmp();
        let file = t.path().join("f.txt");
        fs::write(&file, "x").unwrap();
        assert_eq!(Change::trashed(&file), None);
    }

    #[test]
    fn undo_stops_when_the_moved_file_was_edited_or_the_name_is_taken() {
        let t = tmp();
        let (a, b) = (t.path().join("a.txt"), t.path().join("b.txt"));
        fs::write(&a, "one").unwrap();
        fs::rename(&a, &b).unwrap();
        let mut j = Journal::default();
        j.record("Move of 1 item", vec![Change::moved(&a, &b).unwrap()]);
        fs::write(&b, "edited, longer").unwrap();
        let err = j.undo().unwrap_err();
        assert!(err.contains("changed"), "{err}");
        assert_eq!(fs::read_to_string(&b).unwrap(), "edited, longer");
        assert!(!a.exists());
        assert_eq!(j.undo_label(), Some("Move of 1 item"));

        let (c, d) = (t.path().join("c.txt"), t.path().join("d.txt"));
        fs::write(&c, "two").unwrap();
        fs::rename(&c, &d).unwrap();
        let mut taken = Journal::default();
        taken.record("Move of 1 item", vec![Change::moved(&c, &d).unwrap()]);
        fs::write(&c, "taken").unwrap();
        let err = taken.undo().unwrap_err();
        assert!(err.contains("in the way"), "{err}");
        assert_eq!(fs::read_to_string(&c).unwrap(), "taken");
        assert_eq!(fs::read_to_string(&d).unwrap(), "two");
    }

    #[test]
    fn a_failed_move_back_keeps_the_entry_for_a_retry() {
        let t = tmp();
        let (a, b) = (t.path().join("a.txt"), t.path().join("b.txt"));
        fs::write(&b, "one").unwrap();
        let mut j = Journal::default();
        let change = Change::moved(&t.path().join("gone/a.txt"), &b).unwrap();
        j.record("Move of 1 item", vec![change]);
        assert!(j.undo().is_err());
        assert_eq!(j.undo_label(), Some("Move of 1 item"));
        assert!(b.is_file() && !a.exists());
    }

    #[test]
    fn copy_undo_removes_the_copy_and_redo_makes_it_again() {
        let t = tmp();
        let (src, dst) = (t.path().join("src.txt"), t.path().join("copy.txt"));
        fs::write(&src, "data").unwrap();
        fs::copy(&src, &dst).unwrap();
        let mut j = Journal::default();
        j.record("Copy of 1 item", vec![Change::copied(&src, &dst).unwrap()]);
        j.undo().unwrap();
        assert!(!dst.exists() && src.is_file());
        j.redo().unwrap();
        assert_eq!(fs::read_to_string(&dst).unwrap(), "data");
    }

    #[test]
    fn redo_of_a_copy_stops_when_the_source_changed_or_the_copy_is_back() {
        let t = tmp();
        let (src, dst) = (t.path().join("src.txt"), t.path().join("copy.txt"));
        fs::write(&src, "data").unwrap();
        fs::copy(&src, &dst).unwrap();
        let mut j = Journal::default();
        j.record("Copy of 1 item", vec![Change::copied(&src, &dst).unwrap()]);
        j.undo().unwrap();
        fs::write(&src, "changed source").unwrap();
        assert!(j.redo().unwrap_err().contains("changed"));
        fs::write(&dst, "back").unwrap();
        assert!(j.redo().is_err());
        assert_eq!(fs::read_to_string(&dst).unwrap(), "back");
        assert_eq!(j.redo_label(), Some("Copy of 1 item"));
    }

    #[test]
    fn a_copy_that_cannot_be_redone_reports_the_engine_error() {
        let t = tmp();
        let (src, dst) = (t.path().join("src.txt"), t.path().join("copy.txt"));
        fs::write(&src, "data").unwrap();
        fs::copy(&src, &dst).unwrap();
        let sub = t.path().join("sub");
        fs::create_dir(&sub).unwrap();
        let nested = sub.join("copy.txt");
        fs::copy(&src, &nested).unwrap();
        let mut j = Journal::default();
        j.record(
            "Copy of 1 item",
            vec![Change::copied(&src, &nested).unwrap()],
        );
        j.undo().unwrap();
        fs::remove_dir(&sub).unwrap();
        fs::write(&sub, "a file, not a folder").unwrap();
        assert!(j.redo().is_err());
        assert_eq!(j.redo_label(), Some("Copy of 1 item"));
    }

    #[test]
    fn created_folder_and_file_are_removed_and_made_again() {
        let t = tmp();
        let (dir, file) = (t.path().join("untitled"), t.path().join("untitled.txt"));
        fs::create_dir(&dir).unwrap();
        fs::File::create_new(&file).unwrap();
        let mut j = Journal::default();
        j.record(
            "New folder \"untitled\"",
            vec![Change::created(&dir, true).unwrap()],
        );
        j.record(
            "New file \"untitled.txt\"",
            vec![Change::created(&file, false).unwrap()],
        );
        j.undo().unwrap();
        assert!(!file.exists());
        j.undo().unwrap();
        assert!(!dir.exists());
        j.redo().unwrap();
        j.redo().unwrap();
        assert!(dir.is_dir() && file.is_file());
    }

    #[test]
    fn a_created_folder_that_gained_a_file_is_not_removed() {
        let t = tmp();
        let dir = t.path().join("new");
        fs::create_dir(&dir).unwrap();
        let mut j = Journal::default();
        j.record(
            "New folder \"new\"",
            vec![Change::created(&dir, true).unwrap()],
        );
        fs::write(dir.join("inside.txt"), "x").unwrap();
        assert!(j.undo().unwrap_err().contains("changed"));
        assert!(dir.join("inside.txt").is_file());
    }

    #[test]
    fn a_redo_of_a_created_item_stops_when_it_is_back() {
        let t = tmp();
        let file = t.path().join("made.txt");
        fs::File::create_new(&file).unwrap();
        let mut j = Journal::default();
        j.record(
            "New file \"made.txt\"",
            vec![Change::created(&file, false).unwrap()],
        );
        j.undo().unwrap();
        fs::write(&file, "again").unwrap();
        assert!(j.redo().unwrap_err().contains("in the way"));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_trashed_item_comes_back_on_undo_and_goes_again_on_redo() {
        let t = tmp();
        let file = t.path().join("trash-me.txt");
        fs::write(&file, "bin").unwrap();
        let change = Change::trashed(&file).unwrap();
        delete_path(&file.to_string_lossy(), true, None).unwrap();
        let mut j = Journal::default();
        j.record("Move to Trash of 1 item", vec![change]);
        j.undo().unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "bin");
        j.redo().unwrap();
        assert!(!file.exists());
        j.undo().unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "bin");
        fs::remove_file(&file).unwrap();
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn undo_of_a_trashed_item_that_is_not_in_the_trash_says_so() {
        let t = tmp();
        let ghost = t.path().join("ghost.txt");
        let mut j = Journal::default();
        j.record(
            "Move to Trash of 1 item",
            vec![Change::Trashed {
                path: ghost,
                stamp: 0,
                since: now_secs(),
            }],
        );
        let err = j.undo().unwrap_err();
        assert!(err.contains("Trash"), "{err}");
    }

    #[test]
    fn empty_journal_and_empty_records_do_nothing() {
        let mut j = Journal::default();
        j.record("nothing", Vec::new());
        assert_eq!(j.undo_label(), None);
        assert_eq!(j.redo_label(), None);
        assert_eq!(j.undo().unwrap_err(), "Nothing to undo.");
        assert_eq!(j.redo().unwrap_err(), "Nothing to redo.");
    }

    #[test]
    fn the_journal_keeps_only_the_latest_entries() {
        let t = tmp();
        let file = t.path().join("f.txt");
        fs::write(&file, "x").unwrap();
        let change = Change::created(&file, false).unwrap();
        let mut j = Journal::default();
        for i in 0..=LIMIT {
            j.record(format!("step {i}"), vec![change.clone()]);
        }
        assert_eq!(j.undo_label(), Some(format!("step {LIMIT}").as_str()));
        assert_eq!(j.done.len(), LIMIT);
    }

    #[test]
    fn stamps_describe_what_is_there() {
        let t = tmp();
        let file = t.path().join("s.txt");
        assert_eq!(stamp(&file), None);
        fs::write(&file, "x").unwrap();
        let first = stamp(&file).unwrap();
        assert_eq!(stamp(&file), Some(first));
        assert!(stamp_now(&t.path().join("nope")).is_err());
        assert_eq!(name_of(Path::new("/")), "/");
        assert!(!listed(Path::new("/")));
        assert!(listed(&file));
    }
}
