use anyhow::{anyhow, Result};
use parking_lot::Mutex;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::fs_safe::SafeRoot;
use crate::services::remote::mount;
use crate::services::remote::ops;
use crate::services::remote::session::RemoteSession;
use crate::vfs::types::{ArchiveEntry, FileItem, VirtualFileSystem};

pub const CLOSED: &str =
    "The connection to this server was closed. Open it again from the SFTP tool.";

const MAX_DEPTH: usize = 64;
const WHOLE_FILE: u64 = u64::MAX - 1;
const LIBSSH2_FX_NO_SUCH_FILE: i32 = 2;
const S_IFMT: u32 = 0o170000;
const S_IFLNK: u32 = 0o120000;

pub struct RemoteProvider;

fn target(path: &str) -> Result<(String, String)> {
    mount::parse(Path::new(path)).ok_or_else(|| anyhow!("Not a server folder: {path}"))
}

fn mounted(id: &str) -> Result<Arc<Mutex<RemoteSession>>> {
    mount::session(id).ok_or_else(|| anyhow!(CLOSED))
}

fn is_no_such_file(err: &ssh2::Error) -> bool {
    matches!(err.code(), ssh2::ErrorCode::SFTP(code) if code == LIBSSH2_FX_NO_SUCH_FILE)
}

fn is_link(stat: &ssh2::FileStat) -> bool {
    stat.perm.is_some_and(|perm| perm & S_IFMT == S_IFLNK)
}

struct Cancellable<'a, R: Read> {
    inner: R,
    cancelled: &'a dyn Fn() -> bool,
}

impl<R: Read> Read for Cancellable<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if (self.cancelled)() {
            return Err(std::io::Error::other("cancelled"));
        }
        self.inner.read(buf)
    }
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
        let named = entries.into_iter().filter_map(|(path, stat)| {
            let name = path.file_name()?.to_string_lossy().into_owned();
            Some((path, stat, name))
        });
        for (path, stat, name) in named {
            if (self.cancelled)() {
                return;
            }
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            let target = if is_link(&stat) {
                match session.sftp().stat(&path) {
                    Ok(target) => target,
                    Err(e) if is_no_such_file(&e) => {
                        self.dangling(session, &path, &rel);
                        continue;
                    }
                    Err(e) => {
                        self.failures.push(format!("{rel}: {e}"));
                        continue;
                    }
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
        let real = match session.sftp().realpath(path) {
            Ok(real) => real,
            Err(e) => {
                self.failures.push(format!("{rel}: {e}"));
                return;
            }
        };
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

    fn dangling(&mut self, session: &RemoteSession, path: &Path, rel: &str) {
        let result = session
            .sftp()
            .readlink(path)
            .map_err(anyhow::Error::from)
            .and_then(|target| (self.visit)(rel, ArchiveEntry::Link(target)));
        if let Err(e) = result {
            self.failures.push(format!("{rel}: {e:#}"));
        }
    }

    fn file(&mut self, session: &RemoteSession, path: &Path, rel: &str) {
        let cancelled = self.cancelled;
        let result = session
            .sftp()
            .open(path)
            .map_err(anyhow::Error::from)
            .and_then(|file| {
                let mut reader = Cancellable {
                    inner: file,
                    cancelled,
                };
                (self.visit)(rel, ArchiveEntry::File(&mut reader))
            });
        if let Err(e) = result {
            if !(self.cancelled)() {
                self.failures.push(format!("{rel}: {e:#}"));
            }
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
        .map_err(|e| anyhow!("Could not copy: {dir}: {e}"))?;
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
        let mut items = Vec::new();
        for entry in ops::list_entries(&guard, &dir)? {
            let mut item = entry.item;
            if entry.link {
                let Ok(target) = guard.sftp().stat(&entry.path) else {
                    continue;
                };
                item.is_dir = target.is_dir();
                item.size = if item.is_dir { None } else { target.size };
            }
            items.push(item);
        }
        ops::sort_items(&mut items);
        Ok(items)
    }

    fn extract_to(&self, src_path: &str, dst: &Path) -> Result<()> {
        self.extract_to_with(src_path, dst, &|| false)
    }

    fn extract_to_with(
        &self,
        src_path: &str,
        dst: &Path,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<()> {
        let (id, file) = target(src_path)?;
        let (Some(parent), Some(name)) = (dst.parent(), dst.file_name()) else {
            return Err(anyhow!("Invalid destination {}", dst.display()));
        };
        let session = mounted(&id)?;
        let guard = session.lock();
        let remote = guard.sftp().open(Path::new(&file))?;
        let mut reader = Cancellable {
            inner: remote,
            cancelled,
        };
        SafeRoot::open(parent)?.write_file(Path::new(name), &mut reader, WHOLE_FILE, None)?;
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
