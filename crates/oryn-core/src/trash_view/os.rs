use trash::os_limited;
use trash::{TrashItem, TrashItemSize};

use super::TrashEntry;

fn entry_of(item: TrashItem) -> TrashEntry {
    let (size, is_dir) = os_limited::metadata(&item)
        .ok()
        .map_or((None, false), |m| match m.size {
            TrashItemSize::Bytes(n) => (Some(n), false),
            TrashItemSize::Entries(n) => (Some(n as u64), true),
        });
    TrashEntry {
        ident: None,
        original: Some(super::normalized(&item.original_path())),
        name: item.name.to_string_lossy().into_owned(),
        deleted: item.time_deleted,
        id: item.id,
        size,
        is_dir,
    }
}

pub fn list() -> Result<Vec<TrashEntry>, String> {
    let items = os_limited::list().map_err(|e| e.to_string())?;
    Ok(items.into_iter().map(entry_of).collect())
}

fn items_of(entries: &[TrashEntry]) -> Result<Vec<TrashItem>, String> {
    let items = os_limited::list().map_err(|e| e.to_string())?;
    let found: Vec<_> = items
        .into_iter()
        .filter(|item| entries.iter().any(|e| e.id == item.id))
        .collect();
    if found.len() < entries.len() {
        return Err("The item is no longer in the Trash.".into());
    }
    Ok(found)
}

pub fn restore_as(entry: &TrashEntry, name: &str) -> Result<(), String> {
    let mut items = items_of(std::slice::from_ref(entry))?;
    if name != entry.name {
        items.iter_mut().for_each(|item| item.name = name.into());
    }
    os_limited::restore_all(items).map_err(|e| e.to_string())
}

pub fn purge(entries: &[TrashEntry]) -> Result<(), String> {
    os_limited::purge_all(items_of(entries)?).map_err(|e| e.to_string())
}
