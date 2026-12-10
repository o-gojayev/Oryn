use super::{apply_dates, is_finder_folder, plain, read_link_target, Guard, Landing, Places};
use crate::fs_safe::SafeRoot;
use anyhow::{anyhow, Result};
use sevenz_rust2::{ArchiveEntry, ArchiveReader, EntryDecision, Error, Password};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const MEMORY_LIMIT_KB: usize = 256 * 1024;
const UNIX_EXTENSION: u32 = 0x8000;
const TYPE_MASK: u32 = 0o170000;
const LINK_TYPE: u32 = 0o120000;

pub(crate) fn open(path: &Path) -> Result<ArchiveReader<File>> {
    let file = File::open(path)?;
    ArchiveReader::new_with_memory_limit(file, Password::empty(), MEMORY_LIMIT_KB)
        .map_err(plain_error)
}

pub(crate) fn plain_error(error: Error) -> anyhow::Error {
    match error {
        Error::PasswordRequired | Error::MaybeBadPassword(_) => anyhow!(
            "This 7z archive is locked with a password. Oryn can't open locked 7z archives yet."
        ),
        Error::BadSignature(_) => anyhow!("This file is not a 7z archive, or it is damaged."),
        other => anyhow!("Can't read the 7z archive: {other}"),
    }
}

fn unix_mode(entry: &ArchiveEntry) -> Option<u32> {
    let attributes = entry.windows_attributes();
    (entry.has_windows_attributes && attributes & UNIX_EXTENSION != 0).then_some(attributes >> 16)
}

pub(crate) fn is_link(entry: &ArchiveEntry) -> bool {
    unix_mode(entry).is_some_and(|mode| mode & TYPE_MASK == LINK_TYPE)
}

pub(crate) fn modified(entry: &ArchiveEntry) -> Option<SystemTime> {
    entry
        .has_last_modified_date
        .then(|| entry.last_modified_date().into())
}

pub(super) fn extract(
    path: &Path,
    root: &SafeRoot,
    out: &mut Landing,
    guard: &Guard,
) -> Result<()> {
    let mut reader = open(path)?;
    let mut dates = HashMap::new();
    let mut places = Places::default();
    let mut stopped = None;
    let walked = reader.for_each_entries_with_decision(|entry, data| {
        let mut data = guard.stream(data);
        let landed = guard
            .entry()
            .and_then(|()| land(entry, &mut data, root, out, &mut places, &mut dates))
            .and_then(|()| {
                let drained = io::copy(&mut data, &mut io::sink());
                guard.check()?;
                drained.map(drop).map_err(anyhow::Error::from)
            });
        Ok(match landed {
            Ok(()) => EntryDecision::Continue,
            Err(error) => {
                stopped = Some(error);
                EntryDecision::Stop
            }
        })
    });
    if let Some(error) = stopped {
        return Err(error);
    }
    walked.map_err(plain_error)?;
    apply_dates(root, &dates);
    Ok(())
}

fn land(
    entry: &ArchiveEntry,
    data: &mut impl Read,
    root: &SafeRoot,
    out: &mut Landing,
    places: &mut Places,
    dates: &mut HashMap<PathBuf, Option<SystemTime>>,
) -> Result<()> {
    if entry.is_anti_item() {
        return Ok(());
    }
    let name = entry.name().replace('\\', "/");
    let Some(rel) = out.plain(&name) else {
        return Ok(());
    };
    if is_finder_folder(&rel, entry.is_directory()) {
        return Ok(());
    }
    if entry.is_directory() {
        out.note(&name, root.create_dir_all(&rel).map(drop));
        dates.insert(plain(&rel), modified(entry));
    } else if !out.clashes(root, &name, &rel) {
        if is_link(entry) {
            let target = read_link_target(data).and_then(|target| {
                root.create_dir_all(rel.parent().unwrap_or(Path::new("")))?;
                Ok(target)
            });
            out.link(root, &name, &rel, target);
        } else {
            #[cfg(unix)]
            let mode = unix_mode(entry).map(|mode| mode & 0o7777);
            #[cfg(not(unix))]
            let mode: Option<u32> = None;
            let written = places.write(root, &rel, data, mode, modified(entry));
            out.note(&name, written);
        }
    }
    Ok(())
}
