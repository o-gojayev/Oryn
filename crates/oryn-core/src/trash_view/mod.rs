use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::format::{fmt_size, time_text};
use crate::services::fs_delete::remove_exact;
use crate::services::fs_rename::same_entry;
use crate::ui::rename::numbered_name;

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
use mac as sys;
#[cfg(target_os = "macos")]
pub use mac::{names as trash_names, note_trashed, record, root};

#[cfg(not(target_os = "macos"))]
mod os;
#[cfg(not(target_os = "macos"))]
use os as sys;

pub const UNKNOWN_ORIGIN: &str = "Original location unknown";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ident {
    pub inode: u64,
    pub created: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashEntry {
    pub ident: Option<Ident>,
    pub id: OsString,
    pub name: String,
    pub original: Option<PathBuf>,
    pub deleted: i64,
    pub size: Option<u64>,
    pub is_dir: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnClash {
    Replace,
    KeepBoth,
    Skip,
}

pub fn normalized(path: &Path) -> PathBuf {
    path.parent()
        .and_then(|parent| std::fs::canonicalize(parent).ok())
        .map(crate::undo::strip_verbatim)
        .zip(path.file_name())
        .map_or_else(|| path.to_path_buf(), |(parent, name)| parent.join(name))
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    lowered(&normalized(a)) == lowered(&normalized(b))
}

static SCOPE: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn set_scope(scope: Option<&Path>) {
    *SCOPE.lock() = scope.map(|dir| {
        std::fs::canonicalize(dir)
            .map(crate::undo::strip_verbatim)
            .unwrap_or_else(|_| dir.to_path_buf())
    });
}

#[cfg(windows)]
fn fold(text: String) -> String {
    text.to_lowercase()
}

#[cfg(not(windows))]
fn fold(text: String) -> String {
    text
}

fn lowered(path: &Path) -> String {
    fold(path.to_string_lossy().replace('\\', "/"))
}

fn in_scope(entry: &TrashEntry) -> bool {
    match &*SCOPE.lock() {
        None => true,
        Some(scope) => entry
            .original
            .as_deref()
            .is_some_and(|original| Path::new(&lowered(original)).starts_with(lowered(scope))),
    }
}

fn scoped(entries: &[TrashEntry]) -> Vec<TrashEntry> {
    entries.iter().filter(|e| in_scope(e)).cloned().collect()
}

impl TrashEntry {
    pub fn folder(&self) -> Option<&Path> {
        self.original.as_deref().and_then(Path::parent)
    }

    pub fn place(&self) -> String {
        self.folder()
            .map_or_else(|| UNKNOWN_ORIGIN.to_string(), |p| p.display().to_string())
    }

    pub fn restorable(&self) -> bool {
        self.original.is_some()
    }

    pub fn size_text(&self) -> String {
        match (self.is_dir, self.size) {
            (true, Some(1)) => "1 item".into(),
            (true, Some(n)) => format!("{n} items"),
            (_, size) => fmt_size(size),
        }
    }

    pub fn deleted_text(&self) -> String {
        match u64::try_from(self.deleted) {
            Ok(secs) if secs > 0 => time_text(UNIX_EPOCH + Duration::from_secs(secs)),
            _ => String::new(),
        }
    }
}

pub fn list() -> Result<Vec<TrashEntry>, String> {
    let mut entries: Vec<_> = sys::list()?.into_iter().filter(in_scope).collect();
    newest_first(&mut entries);
    Ok(entries)
}

fn newest_first(entries: &mut [TrashEntry]) {
    entries.sort_by(|a, b| b.deleted.cmp(&a.deleted).then_with(|| a.name.cmp(&b.name)));
}

pub fn clashes(entries: &[TrashEntry]) -> Vec<String> {
    scoped(entries)
        .into_iter()
        .filter(|e| {
            e.original
                .as_deref()
                .is_some_and(|o| o.symlink_metadata().is_ok())
        })
        .map(|e| e.name)
        .collect()
}

pub fn restore(entries: &[TrashEntry], on_clash: OnClash) -> Result<usize, String> {
    let entries = scoped(entries);
    if entries.iter().any(|e| !e.restorable()) {
        return Err(UNKNOWN_ORIGIN.into());
    }
    let mut restored = Vec::new();
    for entry in &entries {
        if let Some(path) = restore_one(entry, on_clash, &restored)? {
            restored.push(path);
        }
    }
    Ok(restored.len())
}

fn restore_one(
    entry: &TrashEntry,
    on_clash: OnClash,
    earlier: &[PathBuf],
) -> Result<Option<PathBuf>, String> {
    let original = entry.original.as_deref().unwrap_or(Path::new(""));
    let parent = original.parent().unwrap_or(Path::new(""));
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let taken = |name: &str| parent.join(name).symlink_metadata().is_ok();
    let ours = earlier
        .iter()
        .any(|p| same_entry(p, &parent.join(&entry.name)));
    let on_clash = match on_clash {
        OnClash::Replace if ours => OnClash::KeepBoth,
        other => other,
    };
    match (taken(&entry.name), on_clash) {
        (false, _) => {
            let landed = parent.join(&entry.name);
            sys::restore_as(entry, &entry.name).map(|()| Some(landed))
        }
        (true, OnClash::Skip) => Ok(None),
        (true, OnClash::Replace) => replace(
            entry,
            original,
            &numbered_name(".oryn-replaced", true, taken),
        )
        .map(|done| done.then(|| parent.join(&entry.name))),
        (true, OnClash::KeepBoth) => {
            let free = numbered_name(&entry.name, entry.is_dir, taken);
            let landed = parent.join(&free);
            sys::restore_as(entry, &free).map(|()| Some(landed))
        }
    }
}

fn replace(entry: &TrashEntry, original: &Path, aside: &str) -> Result<bool, String> {
    let backup = original.with_file_name(aside);
    std::fs::rename(original, &backup).map_err(|e| e.to_string())?;
    match sys::restore_as(entry, &entry.name) {
        Ok(()) => {
            remove_exact(&backup).map_err(|e| e.to_string())?;
            Ok(true)
        }
        Err(e) => {
            std::fs::rename(&backup, original).map_err(|e| e.to_string())?;
            Err(e)
        }
    }
}

pub fn purge(entries: &[TrashEntry]) -> Result<usize, String> {
    let entries = scoped(entries);
    sys::purge(&entries)?;
    Ok(entries.len())
}

pub fn empty() -> Result<usize, String> {
    purge(&list()?)
}

#[cfg(test)]
pub(crate) mod tests;
