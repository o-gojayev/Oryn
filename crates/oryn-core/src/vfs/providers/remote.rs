use anyhow::{anyhow, Result};
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::services::remote::mount;
use crate::services::remote::ops;
use crate::services::remote::session::RemoteSession;
use crate::vfs::types::{ArchiveEntry, FileItem, VirtualFileSystem};

pub const CLOSED: &str =
    "The connection to this server was closed. Open it again from the SFTP tool.";

pub struct RemoteProvider;

fn target(path: &str) -> Result<(String, String)> {
    mount::parse(Path::new(path)).ok_or_else(|| anyhow!("Not a server folder: {path}"))
}

fn mounted(id: &str) -> Result<Arc<Mutex<RemoteSession>>> {
    mount::session(id).ok_or_else(|| anyhow!(CLOSED))
}

const MAX_DEPTH: usize = 64;
const S_IFMT: u32 = 0o170000;
const S_IFLNK: u32 = 0o120000;

fn is_link(stat: &ssh2::FileStat) -> bool {
    stat.perm.is_some_and(|perm| perm & S_IFMT == S_IFLNK)
}

struct Walk<'a> {
    cancelled: &'a dyn Fn() -> bool,
    visit: &'a mut dyn FnMut(&str, ArchiveEntry<'_>) -> Result<()>,
    ancestors: Vec<PathBuf>,
    failures: Vec<String>,
}

impl Walk<'_> {
    fn folder(&mut self, session: &RemoteSession, dir: &Path, prefix: &str, depth: usize) {
        if depth > MAX_DEPTH {
            self.failures
                .push(format!("{prefix}: folders are nested too deep"));
            return;
        }
        let entries = match session.sftp().readdir(dir) {
            Ok(entries) => entries,
            Err(e) => {
                self.failures.push(format!("{prefix}: {e}"));
                return;
            }
        };
        for (path, stat) in entries {
            if (self.cancelled)() {
                return;
            }
            let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
                continue;
            };
            if name == "." || name == ".." {
                continue;
            }
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            let target = if is_link(&stat) {
                match session.sftp().stat(&path) {
                    Ok(target) => target,
                    Err(_) => continue,
                }
            } else {
                stat
            };
            if target.is_dir() {
                self.nested(session, &path, &rel, depth);
            } else {
                self.file(session, &path, &rel);
            }
        }
    }

    fn nested(&mut self, session: &RemoteSession, path: &Path, rel: &str, depth: usize) {
        let real = session
            .sftp()
            .realpath(path)
            .unwrap_or_else(|_| path.to_path_buf());
        if self.ancestors.contains(&real) {
            return;
        }
        if let Err(e) = (self.visit)(rel, ArchiveEntry::Dir) {
            self.failures.push(format!("{rel}: {e:#}"));
            return;
        }
        self.ancestors.push(real);
        self.folder(session, path, rel, depth + 1);
        self.ancestors.pop();
    }

    fn file(&mut self, session: &RemoteSession, path: &Path, rel: &str) {
        let result = session
            .sftp()
            .open(path)
            .map_err(anyhow::Error::from)
            .and_then(|mut file| (self.visit)(rel, ArchiveEntry::File(&mut file)));
        if let Err(e) = result {
            self.failures.push(format!("{rel}: {e:#}"));
        }
    }
}

fn walk_remote(
    session: &RemoteSession,
    dir: &str,
    cancelled: &dyn Fn() -> bool,
    visit: &mut dyn FnMut(&str, ArchiveEntry<'_>) -> Result<()>,
) -> Result<()> {
    let root = Path::new(dir);
    let real = session
        .sftp()
        .realpath(root)
        .unwrap_or_else(|_| root.to_path_buf());
    let mut walk = Walk {
        cancelled,
        visit,
        ancestors: vec![real],
        failures: Vec::new(),
    };
    walk.folder(session, root, "", 0);
    if walk.failures.is_empty() {
        Ok(())
    } else {
        Err(anyhow!("Could not copy: {}", walk.failures.join("; ")))
    }
}

impl VirtualFileSystem for RemoteProvider {
    fn read_dir(&self, path: &str) -> Result<Vec<FileItem>> {
        let (id, dir) = target(path)?;
        let session = mounted(&id)?;
        let guard = session.lock();
        let listing = ops::list_dir(&guard, &dir)?;
        Ok(listing
            .items
            .into_iter()
            .filter(|item| item.base != "..")
            .collect())
    }

    fn extract_to(&self, src_path: &str, dst: &Path) -> Result<()> {
        let (id, file) = target(src_path)?;
        let session = mounted(&id)?;
        let guard = session.lock();
        ops::download_file(&guard, &file, dst)?;
        Ok(())
    }

    fn walk_under(
        &self,
        src_path: &str,
        cancelled: &dyn Fn() -> bool,
        visit: &mut dyn FnMut(&str, ArchiveEntry<'_>) -> Result<()>,
    ) -> Result<()> {
        let (id, dir) = target(src_path)?;
        let session = mounted(&id)?;
        let guard = session.lock();
        walk_remote(&guard, &dir, cancelled, visit)
    }
}
