use std::collections::hash_map::DefaultHasher;
use std::collections::HashSet;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use walkdir::WalkDir;

use crate::batch::Progress;
use crate::links::{make_link, remove_link};
use crate::no_replace::rename_to_free_name;
use crate::services::fs_delete::delete_path;
use crate::services::fs_rename::same_entry;
use crate::services::fs_transfer::{copy, move_path, OverwritePolicy, TransferOut};
use crate::set_date;
use crate::ui::rename::{apply_plan_with, Mover, Planned};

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
        if meta.is_dir() {
            continue;
        }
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

fn changed_since(path: &Path) -> String {
    format!(
        "\u{201c}{}\u{201d} was changed after this operation. Nothing was changed.",
        name_of(path)
    )
}

fn expect_stamp(path: &Path, want: u64) -> Result<(), String> {
    if stamp(path) == Some(want) {
        return Ok(());
    }
    Err(changed_since(path))
}

fn expect_modified(path: &Path, want: SystemTime) -> Result<(), String> {
    match set_date::modified(path) {
        Ok(now) if now == want => Ok(()),
        _ => Err(changed_since(path)),
    }
}

fn set_to(path: &Path, time: SystemTime) -> Result<(), String> {
    let set = set_date::set_modified(path, time);
    set.map(drop).map_err(|e| set_failure(path, e))
}

fn set_failure(path: &Path, e: std::io::Error) -> String {
    format!(
        "Could not set the date of \u{201c}{}\u{201d}: {e}.",
        name_of(path)
    )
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

fn open_dir(path: &Path) -> Result<fs::ReadDir, String> {
    fs::read_dir(path).map_err(|e| {
        format!(
            "Could not check \u{201c}{}\u{201d}: {e}. Nothing was changed.",
            name_of(path)
        )
    })
}

fn remove_if_hollow(path: &Path) -> Result<(), String> {
    if open_dir(path)?.next().is_some() {
        return Err(format!(
            "\u{201c}{}\u{201d} is no longer empty, so it stays.",
            name_of(path)
        ));
    }
    remove(path, true)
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

fn expect_all_free(dir: &Path, wanted: &[&str], leaving: &[&str]) -> Result<(), String> {
    let exact: HashSet<&str> = leaving.iter().copied().collect();
    let folded: HashSet<String> = leaving.iter().map(|name| name.to_lowercase()).collect();
    let listed: HashSet<String> = open_dir(dir)?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    wanted.iter().try_for_each(|name| {
        let alias = !listed.contains(*name)
            && (folded.contains(&name.to_lowercase())
                || leaving
                    .iter()
                    .any(|l| same_entry(&dir.join(name), &dir.join(l))));
        match exact.contains(name) || alias {
            true => Ok(()),
            false => expect_free(&dir.join(name)),
        }
    })
}

fn starts_of(
    files: &[(String, String, u64)],
    stranded: &[(usize, String)],
    undo: bool,
) -> Vec<String> {
    files
        .iter()
        .enumerate()
        .map(|(i, (old, new, _))| {
            let home = if undo { new } else { old };
            stranded
                .iter()
                .find(|(j, _)| *j == i)
                .map_or_else(|| home.clone(), |(_, now)| now.clone())
        })
        .collect()
}

fn settle(
    files: &[(String, String, u64)],
    starts: &[String],
    stranded: &[(String, String)],
    undo: bool,
) -> Vec<(usize, String)> {
    files
        .iter()
        .zip(starts)
        .enumerate()
        .filter_map(|(i, ((old, new, _), start))| {
            let home = if undo { new } else { old };
            let at = stranded
                .iter()
                .find(|(from, _)| from == start)
                .map_or(start, |(_, now)| now);
            (at != home).then(|| (i, at.clone()))
        })
        .collect()
}

fn move_files(
    dir: &Path,
    files: &[(String, String, u64)],
    stranded: &mut Vec<(usize, String)>,
    undo: bool,
    mv: Mover<'_>,
) -> Result<(), String> {
    let starts = starts_of(files, stranded, undo);
    let planned: Vec<Planned> = files
        .iter()
        .zip(&starts)
        .map(|((old, new, _), start)| {
            let target = if undo { old } else { new };
            Planned {
                old: start.clone(),
                new: target.clone(),
                problem: None,
            }
        })
        .collect();
    let (moved, error) = apply_plan_with(dir, &planned, mv);
    match error {
        None => {
            stranded.clear();
            Ok(())
        }
        Some(e) => {
            *stranded = settle(files, &starts, &moved, undo);
            Err(e)
        }
    }
}

fn move_to(from: &Path, to: &Path, case_only: bool) -> Result<(), String> {
    if case_only {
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

#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) fn strip_verbatim(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with(r"UNC\") => PathBuf::from(rest),
        _ => path,
    }
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
fn resolved(path: &Path) -> PathBuf {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return path.to_path_buf();
    };
    match fs::canonicalize(parent) {
        Ok(dir) => strip_verbatim(dir).join(name),
        Err(_) => path.to_path_buf(),
    }
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
fn same_path(a: &Path, b: &Path) -> bool {
    let (a, b) = (a.to_string_lossy(), b.to_string_lossy());
    let fold = cfg!(windows);
    a == b || (fold && a.to_lowercase() == b.to_lowercase())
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
    let wanted = resolved(path);
    let items = trash::os_limited::list().map_err(|e| e.to_string())?;
    items
        .into_iter()
        .filter(|i| i.time_deleted >= since && same_path(&resolved(&i.original_path()), &wanted))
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
        case_only: bool,
    },
    Renamed {
        dir: PathBuf,
        files: Vec<(String, String, u64)>,
        stranded: Vec<(usize, String)>,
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
    Linked {
        target: PathBuf,
        link: PathBuf,
        stamp: u64,
    },
    #[cfg(not(target_os = "macos"))]
    Trashed {
        path: PathBuf,
        stamp: u64,
        since: i64,
    },
    EmptyFolder {
        path: PathBuf,
    },
    Dated {
        path: PathBuf,
        before: SystemTime,
        after: SystemTime,
    },
}

impl Change {
    pub fn moved(from: &Path, to: &Path) -> Option<Change> {
        let stamp = stamp(to)?;
        Some(Change::Moved {
            from: from.to_path_buf(),
            to: to.to_path_buf(),
            stamp,
            case_only: is_case_alias(from, to),
        })
    }

    pub fn renamed(dir: &Path, pairs: &[(String, String)]) -> Option<Change> {
        if pairs.is_empty() {
            return None;
        }
        let files = pairs
            .iter()
            .map(|(old, new)| {
                (
                    old.clone(),
                    new.clone(),
                    stamp(&dir.join(new)).unwrap_or_default(),
                )
            })
            .collect();
        Some(Change::Renamed {
            dir: dir.to_path_buf(),
            files,
            stranded: Vec::new(),
        })
    }

    pub fn moved_pairs(&self) -> Vec<(PathBuf, PathBuf)> {
        match self {
            Change::Moved { from, to, .. } => vec![(from.clone(), to.clone())],
            Change::Renamed { dir, files, .. } => files
                .iter()
                .map(|(old, new, _)| (dir.join(old), dir.join(new)))
                .collect(),
            _ => Vec::new(),
        }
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

    pub fn linked(target: &Path, link: &Path) -> Option<Change> {
        let stamp = stamp(link)?;
        Some(Change::Linked {
            target: target.to_path_buf(),
            link: link.to_path_buf(),
            stamp,
        })
    }

    pub fn dated(path: &Path, before: SystemTime, after: SystemTime) -> Change {
        Change::Dated {
            path: path.to_path_buf(),
            before,
            after,
        }
    }

    pub fn emptied(path: &Path) -> Change {
        Change::EmptyFolder {
            path: path.to_path_buf(),
        }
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
            Change::Moved {
                from,
                to,
                stamp,
                case_only,
            } => {
                expect_stamp(to, *stamp)?;
                if *case_only {
                    return Ok(());
                }
                expect_free(from)
            }
            Change::Renamed {
                dir,
                files,
                stranded,
            } => {
                let starts = starts_of(files, stranded, true);
                for ((_, _, stamp), start) in files.iter().zip(&starts) {
                    expect_stamp(&dir.join(start), *stamp)?;
                }
                let olds: Vec<&str> = files.iter().map(|(old, _, _)| old.as_str()).collect();
                let leaving: Vec<&str> = starts.iter().map(String::as_str).collect();
                expect_all_free(dir, &olds, &leaving)
            }
            Change::Copied { dst, dst_stamp, .. } => expect_stamp(dst, *dst_stamp),
            Change::Created { path, stamp, .. } => expect_stamp(path, *stamp),
            Change::Linked { link, stamp, .. } => expect_stamp(link, *stamp),
            #[cfg(not(target_os = "macos"))]
            Change::Trashed { path, since, .. } => {
                expect_free(path)?;
                trash_present(path, *since)
            }
            Change::EmptyFolder { path } => expect_free(path),
            Change::Dated { path, after, .. } => expect_modified(path, *after),
        }
    }

    fn undo_act(&mut self, mv: Mover<'_>) -> Result<(), String> {
        match self {
            Change::Moved {
                from,
                to,
                stamp,
                case_only,
            } => {
                move_to(to, from, *case_only)?;
                *stamp = stamp_now(from)?;
            }
            Change::Renamed {
                dir,
                files,
                stranded,
            } => {
                move_files(dir, files, stranded, true, mv)?;
                for (old, _, now) in files.iter_mut() {
                    *now = stamp(&dir.join(old)).unwrap_or_default();
                }
            }
            Change::Copied { dst, .. } => remove(dst, false)?,
            Change::Created { path, .. } => remove(path, false)?,
            Change::Linked { link, .. } => remove_link(link).map_err(|e| e.to_string())?,
            #[cfg(not(target_os = "macos"))]
            Change::Trashed { path, since, .. } => trash_restore(path, *since)?,
            Change::EmptyFolder { path } => {
                fs::create_dir_all(&*path).map_err(|e| e.to_string())?
            }
            Change::Dated { path, before, .. } => set_to(path, *before)?,
        }
        Ok(())
    }

    fn restamp(&mut self) {
        if let Change::Created {
            path, stamp: old, ..
        } = self
        {
            *old = stamp(path).unwrap_or(*old);
        }
    }

    fn redo_check(&self) -> Result<(), String> {
        match self {
            Change::Moved { from, stamp, .. } => expect_stamp(from, *stamp),
            Change::Renamed {
                dir,
                files,
                stranded,
            } => {
                let starts = starts_of(files, stranded, false);
                for ((_, _, stamp), start) in files.iter().zip(&starts) {
                    expect_stamp(&dir.join(start), *stamp)?;
                }
                let news: Vec<&str> = files.iter().map(|(_, new, _)| new.as_str()).collect();
                let leaving: Vec<&str> = starts.iter().map(String::as_str).collect();
                expect_all_free(dir, &news, &leaving)
            }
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
            Change::Linked { link, .. } => expect_free(link),
            #[cfg(not(target_os = "macos"))]
            Change::Trashed { path, stamp, .. } => expect_stamp(path, *stamp),
            Change::EmptyFolder { path } => open_dir(path).map(drop),
            Change::Dated { path, before, .. } => expect_modified(path, *before),
        }
    }

    fn redo_act(&mut self, mv: Mover<'_>) -> Result<(), String> {
        match self {
            Change::Moved {
                from,
                to,
                stamp,
                case_only,
            } => {
                move_to(from, to, *case_only)?;
                *stamp = stamp_now(to)?;
            }
            Change::Renamed {
                dir,
                files,
                stranded,
            } => {
                move_files(dir, files, stranded, false, mv)?;
                for (_, new, now) in files.iter_mut() {
                    *now = stamp(&dir.join(new)).unwrap_or_default();
                }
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
            Change::Linked {
                target,
                link,
                stamp,
            } => {
                make_link(target, link)?;
                *stamp = stamp_now(link)?;
            }
            #[cfg(not(target_os = "macos"))]
            Change::Trashed { path, since, .. } => {
                *since = now_secs();
                remove(path, true)?;
            }
            Change::EmptyFolder { path } => remove_if_hollow(path)?,
            Change::Dated { path, after, .. } => set_to(path, *after)?,
        }
        Ok(())
    }
}

fn apply(changes: &mut [Change], undo: bool, mv: Mover<'_>) -> Result<(), String> {
    let order: Vec<usize> = if undo {
        (0..changes.len()).rev().collect()
    } else {
        (0..changes.len()).collect()
    };
    for (n, &i) in order.iter().enumerate() {
        let step = if undo {
            changes[i].undo_act(mv)
        } else {
            changes[i].redo_act(mv)
        };
        if let Err(e) = step {
            let failed: Vec<String> = order[..n]
                .iter()
                .rev()
                .filter_map(|&j| {
                    let back = if undo {
                        changes[j].redo_act(mv)
                    } else {
                        changes[j].undo_act(mv)
                    };
                    back.err()
                })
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

    pub fn undo_moves(&self) -> Vec<(PathBuf, PathBuf)> {
        self.done.last().map_or_else(Vec::new, |e| {
            e.changes
                .iter()
                .rev()
                .flat_map(Change::moved_pairs)
                .map(|(from, to)| (to, from))
                .collect()
        })
    }

    pub fn redo_moves(&self) -> Vec<(PathBuf, PathBuf)> {
        self.undone.last().map_or_else(Vec::new, |e| {
            e.changes.iter().flat_map(Change::moved_pairs).collect()
        })
    }

    pub fn undo(&mut self) -> Result<String, String> {
        self.undo_with(&rename_to_free_name)
    }

    fn undo_with(&mut self, mv: Mover<'_>) -> Result<String, String> {
        let last = self.done.last().ok_or("Nothing to undo.")?;
        last.changes.iter().try_for_each(Change::undo_check)?;
        let mut entry = self.done.pop().ok_or("Nothing to undo.")?;
        match apply(&mut entry.changes, true, mv) {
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
        self.redo_with(&rename_to_free_name)
    }

    fn redo_with(&mut self, mv: Mover<'_>) -> Result<String, String> {
        let last = self.undone.last().ok_or("Nothing to redo.")?;
        last.changes.iter().try_for_each(Change::redo_check)?;
        let mut entry = self.undone.pop().ok_or("Nothing to redo.")?;
        match apply(&mut entry.changes, false, mv) {
            Ok(()) => {
                entry.changes.iter_mut().for_each(Change::restamp);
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
    use crate::ui::rename::apply_plan;

    fn listed_names(dir: &Path) -> Vec<String> {
        fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }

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
        assert_eq!(listed_names(t.path()), vec!["case.txt".to_string()]);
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
    fn a_case_only_rename_is_moved_back_and_forth_by_name() {
        let t = tmp();
        let (lower, upper) = (t.path().join("case.txt"), t.path().join("Case.txt"));
        fs::write(&upper, "c").unwrap();
        let mut j = Journal::default();
        j.record(
            "Rename",
            vec![Change::Moved {
                from: lower.clone(),
                to: upper.clone(),
                stamp: stamp(&upper).unwrap(),
                case_only: true,
            }],
        );
        j.undo().unwrap();
        assert_eq!(listed_names(t.path()), vec!["case.txt".to_string()]);
        j.redo().unwrap();
        assert_eq!(listed_names(t.path()), vec!["Case.txt".to_string()]);
    }

    #[test]
    fn trash_paths_match_through_short_names_prefixes_and_case() {
        assert_eq!(
            strip_verbatim(PathBuf::from(r"\\?\C:\Users\a")),
            PathBuf::from(r"C:\Users\a")
        );
        let unc = PathBuf::from(r"\\?\UNC\host\share");
        assert_eq!(strip_verbatim(unc.clone()), unc);
        assert_eq!(strip_verbatim(PathBuf::from("/a")), PathBuf::from("/a"));
        let t = tmp();
        let dir = t.path().join("d");
        fs::create_dir(&dir).unwrap();
        let through_dots = dir.join("..").join("d").join("gone.txt");
        assert_eq!(resolved(&through_dots), resolved(&dir.join("gone.txt")));
        assert_eq!(resolved(Path::new("/")), PathBuf::from("/"));
        assert_eq!(
            resolved(&t.path().join("nope/x.txt")),
            t.path().join("nope/x.txt")
        );
        assert!(same_path(Path::new("/a/b"), Path::new("/a/b")));
        assert!(!same_path(Path::new("/a/b"), Path::new("/a/c")));
        assert_eq!(
            same_path(Path::new("/a/B"), Path::new("/a/b")),
            cfg!(windows)
        );
    }

    #[test]
    fn a_move_back_never_replaces_a_name_that_appeared_meanwhile() {
        let t = tmp();
        let (a, b) = (t.path().join("a.txt"), t.path().join("b.txt"));
        fs::write(&a, "newcomer").unwrap();
        fs::write(&b, "moved").unwrap();
        let err = move_to(&b, &a, false).unwrap_err();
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
            case_only: false,
        };
        let c = t.path().join("c.txt");
        fs::write(&c, "two").unwrap();
        let good_two = Change::Moved {
            from: t.path().join("c-old.txt"),
            to: c.clone(),
            stamp: stamp(&c).unwrap(),
            case_only: false,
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
    fn a_link_is_removed_and_made_again_and_its_target_stays() {
        let t = tmp();
        let (dir, file) = (t.path().join("d"), t.path().join("f.txt"));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("inside"), "x").unwrap();
        fs::write(&file, "x").unwrap();
        let (ld, lf) = (t.path().join("d link"), t.path().join("f link.txt"));
        let Ok(()) = make_link(&dir, &ld) else { return };
        make_link(&file, &lf).unwrap();
        let mut j = Journal::default();
        j.record(
            "Link to 2 items",
            vec![
                Change::linked(&dir, &ld).unwrap(),
                Change::linked(&file, &lf).unwrap(),
            ],
        );
        j.undo().unwrap();
        assert!(ld.symlink_metadata().is_err() && lf.symlink_metadata().is_err());
        assert!(dir.join("inside").exists() && file.exists());
        j.redo().unwrap();
        assert_eq!(fs::read_link(&ld).unwrap(), dir);
        assert_eq!(fs::read_link(&lf).unwrap(), file);
        fs::remove_file(&lf).unwrap();
        fs::write(&lf, "not a link").unwrap();
        assert!(j.undo().is_err());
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
        #[cfg(target_os = "macos")]
        let _trash = crate::trash_view::tests::lock();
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
    fn a_name_that_differs_only_in_case_and_is_listed_is_not_an_alias() {
        let t = tmp();
        let upper = t.path().join("Case.txt");
        fs::write(&upper, "a").unwrap();
        fs::write(t.path().join("case.txt"), "b").unwrap();
        assert!(!is_case_alias(&upper, &t.path().join("case.txt")));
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

    #[test]
    fn emptied_folders_come_back_on_undo_and_go_again_on_redo() {
        #[cfg(target_os = "macos")]
        let _trash = crate::trash_view::tests::lock();
        let t = tmp();
        let (outer, inner) = (
            t.path().join("oryn-undo-outer"),
            t.path().join("oryn-undo-outer/inner"),
        );
        fs::create_dir_all(&inner).unwrap();
        let mut j = Journal::default();
        let changes = vec![Change::emptied(&inner), Change::emptied(&outer)];
        crate::empty_folders::trash(&[outer.clone(), inner.clone()], true);
        assert!(!outer.exists());
        j.record("Trash of 2 empty folders", changes);
        j.undo().unwrap();
        assert!(inner.is_dir());
        j.redo().unwrap();
        assert!(!outer.exists());
        j.undo().unwrap();
        assert!(inner.is_dir());
    }

    #[test]
    fn undo_of_an_emptied_folder_stops_when_the_name_is_taken() {
        let t = tmp();
        let dir = t.path().join("taken");
        fs::write(&dir, "file").unwrap();
        let mut j = Journal::default();
        j.record("Trash", vec![Change::emptied(&dir)]);
        assert!(j.undo().unwrap_err().contains("in the way"));
    }

    #[test]
    fn redo_of_an_emptied_folder_stops_when_it_gained_a_file() {
        let t = tmp();
        let dir = t.path().join("oryn-undo-busy");
        let mut j = Journal::default();
        j.record("Trash", vec![Change::emptied(&dir)]);
        j.undo().unwrap();
        fs::write(dir.join("new.txt"), "x").unwrap();
        assert!(j.redo().unwrap_err().contains("no longer empty"));
        assert!(dir.join("new.txt").is_file());
    }

    #[test]
    fn redo_of_an_emptied_folder_stops_when_it_is_gone() {
        let t = tmp();
        let dir = t.path().join("oryn-undo-gone");
        let mut j = Journal::default();
        j.record("Trash", vec![Change::emptied(&dir)]);
        j.undo().unwrap();
        fs::remove_dir(&dir).unwrap();
        assert!(j.redo().unwrap_err().contains("Could not check"));
    }

    #[test]
    fn a_rename_step_with_a_file_that_is_gone_is_still_a_step() {
        let t = tmp();
        fs::write(t.path().join("b"), "one").unwrap();
        let pairs = [
            ("a".to_string(), "b".to_string()),
            ("c".to_string(), "d".to_string()),
        ];
        let change = Change::renamed(t.path(), &pairs).unwrap();
        let (a, b, c, d) = (
            t.path().join("a"),
            t.path().join("b"),
            t.path().join("c"),
            t.path().join("d"),
        );
        assert_eq!(
            change.moved_pairs(),
            [(a.clone(), b.clone()), (c.clone(), d.clone())]
        );
        let mut j = Journal::default();
        j.record("Batch Rename of 2 items", vec![change]);
        let err = j.undo().unwrap_err();
        assert!(err.starts_with("\u{201c}d\u{201d} was changed"), "{err}");
        assert_eq!(names_sorted(t.path()), ["b"]);
        assert_eq!(fs::read_to_string(&b).unwrap(), "one");
        assert_eq!(j.undo_label(), Some("Batch Rename of 2 items"));
    }

    #[test]
    fn a_batch_rename_of_300_files_undoes_a_move_up_and_a_case_change() {
        let t = tmp();
        for i in 1..=300 {
            fs::write(t.path().join(format!("n{i:04}.txt")), i.to_string()).unwrap();
        }
        let planned = |list: Vec<(String, String)>| -> Vec<Planned> {
            list.into_iter()
                .map(|(old, new)| Planned {
                    old,
                    new,
                    problem: None,
                })
                .collect()
        };
        let up = (1..=300)
            .map(|i| (format!("n{i:04}.txt"), format!("n{:04}.txt", i + 1)))
            .collect();
        let done = apply_plan(t.path(), &planned(up)).0;
        let moved = Change::renamed(t.path(), &done).unwrap();
        let case = (2..=301)
            .map(|i| (format!("n{i:04}.txt"), format!("N{i:04}.txt")))
            .collect();
        let done = apply_plan(t.path(), &planned(case)).0;
        let cased = Change::renamed(t.path(), &done).unwrap();
        let mut j = Journal::default();
        j.record("Batch Rename of 300 items", vec![moved]);
        j.record("Batch Rename of 300 items", vec![cased]);
        j.undo().unwrap();
        j.undo().unwrap();
        let expected: Vec<String> = (1..=300).map(|i| format!("n{i:04}.txt")).collect();
        assert_eq!(names_sorted(t.path()), expected);
        assert_eq!(fs::read_to_string(t.path().join("n0001.txt")).unwrap(), "1");
        assert_eq!(
            fs::read_to_string(t.path().join("n0300.txt")).unwrap(),
            "300"
        );
    }

    fn names_sorted(dir: &Path) -> Vec<String> {
        let mut names = listed_names(dir);
        names.sort();
        names
    }

    fn write_each(dir: &Path, names: &[&str]) {
        for name in names {
            fs::write(dir.join(name), name).unwrap();
        }
    }

    fn batch(dir: &Path, list: &[(&str, &str)]) -> Change {
        let planned: Vec<Planned> = list
            .iter()
            .map(|(old, new)| Planned {
                old: old.to_string(),
                new: new.to_string(),
                problem: None,
            })
            .collect();
        let done = apply_plan(dir, &planned).0;
        Change::renamed(dir, &done).unwrap()
    }

    #[test]
    fn a_batch_rename_undoes_and_redoes_in_one_step() {
        let t = tmp();
        write_each(t.path(), &["a.txt", "c.txt"]);
        let mut j = Journal::default();
        let change = batch(t.path(), &[("a.txt", "b.txt"), ("c.txt", "d.txt")]);
        j.record("Batch Rename of 2 items", vec![change]);
        assert_eq!(j.undo().unwrap(), "Undid Batch Rename of 2 items.");
        assert_eq!(names_sorted(t.path()), ["a.txt", "c.txt"]);
        assert_eq!(j.redo().unwrap(), "Redid Batch Rename of 2 items.");
        assert_eq!(names_sorted(t.path()), ["b.txt", "d.txt"]);
    }

    #[test]
    fn a_batch_rename_that_moves_names_up_by_one_undoes_and_redoes() {
        let t = tmp();
        write_each(t.path(), &["1", "2", "3"]);
        let mut j = Journal::default();
        let change = batch(t.path(), &[("1", "2"), ("2", "3"), ("3", "4")]);
        j.record("Batch Rename of 3 items", vec![change]);
        j.undo().unwrap();
        assert_eq!(names_sorted(t.path()), ["1", "2", "3"]);
        assert_eq!(fs::read_to_string(t.path().join("1")).unwrap(), "1");
        j.redo().unwrap();
        assert_eq!(names_sorted(t.path()), ["2", "3", "4"]);
        assert_eq!(fs::read_to_string(t.path().join("2")).unwrap(), "1");
    }

    #[test]
    fn a_batch_rename_that_swaps_two_names_undoes_and_redoes() {
        let t = tmp();
        write_each(t.path(), &["x.txt", "y.txt"]);
        let mut j = Journal::default();
        let change = batch(t.path(), &[("x.txt", "y.txt"), ("y.txt", "x.txt")]);
        j.record("Batch Rename of 2 items", vec![change]);
        assert_eq!(fs::read_to_string(t.path().join("y.txt")).unwrap(), "x.txt");
        j.undo().unwrap();
        assert_eq!(fs::read_to_string(t.path().join("x.txt")).unwrap(), "x.txt");
        j.redo().unwrap();
        assert_eq!(fs::read_to_string(t.path().join("y.txt")).unwrap(), "x.txt");
        assert_eq!(names_sorted(t.path()), ["x.txt", "y.txt"]);
    }

    #[test]
    fn a_batch_rename_of_upper_and_lower_case_only_undoes_and_redoes() {
        let t = tmp();
        write_each(t.path(), &["notes.txt"]);
        let mut j = Journal::default();
        let change = batch(t.path(), &[("notes.txt", "NOTES.txt")]);
        j.record("Batch Rename of 1 item", vec![change]);
        j.undo().unwrap();
        assert_eq!(names_sorted(t.path()), ["notes.txt"]);
        j.redo().unwrap();
        assert_eq!(names_sorted(t.path()), ["NOTES.txt"]);
    }

    #[test]
    fn a_batch_rename_undo_stops_when_a_new_name_was_edited() {
        let t = tmp();
        write_each(t.path(), &["a.txt", "c.txt"]);
        let mut j = Journal::default();
        let change = batch(t.path(), &[("a.txt", "b.txt"), ("c.txt", "d.txt")]);
        j.record("Batch Rename of 2 items", vec![change]);
        fs::write(t.path().join("d.txt"), "edited by hand").unwrap();
        let err = j.undo().unwrap_err();
        assert!(err.contains("d.txt") && err.contains("changed"), "{err}");
        assert_eq!(names_sorted(t.path()), ["b.txt", "d.txt"]);
        assert_eq!(
            fs::read_to_string(t.path().join("d.txt")).unwrap(),
            "edited by hand"
        );
        assert_eq!(j.undo_label(), Some("Batch Rename of 2 items"));
    }

    #[test]
    fn a_batch_rename_undo_stops_when_a_new_name_was_removed() {
        let t = tmp();
        write_each(t.path(), &["a.txt", "c.txt"]);
        let mut j = Journal::default();
        let change = batch(t.path(), &[("a.txt", "b.txt"), ("c.txt", "d.txt")]);
        j.record("Batch Rename of 2 items", vec![change]);
        fs::remove_file(t.path().join("b.txt")).unwrap();
        let err = j.undo().unwrap_err();
        assert!(err.contains("b.txt") && err.contains("changed"), "{err}");
        assert_eq!(names_sorted(t.path()), ["d.txt"]);
    }

    #[test]
    fn a_batch_rename_undo_names_the_old_name_that_is_taken_and_changes_nothing() {
        let t = tmp();
        write_each(t.path(), &["1", "2", "3"]);
        let mut j = Journal::default();
        let change = batch(t.path(), &[("1", "2"), ("2", "3"), ("3", "4")]);
        j.record("Batch Rename of 3 items", vec![change]);
        fs::write(t.path().join("1"), "new").unwrap();
        let err = j.undo().unwrap_err();
        assert!(err.starts_with("\u{201c}1\u{201d} is in the way"), "{err}");
        assert_eq!(names_sorted(t.path()), ["1", "2", "3", "4"]);
        assert_eq!(fs::read_to_string(t.path().join("1")).unwrap(), "new");
        assert_eq!(fs::read_to_string(t.path().join("2")).unwrap(), "1");
        assert_eq!(fs::read_to_string(t.path().join("4")).unwrap(), "3");
    }

    #[test]
    fn a_batch_rename_redo_names_the_new_name_that_is_taken_and_changes_nothing() {
        let t = tmp();
        write_each(t.path(), &["a.txt", "c.txt"]);
        let mut j = Journal::default();
        let change = batch(t.path(), &[("a.txt", "b.txt"), ("c.txt", "d.txt")]);
        j.record("Batch Rename of 2 items", vec![change]);
        j.undo().unwrap();
        fs::write(t.path().join("d.txt"), "taken").unwrap();
        let err = j.redo().unwrap_err();
        assert!(
            err.starts_with("\u{201c}d.txt\u{201d} is in the way"),
            "{err}"
        );
        assert_eq!(names_sorted(t.path()), ["a.txt", "c.txt", "d.txt"]);
        assert_eq!(fs::read_to_string(t.path().join("d.txt")).unwrap(), "taken");
        assert_eq!(j.redo_label(), Some("Batch Rename of 2 items"));
    }

    #[test]
    fn a_batch_rename_keeps_a_folder_among_its_files() {
        let t = tmp();
        fs::create_dir(t.path().join("old")).unwrap();
        fs::write(t.path().join("old/inner.txt"), "in").unwrap();
        write_each(t.path(), &["x.txt"]);
        let mut j = Journal::default();
        let change = batch(t.path(), &[("old", "new"), ("x.txt", "y.txt")]);
        j.record("Batch Rename of 2 items", vec![change]);
        j.undo().unwrap();
        assert_eq!(names_sorted(t.path()), ["old", "x.txt"]);
        assert_eq!(
            fs::read_to_string(t.path().join("old/inner.txt")).unwrap(),
            "in"
        );
        j.redo().unwrap();
        assert_eq!(
            fs::read_to_string(t.path().join("new/inner.txt")).unwrap(),
            "in"
        );
    }

    #[test]
    fn a_batch_rename_without_a_changed_name_is_no_step() {
        let t = tmp();
        assert!(Change::renamed(t.path(), &[]).is_none());
    }

    #[test]
    fn undo_and_redo_list_every_renamed_pair_for_the_tags() {
        let t = tmp();
        write_each(t.path(), &["a.txt", "b.txt", "n.txt"]);
        let (a, b) = (t.path().join("a.txt"), t.path().join("b.txt"));
        let swap = batch(t.path(), &[("a.txt", "b.txt"), ("b.txt", "a.txt")]);
        let mut j = Journal::default();
        let made = Change::created(&t.path().join("n.txt"), false).unwrap();
        j.record("Batch Rename of 2 items", vec![swap, made]);
        assert_eq!(
            j.undo_moves(),
            [(b.clone(), a.clone()), (a.clone(), b.clone())]
        );
        j.undo().unwrap();
        assert_eq!(
            j.redo_moves(),
            [(a.clone(), b.clone()), (b.clone(), a.clone())]
        );
    }

    fn at(secs: u64) -> SystemTime {
        UNIX_EPOCH + std::time::Duration::from_secs(secs)
    }

    #[test]
    fn a_failed_date_step_names_the_item() {
        assert_eq!(
            set_failure(Path::new("dir/a.txt"), std::io::Error::other("boom")),
            "Could not set the date of \u{201c}a.txt\u{201d}: boom."
        );
    }

    fn date_of(path: &Path) -> SystemTime {
        crate::set_date::modified(path).unwrap()
    }

    #[test]
    fn a_date_change_is_undone_and_redone_on_each_item() {
        let t = tmp();
        let file = t.path().join("a.txt");
        let folder = t.path().join("folder");
        fs::write(&file, "x").unwrap();
        fs::create_dir(&folder).unwrap();
        crate::set_date::set_modified(&file, at(1_700_000_000)).unwrap();
        crate::set_date::set_modified(&folder, at(1_600_000_000)).unwrap();
        let (changes, failed) =
            crate::set_date::set_all(&[file.clone(), folder.clone()], at(1_800_000_000));
        assert!(failed.is_empty());
        let mut j = Journal::default();
        j.record("Set Modified Date of 2 items", changes);

        assert_eq!(j.undo().unwrap(), "Undid Set Modified Date of 2 items.");
        assert_eq!(date_of(&file), at(1_700_000_000));
        assert_eq!(date_of(&folder), at(1_600_000_000));

        assert_eq!(j.redo().unwrap(), "Redid Set Modified Date of 2 items.");
        assert_eq!(date_of(&file), at(1_800_000_000));
        assert_eq!(date_of(&folder), at(1_800_000_000));
    }

    #[test]
    fn undo_of_a_date_stops_when_the_item_changed_since() {
        let t = tmp();
        let file = t.path().join("a.txt");
        fs::write(&file, "x").unwrap();
        let (changes, _) = crate::set_date::set_all(std::slice::from_ref(&file), at(1_800_000_000));
        let mut j = Journal::default();
        j.record("Set Modified Date of 1 item", changes);
        crate::set_date::set_modified(&file, at(1_750_000_000)).unwrap();

        assert_eq!(
            j.undo().unwrap_err(),
            "\u{201c}a.txt\u{201d} was changed after this operation. Nothing was changed."
        );
        assert_eq!(date_of(&file), at(1_750_000_000));
        assert_eq!(j.undo_label(), Some("Set Modified Date of 1 item"));
    }

    #[test]
    fn redo_of_a_date_stops_when_the_item_changed_since() {
        let t = tmp();
        let file = t.path().join("a.txt");
        fs::write(&file, "x").unwrap();
        let (changes, _) = crate::set_date::set_all(std::slice::from_ref(&file), at(1_800_000_000));
        let mut j = Journal::default();
        j.record("Set Modified Date of 1 item", changes);
        j.undo().unwrap();
        crate::set_date::set_modified(&file, at(1_650_000_000)).unwrap();

        assert_eq!(
            j.redo().unwrap_err(),
            "\u{201c}a.txt\u{201d} was changed after this operation. Nothing was changed."
        );
        assert_eq!(date_of(&file), at(1_650_000_000));
        assert_eq!(j.redo_label(), Some("Set Modified Date of 1 item"));
    }

    #[test]
    fn a_date_change_of_a_link_is_undone_and_its_target_keeps_its_date() {
        let t = tmp();
        let target = t.path().join("target.txt");
        let link = t.path().join("target link.txt");
        fs::write(&target, "x").unwrap();
        crate::set_date::set_modified(&target, at(1_500_000_000)).unwrap();
        crate::links::make_link(&target, &link).unwrap();
        let link_before = crate::set_date::modified(&link).unwrap();
        let (changes, _) = crate::set_date::set_all(std::slice::from_ref(&link), at(1_800_000_000));
        let mut j = Journal::default();
        j.record("Set Modified Date of 1 item", changes);

        j.undo().unwrap();
        assert_eq!(date_of(&link), link_before);
        assert_eq!(date_of(&target), at(1_500_000_000));
        j.redo().unwrap();
        assert_eq!(date_of(&link), at(1_800_000_000));
        assert_eq!(date_of(&target), at(1_500_000_000));
    }

    #[test]
    fn a_batch_rename_to_a_composed_letter_undoes_and_redoes() {
        let t = tmp();
        write_each(t.path(), &["e\u{301}.txt"]);
        let mut j = Journal::default();
        let change = batch(t.path(), &[("e\u{301}.txt", "\u{e9}.txt")]);
        j.record("Batch Rename of 1 item", vec![change]);
        j.undo().unwrap();
        assert_eq!(names_sorted(t.path()), ["e\u{301}.txt"]);
        j.redo().unwrap();
        assert_eq!(names_sorted(t.path()), ["\u{e9}.txt"]);
    }

    #[test]
    fn undo_of_a_batch_rename_stops_at_a_hard_link_listed_under_the_old_name() {
        let t = tmp();
        write_each(t.path(), &["a.txt"]);
        let mut j = Journal::default();
        let change = batch(t.path(), &[("a.txt", "b.txt")]);
        j.record("Batch Rename of 1 item", vec![change]);
        fs::hard_link(t.path().join("b.txt"), t.path().join("a.txt")).unwrap();
        let err = j.undo().unwrap_err();
        assert!(
            err.starts_with("\u{201c}a.txt\u{201d} is in the way"),
            "{err}"
        );
        assert_eq!(names_sorted(t.path()), ["a.txt", "b.txt"]);
    }

    #[test]
    fn a_batch_rename_undo_that_cannot_put_a_file_back_finds_it_next_time() {
        let t = tmp();
        write_each(t.path(), &["a.txt", "c.txt"]);
        let (a, c) = (t.path().join("a.txt"), t.path().join("c.txt"));
        let mut j = Journal::default();
        let change = batch(t.path(), &[("a.txt", "b.txt"), ("c.txt", "d.txt")]);
        j.record("Batch Rename of 2 items", vec![change]);
        let broken = |from: &Path, to: &Path| -> std::io::Result<()> {
            if from == a || to == c {
                return Err(std::io::Error::other("boom"));
            }
            rename_to_free_name(from, to)
        };
        let err = j.undo_with(&broken).unwrap_err();
        assert!(err.contains("\"b.txt\" is now \"a.txt\""), "{err}");
        assert_eq!(names_sorted(t.path()), ["a.txt", "d.txt"]);
        assert_eq!(j.undo_label(), Some("Batch Rename of 2 items"));

        assert_eq!(j.undo().unwrap(), "Undid Batch Rename of 2 items.");
        assert_eq!(names_sorted(t.path()), ["a.txt", "c.txt"]);
        assert_eq!(fs::read_to_string(&a).unwrap(), "a.txt");
        assert_eq!(fs::read_to_string(&c).unwrap(), "c.txt");
        j.redo().unwrap();
        assert_eq!(names_sorted(t.path()), ["b.txt", "d.txt"]);
    }

    #[test]
    fn a_batch_rename_redo_that_cannot_put_a_file_back_finds_it_next_time() {
        let t = tmp();
        write_each(t.path(), &["a.txt", "c.txt"]);
        let (b, d) = (t.path().join("b.txt"), t.path().join("d.txt"));
        let mut j = Journal::default();
        let change = batch(t.path(), &[("a.txt", "b.txt"), ("c.txt", "d.txt")]);
        j.record("Batch Rename of 2 items", vec![change]);
        j.undo().unwrap();
        let broken = |from: &Path, to: &Path| -> std::io::Result<()> {
            if from == b || to == d {
                return Err(std::io::Error::other("boom"));
            }
            rename_to_free_name(from, to)
        };
        let err = j.redo_with(&broken).unwrap_err();
        assert!(err.contains("\"a.txt\" is now \"b.txt\""), "{err}");
        assert_eq!(names_sorted(t.path()), ["b.txt", "c.txt"]);
        assert_eq!(j.redo_label(), Some("Batch Rename of 2 items"));

        assert_eq!(j.redo().unwrap(), "Redid Batch Rename of 2 items.");
        assert_eq!(names_sorted(t.path()), ["b.txt", "d.txt"]);
        assert_eq!(fs::read_to_string(&b).unwrap(), "a.txt");
        assert_eq!(fs::read_to_string(&d).unwrap(), "c.txt");
    }

    #[test]
    fn a_date_change_on_two_names_of_one_file_undoes_and_redoes() {
        let t = tmp();
        let (file, link) = (t.path().join("a.txt"), t.path().join("b.txt"));
        fs::write(&file, "x").unwrap();
        fs::hard_link(&file, &link).unwrap();
        crate::set_date::set_modified(&file, at(1_600_000_000)).unwrap();
        let (changes, failed) =
            crate::set_date::set_all(&[file.clone(), link.clone()], at(1_800_000_000));
        assert!(failed.is_empty());
        let mut j = Journal::default();
        j.record("Set Modified Date of 2 items", changes);

        j.undo().unwrap();
        assert_eq!(date_of(&file), at(1_600_000_000));
        assert_eq!(date_of(&link), at(1_600_000_000));
        j.redo().unwrap();
        assert_eq!(date_of(&file), at(1_800_000_000));
        assert_eq!(date_of(&link), at(1_800_000_000));
    }
}
