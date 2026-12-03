use super::*;

pub(crate) fn listing_is_local(path: &Path) -> bool {
    !archive_view(path) && mount::parse(path).is_none()
}

pub(super) fn archive_view(path: &Path) -> bool {
    oryn_core::vfs::is_virtual(path) || oryn_core::vfs::is_archive_file(path)
}

pub(super) fn at_server_root(path: &Path) -> bool {
    mount::parse(path).is_some_and(|(_, dir)| dir == "/")
}

#[cfg(test)]
static HELD: parking_lot::Mutex<Vec<(PathBuf, futures::channel::oneshot::Receiver<()>)>> =
    parking_lot::Mutex::new(Vec::new());

#[cfg(test)]
pub fn hold_listing(path: &Path) -> futures::channel::oneshot::Sender<()> {
    let (release, gate) = futures::channel::oneshot::channel();
    HELD.lock().push((path.to_path_buf(), gate));
    release
}

#[cfg(test)]
pub(super) async fn hold_back(path: &Path) {
    let gate = {
        let mut held = HELD.lock();
        held.iter()
            .position(|(p, _)| p == path)
            .map(|i| held.swap_remove(i).1)
    };
    if let Some(gate) = gate {
        let _ = gate.await;
    }
}

#[cfg(test)]
static HELD_WALKS: parking_lot::Mutex<VecDeque<futures::channel::oneshot::Receiver<()>>> =
    parking_lot::Mutex::new(VecDeque::new());

#[cfg(test)]
pub fn hold_next_walk() -> futures::channel::oneshot::Sender<()> {
    let (release, gate) = futures::channel::oneshot::channel();
    HELD_WALKS.lock().push_back(gate);
    release
}

#[cfg(test)]
pub(super) async fn hold_walk() {
    let gate = HELD_WALKS.lock().pop_front();
    if let Some(gate) = gate {
        let _ = gate.await;
    }
}

pub(super) fn read_listing(
    path: PathBuf,
    cx: &App,
) -> impl Future<Output = Result<Vec<Row>, String>> + use<> {
    let read = cx.background_spawn(async move {
        #[cfg(test)]
        hold_back(&path).await;
        read_rows(&path).map_err(|err| err.to_string())
    });
    let timeout = cx.background_executor().timer(LOAD_TIMEOUT);
    async move {
        match futures::future::select(read, timeout).await {
            futures::future::Either::Left((rows, _)) => rows,
            futures::future::Either::Right(_) => {
                Err(format!("timed out after {} s", LOAD_TIMEOUT.as_secs()))
            }
        }
    }
}

fn read_rows(path: &Path) -> anyhow::Result<Vec<Row>> {
    if archive_view(path) {
        use oryn_core::vfs::{VfsRouter, VirtualFileSystem};
        return Ok(VfsRouter::new()
            .read_dir(&path.to_string_lossy())?
            .into_iter()
            .map(|it| Row {
                hidden: oryn_core::hidden::is_hidden(&it.base, None),
                name: it.base.into(),
                is_dir: it.is_dir,
                is_parent: false,
                size: it.size,
                mtime_ms: rfc3339_millis(&it.mtime),
                stamp: 0,
                incomplete: false,
                mtime: it.mtime,
                cloud: CloudState::Local,
                link: LinkState::None,
                media: None,
            })
            .collect());
    }
    Ok(oryn_core::list_dir(path)?
        .into_iter()
        .map(|it| Row {
            name: it.name.into(),
            is_dir: it.is_dir,
            is_parent: false,
            size: it.size,
            mtime_ms: rfc3339_millis(&it.mtime),
            stamp: it.stamp,
            incomplete: false,
            mtime: it.mtime,
            cloud: it.cloud,
            link: it.link,
            media: None,
            hidden: it.hidden,
        })
        .collect())
}

pub fn materialize(path: &Path) -> Option<PathBuf> {
    if !oryn_core::vfs::is_virtual(path) {
        return Some(path.to_path_buf());
    }
    use oryn_core::vfs::{VfsRouter, VirtualFileSystem};
    let name = path.file_name()?.to_string_lossy().into_owned();
    let dst = crate::opener::temp_copy(&name)?;
    VfsRouter::new()
        .extract_to(&path.to_string_lossy(), &dst)
        .ok()?;
    Some(dst)
}

pub(super) fn git_marks(dir: &Path) -> HashMap<String, char> {
    use oryn_core::tools::repo;
    use oryn_core::ui::git_status::{GitFileEntry, tag_from_entry};
    let mut out = HashMap::new();
    let Some(root) = repo::root(dir) else {
        return out;
    };
    let Ok(status) = repo::status(&root) else {
        return out;
    };
    let root = root.canonicalize().unwrap_or(root);
    let here = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let Ok(rel) = here.strip_prefix(&root) else {
        return out;
    };
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let prefix = if parts.is_empty() {
        String::new()
    } else {
        format!("{}/", parts.join("/"))
    };
    for change in &status.changes {
        let Some(rest) = change.path.strip_prefix(prefix.as_str()) else {
            continue;
        };
        let base = rest.split('/').next().unwrap_or("");
        if base.is_empty() {
            continue;
        }
        let nested = rest.trim_end_matches('/') != base;
        let mark = tag_from_entry(&GitFileEntry {
            file: change.path.clone(),
            index: Some(change.staged),
            worktree: Some(change.unstaged),
        });
        let mark = if nested && mark != '?' { 'M' } else { mark };
        out.entry(base.to_string())
            .and_modify(|m| {
                if *m != mark {
                    *m = 'M'
                }
            })
            .or_insert(mark);
    }
    out
}
