use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use walkdir::WalkDir;

use crate::batch::Progress;
use crate::links::{make_link, remove_link};
use crate::no_replace::rename_to_free_name;
use crate::services::fs_delete::delete_path;
use crate::services::fs_rename::{entry_id, EntryId};
use crate::services::fs_transfer::{copy, move_path, OverwritePolicy, TransferOut};
use crate::set_date;
use crate::ui::rename::{apply_plan_with, Mover, Planned};

const LIMIT: usize = 200;
const KEEP_LIMIT: u64 = 8 * 1024 * 1024;
const KEEP_BUDGET: u64 = 64 * 1024 * 1024;

type Dropper<'a> = &'a dyn Fn(&Path) -> Result<(), String>;

fn remove_for_good(path: &Path) -> Result<(), String> {
    remove(path, false)
}

pub fn stamp(path: &Path) -> Option<u64> {
    let root = path.symlink_metadata().ok()?;
    let mut hasher = DefaultHasher::new();
    if !root.is_dir() {
        hash_entry(&mut hasher, Path::new(""), &root);
        return Some(hasher.finish());
    }
    for entry in WalkDir::new(path)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .flatten()
    {
        let meta = entry.metadata().ok()?;
        let rel = entry.path().strip_prefix(path).unwrap_or(entry.path());
        hash_entry(&mut hasher, rel, &meta);
    }
    Some(hasher.finish())
}

fn hash_entry(hasher: &mut DefaultHasher, rel: &Path, meta: &fs::Metadata) {
    rel.hash(hasher);
    meta.is_dir().hash(hasher);
    if meta.is_dir() {
        return;
    }
    meta.len().hash(hasher);
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .hash(hasher);
}

pub fn folder_stamp_of(path: &Path) -> Option<u64> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_dir() {
        return None;
    }
    folder_stamp(entry_id(path, &meta))
}

pub fn shallow_stamp(path: &Path) -> Option<u64> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_dir() {
        return stamp(path);
    }
    folder_stamp(entry_id(path, &meta))
}

fn folder_stamp(id: Option<EntryId>) -> Option<u64> {
    let mut hasher = DefaultHasher::new();
    id?.hash(&mut hasher);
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

fn expect_unchanged_parked(home: &Path, parked: Option<&Path>, want: u64) -> Result<(), String> {
    match parked {
        Some(hidden) if stamp(hidden) != Some(want) => Err(changed_since(home)),
        _ => Ok(()),
    }
}

fn expect_shallow(path: &Path, want: u64) -> Result<(), String> {
    if shallow_stamp(path) == Some(want) {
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
    stamp(path).ok_or_else(|| missing(path))
}

fn shallow_now(path: &Path) -> Result<u64, String> {
    shallow_stamp(path).ok_or_else(|| missing(path))
}

fn missing(path: &Path) -> String {
    format!("\u{201c}{}\u{201d} is missing.", name_of(path))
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
    let leaving_ids: HashSet<EntryId> =
        leaving.iter().filter_map(|l| id_of(&dir.join(l))).collect();
    wanted.iter().try_for_each(|name| {
        let alias = !listed.contains(*name)
            && (folded.contains(&name.to_lowercase())
                || id_of(&dir.join(name)).is_some_and(|id| leaving_ids.contains(&id)));
        match exact.contains(name) || alias {
            true => Ok(()),
            false => expect_free(&dir.join(name)),
        }
    })
}

fn id_of(path: &Path) -> Option<EntryId> {
    entry_id(path, &path.symlink_metadata().ok()?)
}

fn starts_of(
    files: &[(String, String, u64)],
    stranded: &[(usize, String)],
    undo: bool,
) -> Vec<String> {
    let mut now: HashMap<usize, &String> = HashMap::new();
    for (j, at) in stranded {
        now.entry(*j).or_insert(at);
    }
    files
        .iter()
        .enumerate()
        .map(|(i, (old, new, _))| {
            let home = if undo { new } else { old };
            now.get(&i).map_or_else(|| home.clone(), |at| (*at).clone())
        })
        .collect()
}

fn settle(
    files: &[(String, String, u64)],
    starts: &[String],
    stranded: &[(String, String)],
    undo: bool,
) -> Vec<(usize, String)> {
    let mut moved: HashMap<&String, &String> = HashMap::new();
    for (from, now) in stranded {
        moved.entry(from).or_insert(now);
    }
    files
        .iter()
        .zip(starts)
        .enumerate()
        .filter_map(|(i, ((old, new, _), start))| {
            let home = if undo { new } else { old };
            let at = moved.get(start).copied().unwrap_or(start);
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

fn expect_original(src: &Path, want: u64) -> Result<(), String> {
    if src.symlink_metadata().is_err() {
        return Err(format!(
            "The original \u{201c}{}\u{201d} is gone, so the copy was kept. Nothing was changed.",
            name_of(src)
        ));
    }
    if stamp(src) != Some(want) {
        return Err(format!(
            "The original \u{201c}{}\u{201d} changed since the copy, so the copy was kept. Nothing was changed.",
            name_of(src)
        ));
    }
    Ok(())
}

fn keep_content(path: &Path) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(KEEP_LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= KEEP_LIMIT).then_some(bytes)
}

fn not_kept(path: &Path) -> String {
    format!(
        "\u{201c}{}\u{201d} could not be kept, so it cannot be made again. Nothing was changed.",
        name_of(path)
    )
}

fn could_not(verb: &str, path: &Path, e: impl std::fmt::Display) -> String {
    format!("Could not {verb} \u{201c}{}\u{201d}: {e}.", name_of(path))
}

fn make_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    make_file_with(path, |file| file.write_all(bytes))
}

fn make_file_with(
    path: &Path,
    write: impl FnOnce(&mut fs::File) -> std::io::Result<()>,
) -> Result<(), String> {
    let mut file = fs::File::create_new(path).map_err(|e| could_not("create", path, e))?;
    match write(&mut file) {
        Ok(()) => Ok(()),
        Err(e) => {
            drop(file);
            match fs::remove_file(path) {
                Ok(()) => Err(format!(
                    "{} The partial file was removed.",
                    could_not("write", path, e)
                )),
                Err(r) => Err(format!(
                    "{} The partial file could not be removed: {r}.",
                    could_not("write", path, e)
                )),
            }
        }
    }
}

fn hidden_name(name: &str, n: u32) -> String {
    let head = format!(".oryn-undo-{}-{n}-", std::process::id());
    let mut tail = String::new();
    for c in name.chars() {
        if head.len() + tail.len() + c.len_utf8() > 255 {
            break;
        }
        tail.push(c);
    }
    format!("{head}{tail}")
}

fn park(path: &Path) -> Result<PathBuf, String> {
    let name = name_of(path);
    let mut n = 0;
    loop {
        let to = path.with_file_name(hidden_name(&name, n));
        match rename_to_free_name(path, &to) {
            Ok(()) => return Ok(to),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(could_not("set aside", path, e)),
        }
    }
}

fn partly_removed(home: &Path, hidden: &Path, e: &str) -> String {
    format!(
        "Could not remove \u{201c}{}\u{201d}: {e}. What is left of it stays at \u{201c}{}\u{201d} and will not be put back.",
        name_of(home),
        hidden.display()
    )
}

fn removal_failed(home: &Path, hidden: &Path, e: &str, back: &std::io::Result<()>) -> String {
    let name = name_of(home);
    match back {
        Ok(()) => format!(
            "Could not remove \u{201c}{name}\u{201d}: {e}. It was put back under its own name."
        ),
        Err(r) => format!(
            "Could not remove \u{201c}{name}\u{201d}: {e}. It could not be put back: {r}. It is still at \u{201c}{}\u{201d}.",
            name_of(hidden)
        ),
    }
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
        was: Option<u64>,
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
        parked: Option<PathBuf>,
    },
    Created {
        path: PathBuf,
        folder: bool,
        stamp: u64,
        content: Option<Vec<u8>>,
        parked: Option<PathBuf>,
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
        Change::moved_was(from, to, None)
    }

    pub fn moved_was(from: &Path, to: &Path, was: Option<u64>) -> Option<Change> {
        let stamp = shallow_stamp(to)?;
        Some(Change::Moved {
            from: from.to_path_buf(),
            to: to.to_path_buf(),
            stamp,
            case_only: is_case_alias(from, to),
            was,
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
            parked: None,
        })
    }

    pub fn created(path: &Path, folder: bool) -> Option<Change> {
        let stamp = stamp(path)?;
        let content = if folder { None } else { keep_content(path) };
        Some(Change::Created {
            path: path.to_path_buf(),
            folder,
            stamp,
            content,
            parked: None,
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

    fn folder_stamp_at(&self, undo: bool) -> Option<u64> {
        match self {
            Change::Moved {
                from, to, stamp, ..
            } => {
                let at = if undo { to } else { from };
                at.symlink_metadata()
                    .is_ok_and(|m| m.is_dir())
                    .then_some(*stamp)
            }
            _ => None,
        }
    }

    fn undo_check(&self) -> Result<(), String> {
        match self {
            Change::Moved {
                from,
                to,
                stamp,
                case_only,
                ..
            } => {
                expect_shallow(to, *stamp)?;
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
            Change::Copied {
                src,
                dst,
                src_stamp,
                dst_stamp,
                ..
            } => {
                expect_original(src, *src_stamp)?;
                expect_stamp(dst, *dst_stamp)
            }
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
                ..
            } => {
                move_to(to, from, *case_only)?;
                *stamp = shallow_now(from)?;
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
            Change::Copied { dst, parked, .. } => *parked = Some(park(dst)?),
            Change::Created { path, parked, .. } => *parked = Some(park(path)?),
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

    fn kept_len(&self) -> u64 {
        match self {
            Change::Created {
                content: Some(bytes),
                ..
            } => bytes.len() as u64,
            _ => 0,
        }
    }

    fn drop_kept(&mut self) -> u64 {
        match self {
            Change::Created { content, .. } => content.take().map_or(0, |b| b.len() as u64),
            _ => 0,
        }
    }

    fn parked_slot(&mut self) -> Option<(&Path, &mut Option<PathBuf>, u64)> {
        match self {
            Change::Copied {
                dst,
                dst_stamp,
                parked,
                ..
            } => Some((dst, parked, *dst_stamp)),
            Change::Created {
                path,
                stamp,
                parked,
                ..
            } => Some((path, parked, *stamp)),
            _ => None,
        }
    }

    fn put_home(&mut self) -> Result<(), String> {
        if let Some((home, parked, _)) = self.parked_slot() {
            if let Some(hidden) = parked.as_deref() {
                rename_to_free_name(hidden, home).map_err(|e| could_not("put back", home, e))?;
                *parked = None;
            }
        }
        Ok(())
    }

    fn discard_parked(&mut self, remove_it: Dropper<'_>) -> Result<(), String> {
        if let Some((home, parked, want)) = self.parked_slot() {
            if let Some(hidden) = parked.clone() {
                if let Err(e) = remove_it(&hidden) {
                    if stamp(&hidden) != Some(want) {
                        return Err(partly_removed(home, &hidden, &e));
                    }
                    let back = rename_to_free_name(&hidden, home);
                    if back.is_ok() {
                        *parked = None;
                    }
                    return Err(removal_failed(home, &hidden, &e, &back));
                }
                *parked = None;
            }
        }
        Ok(())
    }

    fn discard_rollback(&mut self, remove_it: Dropper<'_>) -> Result<(), String> {
        if let Some((home, parked, want)) = self.parked_slot() {
            if let Some(hidden) = parked.clone() {
                if let Err(e) = remove_it(&hidden) {
                    if stamp(&hidden) != Some(want) {
                        *parked = None;
                        return Err(partly_removed(home, &hidden, &e));
                    }
                    return Err(format!(
                        "Could not remove the temporary file \u{201c}{}\u{201d}: {e}. It is kept there until the next Redo.",
                        name_of(&hidden)
                    ));
                }
                *parked = None;
            }
        }
        Ok(())
    }

    fn is_parked(&mut self) -> bool {
        self.parked_slot()
            .is_some_and(|(_, parked, _)| parked.is_some())
    }

    fn parked_whole(&mut self) -> bool {
        self.parked_slot().is_some_and(|(_, parked, want)| {
            parked
                .as_deref()
                .is_some_and(|hidden| stamp(hidden) == Some(want))
        })
    }

    fn restamp(&mut self) {
        match self {
            Change::Created {
                path, stamp: old, ..
            } => *old = stamp(path).unwrap_or(*old),
            Change::Copied { dst, dst_stamp, .. } => *dst_stamp = stamp(dst).unwrap_or(*dst_stamp),
            _ => {}
        }
    }

    fn redo_check(&self) -> Result<(), String> {
        match self {
            Change::Moved { from, stamp, .. } => expect_shallow(from, *stamp),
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
                dst_stamp,
                parked,
            } => {
                expect_stamp(src, *src_stamp)?;
                expect_unchanged_parked(dst, parked.as_deref(), *dst_stamp)?;
                expect_free(dst)
            }
            Change::Created {
                path,
                folder,
                content,
                stamp,
                parked,
            } => {
                expect_unchanged_parked(path, parked.as_deref(), *stamp)?;
                expect_free(path)?;
                match content {
                    None if !*folder => Err(not_kept(path)),
                    _ => Ok(()),
                }
            }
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
                ..
            } => {
                move_to(from, to, *case_only)?;
                *stamp = shallow_now(to)?;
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
                parked,
                ..
            } => {
                if let Some(from) = parked.as_deref() {
                    rename_to_free_name(from, &*dst).map_err(|e| could_not("put back", dst, e))?;
                    *parked = None;
                } else {
                    copy_to(src, dst)?;
                    *dst_stamp = stamp_now(dst)?;
                }
            }
            Change::Created {
                path,
                folder,
                stamp,
                content,
                parked,
            } => {
                if let Some(from) = parked.as_deref() {
                    rename_to_free_name(from, &*path)
                        .map_err(|e| could_not("put back", path, e))?;
                    *parked = None;
                } else if *folder {
                    fs::create_dir(&*path).map_err(|e| e.to_string())?;
                } else {
                    let bytes = content.as_deref().ok_or_else(|| not_kept(path))?;
                    make_file(path, bytes)?;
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

fn folder_stamps(changes: &[Change], undo: bool) -> Vec<Option<u64>> {
    changes.iter().map(|c| c.folder_stamp_at(undo)).collect()
}

fn shifts_since(before: &[Option<u64>], changes: &[Change]) -> Vec<(u64, u64)> {
    before
        .iter()
        .zip(changes)
        .filter_map(|(old, change)| match (old, change) {
            (Some(old), Change::Moved { stamp, .. }) if old != stamp => Some((*old, *stamp)),
            _ => None,
        })
        .collect()
}

fn recorded_shifts(changes: &[Change]) -> Vec<(u64, u64)> {
    changes
        .iter()
        .filter_map(|change| match change {
            Change::Moved {
                stamp,
                was: Some(old),
                ..
            } if old != stamp => Some((*old, *stamp)),
            _ => None,
        })
        .collect()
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

fn split_undone(
    changes: Vec<Change>,
    remove_it: Dropper<'_>,
) -> (Vec<Change>, Vec<Change>, Vec<String>) {
    let (mut undone, mut kept, mut errors) = (Vec::new(), Vec::new(), Vec::new());
    for mut change in changes {
        match change.discard_parked(remove_it) {
            Ok(()) => undone.push(change),
            Err(e) => {
                errors.push(e);
                if !change.is_parked() {
                    change.restamp();
                    kept.push(change);
                } else if change.parked_whole() {
                    kept.push(change);
                }
            }
        }
    }
    (undone, kept, errors)
}

#[derive(Clone, Debug)]
struct Entry {
    label: String,
    changes: Vec<Change>,
}

#[derive(Debug)]
pub struct Journal {
    done: Vec<Entry>,
    undone: Vec<Entry>,
    budget: u64,
    committed: Vec<(PathBuf, PathBuf)>,
}

impl Default for Journal {
    fn default() -> Self {
        Self::with_budget(KEEP_BUDGET)
    }
}

impl Journal {
    pub fn with_budget(budget: u64) -> Self {
        Journal {
            done: Vec::new(),
            undone: Vec::new(),
            budget,
            committed: Vec::new(),
        }
    }

    pub fn record(&mut self, label: impl Into<String>, changes: Vec<Change>) {
        if changes.is_empty() {
            return;
        }
        self.follow(&recorded_shifts(&changes));
        self.done.push(Entry {
            label: label.into(),
            changes,
        });
        if self.done.len() > LIMIT {
            self.done.remove(0);
        }
        self.undone.clear();
        self.keep_within_budget();
    }

    fn follow(&mut self, shifts: &[(u64, u64)]) {
        let moved = self
            .done
            .iter_mut()
            .chain(self.undone.iter_mut())
            .flat_map(|e| e.changes.iter_mut());
        for change in moved {
            if let Change::Moved { stamp, .. } = change {
                if let Some((_, new)) = shifts.iter().find(|(old, _)| old == stamp) {
                    *stamp = *new;
                }
            }
        }
    }

    fn keep_within_budget(&mut self) {
        let mut kept: u64 = self
            .done
            .iter()
            .flat_map(|e| &e.changes)
            .map(Change::kept_len)
            .sum();
        for change in self.done.iter_mut().flat_map(|e| e.changes.iter_mut()) {
            if kept <= self.budget {
                break;
            }
            kept -= change.drop_kept();
        }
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

    pub fn committed_moves(&self) -> &[(PathBuf, PathBuf)] {
        &self.committed
    }

    pub fn undo(&mut self) -> Result<String, String> {
        self.undo_with(&rename_to_free_name, &remove_for_good)
    }

    fn undo_with(&mut self, mv: Mover<'_>, remove_it: Dropper<'_>) -> Result<String, String> {
        self.committed.clear();
        let last = self.done.last_mut().ok_or("Nothing to undo.")?;
        last.changes.iter_mut().try_for_each(Change::put_home)?;
        last.changes.iter().try_for_each(Change::undo_check)?;
        let mut entry = self.done.pop().ok_or("Nothing to undo.")?;
        let before = folder_stamps(&entry.changes, true);
        let applied = apply(&mut entry.changes, true, mv);
        let shifts = shifts_since(&before, &entry.changes);
        if let Err(e) = applied {
            self.done.push(entry);
            self.follow(&shifts);
            return Err(e);
        }
        let (undone, kept, errors) = split_undone(entry.changes, remove_it);
        if !errors.is_empty() {
            self.committed = undone
                .iter()
                .rev()
                .flat_map(Change::moved_pairs)
                .map(|(from, to)| (to, from))
                .collect();
        }
        let text = format!("Undid {}.", entry.label);
        if !kept.is_empty() {
            self.done.push(Entry {
                label: entry.label.clone(),
                changes: kept,
            });
        }
        if !undone.is_empty() {
            self.undone.push(Entry {
                label: entry.label,
                changes: undone,
            });
        }
        self.follow(&shifts);
        match errors.is_empty() {
            true => Ok(text),
            false => Err(errors.join(" ")),
        }
    }

    pub fn redo(&mut self) -> Result<String, String> {
        self.redo_with(&rename_to_free_name, &remove_for_good)
    }

    fn redo_with(&mut self, mv: Mover<'_>, remove_it: Dropper<'_>) -> Result<String, String> {
        self.committed.clear();
        let last = self.undone.last().ok_or("Nothing to redo.")?;
        last.changes.iter().try_for_each(Change::redo_check)?;
        let mut entry = self.undone.pop().ok_or("Nothing to redo.")?;
        let before = folder_stamps(&entry.changes, false);
        let applied = apply(&mut entry.changes, false, mv);
        let shifts = shifts_since(&before, &entry.changes);
        match applied {
            Ok(()) => {
                entry.changes.iter_mut().for_each(Change::restamp);
                let text = format!("Redid {}.", entry.label);
                self.done.push(entry);
                self.follow(&shifts);
                Ok(text)
            }
            Err(e) => {
                let mut errors = vec![e];
                errors.extend(
                    entry
                        .changes
                        .iter_mut()
                        .filter_map(|c| c.discard_rollback(remove_it).err()),
                );
                self.undone.push(entry);
                self.follow(&shifts);
                Err(errors.join(" "))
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

    #[test]
    fn undo_of_a_moved_folder_moves_it_back_with_what_changed_inside() {
        let t = tmp();
        let (a, b) = (t.path().join("a"), t.path().join("b"));
        fs::create_dir_all(&a).unwrap();
        fs::write(a.join("one.txt"), "one").unwrap();
        fs::rename(&a, &b).unwrap();
        let mut j = Journal::default();
        j.record("Move of 1 item", vec![Change::moved(&a, &b).unwrap()]);
        fs::write(b.join("two.txt"), "two").unwrap();
        fs::write(b.join("one.txt"), "edited").unwrap();
        j.undo().unwrap();
        assert!(!b.exists());
        assert_eq!(fs::read_to_string(a.join("one.txt")).unwrap(), "edited");
        assert_eq!(fs::read_to_string(a.join("two.txt")).unwrap(), "two");
    }

    #[test]
    fn undo_of_a_moved_folder_stops_when_a_file_took_its_place() {
        let t = tmp();
        let (a, b) = (t.path().join("a"), t.path().join("b"));
        fs::create_dir_all(&a).unwrap();
        fs::rename(&a, &b).unwrap();
        let mut j = Journal::default();
        j.record("Move of 1 item", vec![Change::moved(&a, &b).unwrap()]);
        fs::remove_dir(&b).unwrap();
        fs::write(&b, "now a file").unwrap();
        let err = j.undo().unwrap_err();
        assert!(err.contains("changed"), "{err}");
        assert_eq!(fs::read_to_string(&b).unwrap(), "now a file");
    }

    #[test]
    fn undo_of_a_moved_folder_stops_when_another_folder_took_its_place() {
        let t = tmp();
        let (a, b, kept) = (
            t.path().join("a"),
            t.path().join("b"),
            t.path().join("kept"),
        );
        fs::create_dir_all(&a).unwrap();
        fs::rename(&a, &b).unwrap();
        let mut j = Journal::default();
        j.record("Move of 1 item", vec![Change::moved(&a, &b).unwrap()]);
        fs::rename(&b, &kept).unwrap();
        fs::create_dir(&b).unwrap();
        fs::write(b.join("new.txt"), "new").unwrap();
        let err = j.undo().unwrap_err();
        assert!(err.contains("changed"), "{err}");
        assert_eq!(fs::read_to_string(b.join("new.txt")).unwrap(), "new");
    }

    #[test]
    fn a_folder_stamp_ignores_what_is_inside_and_a_file_stamp_does_not() {
        let t = tmp();
        let (dir, file) = (t.path().join("dir"), t.path().join("file.txt"));
        fs::create_dir(&dir).unwrap();
        fs::write(&file, "one").unwrap();
        let (dir_before, file_before) = (shallow_stamp(&dir), shallow_stamp(&file));
        fs::write(dir.join("inside.txt"), "two").unwrap();
        fs::write(&file, "one, longer").unwrap();
        assert_eq!(shallow_stamp(&dir), dir_before);
        assert_ne!(shallow_stamp(&file), file_before);
        assert_eq!(shallow_stamp(&t.path().join("nope")), None);
    }

    #[test]
    fn a_folder_whose_identity_cannot_be_read_gets_no_stamp_so_undo_refuses() {
        assert_eq!(folder_stamp(None), None);
        let known = folder_stamp(Some(entry_id_for_test()));
        assert!(known.is_some());
    }

    fn entry_id_for_test() -> EntryId {
        let t = tmp();
        let meta = t.path().symlink_metadata().unwrap();
        entry_id(t.path(), &meta).unwrap()
    }

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn undo_and_redo_of_a_large_batch_rename_bring_every_name_and_content_back() {
        let tmp = tmp();
        let dir = tmp.path();
        let pairs: Vec<(String, String)> = (0..400)
            .map(|i| (format!("a{i:03}.txt"), format!("b{i:03}.txt")))
            .collect();
        for (old, new) in &pairs {
            fs::write(dir.join(new), old).unwrap();
        }
        let mut j = Journal::default();
        j.record("Batch Rename", vec![Change::renamed(dir, &pairs).unwrap()]);
        j.undo().unwrap();
        let olds: Vec<String> = pairs.iter().map(|(old, _)| old.clone()).collect();
        let mut names = listed_names(dir);
        names.sort();
        assert_eq!(names, olds);
        for old in &olds {
            assert_eq!(fs::read_to_string(dir.join(old)).unwrap(), *old);
        }
        j.redo().unwrap();
        let news: Vec<String> = pairs.iter().map(|(_, new)| new.clone()).collect();
        let mut names = listed_names(dir);
        names.sort();
        assert_eq!(names, news);
        assert_eq!(
            fs::read_to_string(dir.join("b123.txt")).unwrap(),
            "a123.txt"
        );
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
                stamp: shallow_stamp(&upper).unwrap(),
                case_only: true,
                was: None,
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
            stamp: shallow_stamp(&b).unwrap(),
            case_only: false,
            was: None,
        };
        let c = t.path().join("c.txt");
        fs::write(&c, "two").unwrap();
        let good_two = Change::Moved {
            from: t.path().join("c-old.txt"),
            to: c.clone(),
            stamp: shallow_stamp(&c).unwrap(),
            case_only: false,
            was: None,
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
    fn a_copy_whose_original_is_gone_stops_the_undo_before_anything_moves() {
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
            parked: None,
        };
        let mut j = Journal::default();
        j.record("Mixed", vec![first, second]);
        let err = j.undo().unwrap_err();
        assert_eq!(
            err,
            "The original \u{201c}gone.txt\u{201d} is gone, so the copy was kept. Nothing was changed."
        );
        assert!(b.is_file() && dst.is_file());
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
        let err = j.undo_with(&broken, &remove_for_good).unwrap_err();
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
        let err = j.redo_with(&broken, &remove_for_good).unwrap_err();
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

    #[test]
    fn undo_of_a_copy_is_refused_when_its_original_is_gone() {
        let t = tmp();
        let (src, dst) = (t.path().join("a.txt"), t.path().join("copy.txt"));
        fs::write(&src, "precious").unwrap();
        fs::copy(&src, &dst).unwrap();
        let mut j = Journal::default();
        j.record("Copy of 1 item", vec![Change::copied(&src, &dst).unwrap()]);
        fs::remove_file(&src).unwrap();
        let err = j.undo().unwrap_err();
        assert_eq!(
            err,
            "The original \u{201c}a.txt\u{201d} is gone, so the copy was kept. Nothing was changed."
        );
        assert_eq!(fs::read_to_string(&dst).unwrap(), "precious");
        assert_eq!(j.undo_label(), Some("Copy of 1 item"));
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_undo_of_copies_keeps_every_copy_as_it_was() {
        use std::os::unix::fs::PermissionsExt;
        let t = tmp();
        let (a, b) = (t.path().join("a.txt"), t.path().join("b.txt"));
        let (d, e) = (t.path().join("d"), t.path().join("e"));
        fs::write(&a, "A").unwrap();
        fs::write(&b, "B").unwrap();
        fs::create_dir(&d).unwrap();
        fs::create_dir(&e).unwrap();
        let (copy_a, copy_b) = (d.join("a.txt"), e.join("b.txt"));
        fs::copy(&a, &copy_a).unwrap();
        fs::copy(&b, &copy_b).unwrap();
        let mut j = Journal::default();
        j.record(
            "Copy of 2 items",
            vec![
                Change::copied(&a, &copy_a).unwrap(),
                Change::copied(&b, &copy_b).unwrap(),
            ],
        );
        fs::set_permissions(&d, fs::Permissions::from_mode(0o555)).unwrap();
        let res = j.undo();
        fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(res.is_err());
        assert_eq!(fs::read_to_string(&copy_b).unwrap(), "B");
        assert_eq!(names_sorted(&e), ["b.txt"]);
        assert_eq!(names_sorted(&d), ["a.txt"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_undo_puts_back_a_created_file_it_had_set_aside() {
        use std::os::unix::fs::PermissionsExt;
        let t = tmp();
        let (src, e, made) = (
            t.path().join("b.txt"),
            t.path().join("e"),
            t.path().join("made.txt"),
        );
        fs::write(&src, "B").unwrap();
        fs::create_dir(&e).unwrap();
        fs::copy(&src, e.join("b.txt")).unwrap();
        fs::write(&made, "kept").unwrap();
        let mut j = Journal::default();
        j.record(
            "Copy and New file",
            vec![
                Change::copied(&src, &e.join("b.txt")).unwrap(),
                Change::created(&made, false).unwrap(),
            ],
        );
        fs::set_permissions(&e, fs::Permissions::from_mode(0o555)).unwrap();
        let res = j.undo();
        fs::set_permissions(&e, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(res.is_err());
        assert_eq!(fs::read_to_string(&made).unwrap(), "kept");
        assert_eq!(names_sorted(t.path()), ["b.txt", "e", "made.txt"]);
    }

    #[test]
    fn a_redo_of_a_pasted_text_brings_the_text_back() {
        let t = tmp();
        let pasted = t.path().join("Pasted text.txt");
        fs::write(&pasted, "pasted").unwrap();
        let mut j = Journal::default();
        j.record("Paste", vec![Change::created(&pasted, false).unwrap()]);
        j.undo().unwrap();
        assert!(!pasted.exists());
        j.redo().unwrap();
        assert_eq!(fs::read_to_string(&pasted).unwrap(), "pasted");
    }

    #[test]
    fn a_redo_of_a_file_too_large_to_keep_is_refused_and_makes_nothing() {
        let t = tmp();
        let big = t.path().join("big.bin");
        fs::write(&big, vec![7u8; KEEP_LIMIT as usize + 1]).unwrap();
        let mut j = Journal::default();
        j.record("Paste", vec![Change::created(&big, false).unwrap()]);
        j.undo().unwrap();
        let err = j.redo().unwrap_err();
        assert_eq!(
            err,
            "\u{201c}big.bin\u{201d} could not be kept, so it cannot be made again. Nothing was changed."
        );
        assert!(!big.exists());
    }

    #[test]
    fn a_created_file_without_kept_content_is_never_made_empty() {
        let t = tmp();
        let file = t.path().join("made.txt");
        let mut change = Change::Created {
            path: file.clone(),
            folder: false,
            stamp: 0,
            content: None,
            parked: None,
        };
        assert!(change.redo_act(&rename_to_free_name).is_err());
        assert!(!file.exists());
    }

    #[test]
    fn the_journal_drops_the_kept_content_of_the_oldest_entries_over_its_budget() {
        let t = tmp();
        let (a, b) = (t.path().join("a.txt"), t.path().join("b.txt"));
        fs::write(&a, "123456").unwrap();
        fs::write(&b, "abcdef").unwrap();
        let mut j = Journal::with_budget(10);
        let copy = t.path().join("copy.txt");
        fs::copy(&a, &copy).unwrap();
        j.record("Copy of 1 item", vec![Change::copied(&a, &copy).unwrap()]);
        j.record(
            "New file \"a.txt\"",
            vec![Change::created(&a, false).unwrap()],
        );
        j.record(
            "New file \"b.txt\"",
            vec![Change::created(&b, false).unwrap()],
        );
        j.undo().unwrap();
        j.redo().unwrap();
        assert_eq!(fs::read_to_string(&b).unwrap(), "abcdef");
        j.undo().unwrap();
        j.undo().unwrap();
        let err = j.redo().unwrap_err();
        assert_eq!(
            err,
            "\u{201c}a.txt\u{201d} could not be kept, so it cannot be made again. Nothing was changed."
        );
        assert!(!a.exists());
    }

    #[test]
    fn a_leftover_hidden_name_does_not_block_a_later_undo() {
        let t = tmp();
        let (src, dst) = (t.path().join("a.txt"), t.path().join("copy.txt"));
        fs::write(&src, "data").unwrap();
        fs::copy(&src, &dst).unwrap();
        let leftover = t.path().join(hidden_name("copy.txt", 0));
        fs::write(&leftover, "someone's").unwrap();
        let mut j = Journal::default();
        j.record("Copy of 1 item", vec![Change::copied(&src, &dst).unwrap()]);
        j.undo().unwrap();
        assert!(!dst.exists());
        assert_eq!(fs::read_to_string(&leftover).unwrap(), "someone's");
    }

    #[test]
    fn an_undo_of_a_copy_with_a_long_name_sets_it_aside_and_redoes_it() {
        let t = tmp();
        let long = "n".repeat(250);
        let (src, dst) = (t.path().join("a.txt"), t.path().join(&long));
        fs::write(&src, "data").unwrap();
        fs::copy(&src, &dst).unwrap();
        let mut j = Journal::default();
        j.record("Copy of 1 item", vec![Change::copied(&src, &dst).unwrap()]);
        j.undo().unwrap();
        assert!(!dst.exists());
        j.redo().unwrap();
        assert_eq!(fs::read_to_string(&dst).unwrap(), "data");
        assert!(hidden_name(&long, 0).len() <= 255);
    }

    #[cfg(unix)]
    #[test]
    fn an_undo_that_cannot_set_a_copy_aside_says_which_file_it_is() {
        use std::os::unix::fs::PermissionsExt;
        let t = tmp();
        let (src, d) = (t.path().join("a.txt"), t.path().join("d"));
        fs::write(&src, "data").unwrap();
        fs::create_dir(&d).unwrap();
        fs::copy(&src, d.join("copy.txt")).unwrap();
        let mut j = Journal::default();
        j.record(
            "Copy of 1 item",
            vec![Change::copied(&src, &d.join("copy.txt")).unwrap()],
        );
        fs::set_permissions(&d, fs::Permissions::from_mode(0o555)).unwrap();
        let err = j.undo();
        fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(err
            .unwrap_err()
            .starts_with("Could not set aside \u{201c}copy.txt\u{201d}:"));
        assert_eq!(names_sorted(&d), ["copy.txt"]);
    }

    #[test]
    fn a_failed_write_removes_the_partial_file_it_made() {
        let t = tmp();
        let file = t.path().join("made.txt");
        let err = make_file_with(&file, |f| {
            f.write_all(b"part")?;
            Err(std::io::Error::other("disk full"))
        })
        .unwrap_err();
        assert_eq!(
            err,
            "Could not write \u{201c}made.txt\u{201d}: disk full. The partial file was removed."
        );
        assert!(!file.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_partial_file_that_cannot_be_removed_is_named() {
        use std::os::unix::fs::PermissionsExt;
        let t = tmp();
        let dir = t.path().join("d");
        fs::create_dir(&dir).unwrap();
        let file = dir.join("made.txt");
        let err = make_file_with(&file, |_| {
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o555))?;
            Err(std::io::Error::other("disk full"))
        })
        .unwrap_err();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(
            err.starts_with("Could not write \u{201c}made.txt\u{201d}: disk full. The partial file could not be removed:"),
            "{err}"
        );
        assert!(file.exists());
    }

    #[test]
    fn make_file_never_removes_a_file_it_did_not_make() {
        let t = tmp();
        let file = t.path().join("there.txt");
        fs::write(&file, "theirs").unwrap();
        let err = make_file(&file, b"mine").unwrap_err();
        assert!(
            err.starts_with("Could not create \u{201c}there.txt\u{201d}:"),
            "{err}"
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), "theirs");
    }

    #[test]
    fn a_copy_that_cannot_be_removed_is_put_back_and_the_undo_says_so() {
        let t = tmp();
        let (src, dst) = (t.path().join("a.txt"), t.path().join("copy.txt"));
        fs::write(&src, "data").unwrap();
        fs::copy(&src, &dst).unwrap();
        let mut j = Journal::default();
        j.record("Copy of 1 item", vec![Change::copied(&src, &dst).unwrap()]);
        let refuse = |_: &Path| -> Result<(), String> { Err("denied".into()) };
        let err = j.undo_with(&rename_to_free_name, &refuse).unwrap_err();
        assert_eq!(
            err,
            "Could not remove \u{201c}copy.txt\u{201d}: denied. It was put back under its own name."
        );
        assert_eq!(fs::read_to_string(&dst).unwrap(), "data");
        assert_eq!(names_sorted(t.path()), ["a.txt", "copy.txt"]);
        assert_eq!(j.undo_label(), Some("Copy of 1 item"));
    }

    #[test]
    fn a_failed_removal_that_cannot_be_put_back_names_the_hidden_file_and_keeps_both() {
        let t = tmp();
        let home = t.path().join("copy.txt");
        let hidden = t.path().join(hidden_name("copy.txt", 0));
        fs::write(&hidden, "parked").unwrap();
        fs::write(&home, "other").unwrap();
        let mut change = Change::Copied {
            src: t.path().join("a.txt"),
            dst: home.clone(),
            src_stamp: 0,
            dst_stamp: stamp(&hidden).unwrap(),
            parked: Some(hidden.clone()),
        };
        let refuse = |_: &Path| -> Result<(), String> { Err("denied".into()) };
        let err = change.discard_parked(&refuse).unwrap_err();
        assert!(
            err.starts_with(
                "Could not remove \u{201c}copy.txt\u{201d}: denied. It could not be put back:"
            ),
            "{err}"
        );
        assert!(err.ends_with(&format!(
            "It is still at \u{201c}{}\u{201d}.",
            hidden_name("copy.txt", 0)
        )));
        assert_eq!(fs::read_to_string(&hidden).unwrap(), "parked");
        assert_eq!(fs::read_to_string(&home).unwrap(), "other");
        assert!(change.is_parked() && change.parked_whole());
    }

    #[test]
    fn a_failed_step_whose_rollback_also_fails_says_both() {
        let t = tmp();
        write_each(t.path(), &["a.txt", "c.txt"]);
        let c = t.path().join("c.txt");
        let renamed = batch(t.path(), &[("a.txt", "b.txt")]);
        let moved = Change::moved(&t.path().join("nowhere/x.txt"), &c).unwrap();
        let mut j = Journal::default();
        j.record("Mixed", vec![moved, renamed]);
        let back_to_b_fails = |from: &Path, to: &Path| -> std::io::Result<()> {
            if to.file_name() == Some(std::ffi::OsStr::new("b.txt")) {
                return Err(std::io::Error::other("boom"));
            }
            rename_to_free_name(from, to)
        };
        let err = j.undo_with(&back_to_b_fails, &remove_for_good).unwrap_err();
        assert!(err.contains("Putting things back also failed"), "{err}");
        assert_eq!(j.undo_label(), Some("Mixed"));
    }

    #[test]
    fn a_created_file_that_cannot_be_put_back_on_redo_says_which_file_it_is() {
        let t = tmp();
        let made = t.path().join("made.txt");
        let mut change = Change::Created {
            path: made.clone(),
            folder: false,
            stamp: 0,
            content: Some(b"kept".to_vec()),
            parked: Some(t.path().join("missing")),
        };
        let err = change.redo_act(&rename_to_free_name).unwrap_err();
        assert!(
            err.starts_with("Could not put back \u{201c}made.txt\u{201d}:"),
            "{err}"
        );
        assert!(!made.exists());
    }

    #[test]
    fn a_change_that_was_never_parked_has_nothing_to_discard() {
        let t = tmp();
        let mut change = Change::Copied {
            src: t.path().join("a"),
            dst: t.path().join("b"),
            src_stamp: 0,
            dst_stamp: 0,
            parked: None,
        };
        assert!(change.discard_parked(&remove_for_good).is_ok());
    }

    #[test]
    fn a_copy_whose_removal_fails_stays_undoable_and_older_entries_still_undo() {
        let t = tmp();
        let (a, b) = (t.path().join("a.txt"), t.path().join("b.txt"));
        let (d, e) = (t.path().join("d"), t.path().join("e"));
        fs::write(&a, "A").unwrap();
        fs::write(&b, "B").unwrap();
        fs::create_dir(&d).unwrap();
        fs::create_dir(&e).unwrap();
        let (copy_a, copy_b) = (d.join("a.txt"), e.join("b.txt"));
        fs::copy(&a, &copy_a).unwrap();
        fs::copy(&b, &copy_b).unwrap();
        let old = t.path().join("old.txt");
        fs::write(&old, "old").unwrap();
        let mut j = Journal::default();
        j.record(
            "New file \"old.txt\"",
            vec![Change::created(&old, false).unwrap()],
        );
        j.record(
            "Copy of 2 items",
            vec![
                Change::copied(&a, &copy_a).unwrap(),
                Change::copied(&b, &copy_b).unwrap(),
            ],
        );
        let refuse_b = |p: &Path| -> Result<(), String> {
            if p.to_string_lossy().contains("b.txt") {
                return Err("denied".into());
            }
            remove_for_good(p)
        };
        let err = j.undo_with(&rename_to_free_name, &refuse_b).unwrap_err();
        assert_eq!(
            err,
            "Could not remove \u{201c}b.txt\u{201d}: denied. It was put back under its own name."
        );
        assert!(!copy_a.exists());
        assert_eq!(fs::read_to_string(&copy_b).unwrap(), "B");
        assert_eq!(j.redo_label(), Some("Copy of 2 items"));
        assert_eq!(j.undo_label(), Some("Copy of 2 items"));
        j.undo().unwrap();
        assert!(!copy_b.exists());
        j.undo().unwrap();
        assert!(!old.exists());
    }

    #[test]
    fn a_mixed_undo_redoes_the_move_and_keeps_the_copy_that_could_not_be_removed() {
        let t = tmp();
        let (orig, moved) = (t.path().join("orig.txt"), t.path().join("moved.txt"));
        let (src, copy, other) = (
            t.path().join("src.txt"),
            t.path().join("copy.txt"),
            t.path().join("other.txt"),
        );
        fs::write(&moved, "M").unwrap();
        fs::write(&src, "S").unwrap();
        fs::copy(&src, &copy).unwrap();
        fs::copy(&src, &other).unwrap();
        let mut j = Journal::default();
        j.record(
            "Move and copy",
            vec![
                Change::moved(&orig, &moved).unwrap(),
                Change::copied(&src, &copy).unwrap(),
                Change::copied(&src, &other).unwrap(),
            ],
        );
        let refuse_copy = |p: &Path| -> Result<(), String> {
            if p.to_string_lossy().contains("copy.txt") {
                return Err("denied".into());
            }
            remove_for_good(p)
        };
        let err = j.undo_with(&rename_to_free_name, &refuse_copy).unwrap_err();
        assert!(
            err.starts_with("Could not remove \u{201c}copy.txt\u{201d}: denied."),
            "{err}"
        );
        assert!(orig.is_file() && !moved.exists() && !other.exists());
        assert_eq!(j.committed_moves(), [(moved.clone(), orig.clone())]);
        assert_eq!(fs::read_to_string(&copy).unwrap(), "S");
        j.redo().unwrap();
        assert!(moved.is_file() && !orig.exists() && other.is_file());
        assert_eq!(j.undo_label(), Some("Move and copy"));
    }

    #[test]
    fn a_copy_that_cannot_be_put_back_stays_in_history_and_undoes_when_the_way_is_clear() {
        let t = tmp();
        let (src, dst) = (t.path().join("a.txt"), t.path().join("copy.txt"));
        let old = t.path().join("old.txt");
        fs::write(&src, "data").unwrap();
        fs::copy(&src, &dst).unwrap();
        fs::write(&old, "old").unwrap();
        let mut j = Journal::default();
        j.record(
            "New file \"old.txt\"",
            vec![Change::created(&old, false).unwrap()],
        );
        j.record("Copy of 1 item", vec![Change::copied(&src, &dst).unwrap()]);
        let blocked = |p: &Path| -> Result<(), String> {
            fs::write(p.with_file_name("copy.txt"), "in the way").unwrap();
            Err("denied".into())
        };
        let err = j.undo_with(&rename_to_free_name, &blocked).unwrap_err();
        assert!(err.contains("It is still at"), "{err}");
        assert_eq!(fs::read_to_string(&dst).unwrap(), "in the way");
        assert_eq!(j.undo_label(), Some("Copy of 1 item"));
        let again = j.undo().unwrap_err();
        assert!(
            again.starts_with("Could not put back \u{201c}copy.txt\u{201d}"),
            "{again}"
        );
        assert_eq!(fs::read_to_string(&dst).unwrap(), "in the way");
        assert_eq!(j.undo_label(), Some("Copy of 1 item"));
        fs::remove_file(&dst).unwrap();
        j.undo().unwrap();
        assert!(!dst.exists());
        assert_eq!(names_sorted(t.path()), ["a.txt", "old.txt"]);
        j.undo().unwrap();
        assert!(!old.exists());
    }

    #[test]
    fn undo_puts_a_parked_file_home_before_it_checks_anything() {
        let t = tmp();
        let (made, hidden) = (
            t.path().join("made.txt"),
            t.path().join(hidden_name("made.txt", 0)),
        );
        fs::write(&hidden, "kept").unwrap();
        let mut j = Journal::default();
        j.record(
            "New file",
            vec![Change::Created {
                path: made.clone(),
                folder: false,
                stamp: stamp(&hidden).unwrap(),
                content: Some(b"kept".to_vec()),
                parked: Some(hidden),
            }],
        );
        j.undo().unwrap();
        assert!(names_sorted(t.path()).is_empty());
        j.redo().unwrap();
        assert_eq!(fs::read_to_string(&made).unwrap(), "kept");
    }

    #[test]
    fn undo_never_replaces_a_file_that_took_the_place_of_a_parked_one() {
        let t = tmp();
        let (made, hidden) = (
            t.path().join("made.txt"),
            t.path().join(hidden_name("made.txt", 0)),
        );
        fs::write(&hidden, "kept").unwrap();
        fs::write(&made, "theirs").unwrap();
        let mut j = Journal::default();
        j.record(
            "New file",
            vec![Change::Created {
                path: made.clone(),
                folder: false,
                stamp: stamp(&hidden).unwrap(),
                content: None,
                parked: Some(hidden.clone()),
            }],
        );
        let err = j.undo().unwrap_err();
        assert!(
            err.starts_with("Could not put back \u{201c}made.txt\u{201d}"),
            "{err}"
        );
        assert_eq!(fs::read_to_string(&made).unwrap(), "theirs");
        assert_eq!(fs::read_to_string(&hidden).unwrap(), "kept");
        assert_eq!(j.undo_label(), Some("New file"));
    }

    fn folder_of_two(dir: &Path, name: &str) -> PathBuf {
        let folder = dir.join(name);
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("one.txt"), "1").unwrap();
        fs::write(folder.join("two.txt"), "2").unwrap();
        folder
    }

    fn removes_one_then_fails(p: &Path) -> Result<(), String> {
        fs::remove_file(p.join("one.txt")).unwrap();
        Err("denied".into())
    }

    #[test]
    fn a_folder_copy_removed_only_partly_is_not_put_back_and_leaves_history() {
        let t = tmp();
        let src = folder_of_two(t.path(), "src");
        let dst = t.path().join("copy");
        copy_to(&src, &dst).unwrap();
        let mut j = Journal::default();
        j.record("Copy of 1 item", vec![Change::copied(&src, &dst).unwrap()]);
        let err = j
            .undo_with(&rename_to_free_name, &removes_one_then_fails)
            .unwrap_err();
        let hidden = names_sorted(t.path())
            .into_iter()
            .find(|n| n.starts_with(".oryn-undo-"))
            .unwrap();
        assert!(
            err.contains(&t.path().join(&hidden).display().to_string()),
            "{err}"
        );
        assert!(err.contains("will not be put back"), "{err}");
        assert!(!dst.exists());
        assert_eq!(names_sorted(&t.path().join(&hidden)), ["two.txt"]);
        assert_eq!(j.undo_label(), None);
        assert_eq!(j.redo_label(), None);
    }

    #[test]
    fn a_folder_removal_that_failed_before_changing_anything_is_put_back_whole() {
        let t = tmp();
        let src = folder_of_two(t.path(), "src");
        let dst = t.path().join("copy");
        copy_to(&src, &dst).unwrap();
        let mut j = Journal::default();
        j.record("Copy of 1 item", vec![Change::copied(&src, &dst).unwrap()]);
        let refuse = |_: &Path| -> Result<(), String> { Err("denied".into()) };
        let err = j.undo_with(&rename_to_free_name, &refuse).unwrap_err();
        assert!(
            err.ends_with("It was put back under its own name."),
            "{err}"
        );
        assert_eq!(names_sorted(&dst), ["one.txt", "two.txt"]);
        assert_eq!(j.undo_label(), Some("Copy of 1 item"));
    }

    #[test]
    fn a_partly_removed_leftover_of_a_failed_redo_is_forgotten_and_the_next_redo_copies_again() {
        let t = tmp();
        let src = folder_of_two(t.path(), "src");
        let dst = t.path().join("copy");
        copy_to(&src, &dst).unwrap();
        let mut change = Change::copied(&src, &dst).unwrap();
        change.undo_act(&rename_to_free_name).unwrap();
        let err = change
            .discard_rollback(&removes_one_then_fails)
            .unwrap_err();
        assert!(err.contains("will not be put back"), "{err}");
        assert!(!change.is_parked());
        change.redo_check().unwrap();
        change.redo_act(&rename_to_free_name).unwrap();
        assert_eq!(names_sorted(&dst), ["one.txt", "two.txt"]);
    }

    #[test]
    fn a_whole_leftover_of_a_failed_redo_stays_parked_for_the_next_redo() {
        let t = tmp();
        let src = folder_of_two(t.path(), "src");
        let dst = t.path().join("copy");
        copy_to(&src, &dst).unwrap();
        let mut change = Change::copied(&src, &dst).unwrap();
        change.undo_act(&rename_to_free_name).unwrap();
        let refuse = |_: &Path| -> Result<(), String> { Err("denied".into()) };
        let err = change.discard_rollback(&refuse).unwrap_err();
        assert!(err.contains("kept there until the next Redo"), "{err}");
        assert!(change.is_parked());
    }

    #[test]
    fn redo_leaves_a_parked_file_that_was_edited_and_says_so() {
        let t = tmp();
        let src = folder_of_two(t.path(), "src");
        let dst = t.path().join("copy");
        copy_to(&src, &dst).unwrap();
        let mut change = Change::copied(&src, &dst).unwrap();
        change.undo_act(&rename_to_free_name).unwrap();
        let hidden = hidden_name("copy", 0);
        fs::write(t.path().join(&hidden).join("one.txt"), "edited").unwrap();
        let err = change.redo_check().unwrap_err();
        assert!(err.contains("was changed after this operation"), "{err}");
        assert!(!dst.exists());
        assert_eq!(
            fs::read_to_string(t.path().join(&hidden).join("one.txt")).unwrap(),
            "edited"
        );
    }

    #[test]
    fn redo_puts_back_a_parked_file_nobody_touched() {
        let t = tmp();
        let src = folder_of_two(t.path(), "src");
        let dst = t.path().join("copy");
        copy_to(&src, &dst).unwrap();
        let mut change = Change::copied(&src, &dst).unwrap();
        change.undo_act(&rename_to_free_name).unwrap();
        change.redo_check().unwrap();
    }

    #[test]
    fn a_non_parking_change_has_no_slot_and_nothing_to_put_home() {
        let t = tmp();
        let mut change = Change::EmptyFolder {
            path: t.path().join("e"),
        };
        assert!(!change.is_parked() && !change.parked_whole());
        assert!(change.put_home().is_ok());
        assert!(change.discard_rollback(&remove_for_good).is_ok());
    }

    #[test]
    fn undo_of_a_copy_is_refused_when_its_original_changed_since() {
        let t = tmp();
        let (src, dst) = (t.path().join("a.txt"), t.path().join("copy.txt"));
        fs::write(&src, "precious").unwrap();
        fs::copy(&src, &dst).unwrap();
        let mut j = Journal::default();
        j.record("Copy of 1 item", vec![Change::copied(&src, &dst).unwrap()]);
        fs::write(&src, "replaced by something else").unwrap();
        let err = j.undo().unwrap_err();
        assert_eq!(
            err,
            "The original \u{201c}a.txt\u{201d} changed since the copy, so the copy was kept. Nothing was changed."
        );
        assert_eq!(fs::read_to_string(&dst).unwrap(), "precious");
        assert_eq!(j.undo_label(), Some("Copy of 1 item"));
    }

    #[test]
    fn a_file_of_exactly_the_keep_limit_is_kept_and_one_byte_more_is_not() {
        let t = tmp();
        let (at, over) = (t.path().join("at.bin"), t.path().join("over.bin"));
        fs::write(&at, vec![1u8; KEEP_LIMIT as usize]).unwrap();
        fs::write(&over, vec![1u8; KEEP_LIMIT as usize + 1]).unwrap();
        assert_eq!(keep_content(&at).map(|b| b.len() as u64), Some(KEEP_LIMIT));
        assert!(keep_content(&over).is_none());
        assert!(keep_content(&t.path().join("missing")).is_none());
    }

    #[test]
    fn a_failed_step_reports_no_committed_move() {
        let t = tmp();
        let (orig, moved) = (t.path().join("orig.txt"), t.path().join("moved.txt"));
        fs::write(&moved, "M").unwrap();
        let mut j = Journal::default();
        j.record(
            "Move",
            vec![
                Change::moved(&orig, &moved).unwrap(),
                Change::created(&moved, false).unwrap(),
            ],
        );
        let nothing_moves =
            |_: &Path, _: &Path| -> std::io::Result<()> { Err(std::io::Error::other("boom")) };
        assert!(j.undo_with(&nothing_moves, &remove_for_good).is_err());
        assert!(j.committed_moves().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_redo_leaves_no_hidden_name_and_a_later_redo_works() {
        use std::os::unix::fs::PermissionsExt;
        let t = tmp();
        let (made, src, e) = (
            t.path().join("made.txt"),
            t.path().join("src.txt"),
            t.path().join("e"),
        );
        fs::write(&made, "kept").unwrap();
        fs::write(&src, "S").unwrap();
        fs::create_dir(&e).unwrap();
        fs::copy(&src, e.join("s.txt")).unwrap();
        let mut j = Journal::default();
        j.record(
            "Create and copy",
            vec![
                Change::created(&made, false).unwrap(),
                Change::copied(&src, &e.join("s.txt")).unwrap(),
            ],
        );
        j.undo().unwrap();
        fs::set_permissions(&e, fs::Permissions::from_mode(0o555)).unwrap();
        let res = j.redo();
        fs::set_permissions(&e, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(res.is_err());
        assert_eq!(names_sorted(t.path()), ["e", "src.txt"]);
        assert!(names_sorted(&e).is_empty());
        j.redo().unwrap();
        assert_eq!(fs::read_to_string(&made).unwrap(), "kept");
        assert_eq!(fs::read_to_string(e.join("s.txt")).unwrap(), "S");
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_redo_whose_leftover_cannot_be_removed_is_named_and_a_later_redo_restores_it() {
        use std::os::unix::fs::PermissionsExt;
        let t = tmp();
        let (made, src, e) = (
            t.path().join("made.txt"),
            t.path().join("src.txt"),
            t.path().join("e"),
        );
        fs::write(&made, "kept").unwrap();
        fs::write(&src, "S").unwrap();
        fs::create_dir(&e).unwrap();
        fs::copy(&src, e.join("s.txt")).unwrap();
        let mut j = Journal::default();
        j.record(
            "Create and copy",
            vec![
                Change::created(&made, false).unwrap(),
                Change::copied(&src, &e.join("s.txt")).unwrap(),
            ],
        );
        j.undo().unwrap();
        fs::set_permissions(&e, fs::Permissions::from_mode(0o555)).unwrap();
        let refuse = |_: &Path| -> Result<(), String> { Err("denied".into()) };
        let res = j.redo_with(&rename_to_free_name, &refuse);
        fs::set_permissions(&e, fs::Permissions::from_mode(0o755)).unwrap();
        let err = res.unwrap_err();
        assert!(
            err.contains("Could not remove the temporary file \u{201c}.oryn-undo-"),
            "{err}"
        );
        j.redo().unwrap();
        assert_eq!(fs::read_to_string(&made).unwrap(), "kept");
        assert_eq!(fs::read_to_string(e.join("s.txt")).unwrap(), "S");
    }
}
