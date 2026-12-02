use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DirSizeSummary {
    pub bytes: u64,
    pub files: u64,
    pub dirs: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiskSpaceNode {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub files: u64,
    pub dirs: u64,
    pub is_dir: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiskSpaceAnalysis {
    pub ok: bool,
    pub path: String,
    pub total_size: u64,
    pub total_files: u64,
    pub total_dirs: u64,
    pub items: Vec<DiskSpaceNode>,
}

pub fn analyze_directory(root: &Path) -> std::io::Result<DiskSpaceAnalysis> {
    let mut items = Vec::new();
    let entries = std::fs::read_dir(root)?;

    let mut dir_entries = Vec::new();

    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();

        let Ok(ft) = entry.file_type() else {
            continue;
        };

        if ft.is_symlink() {
            continue;
        }

        if ft.is_dir() {
            dir_entries.push((name, path));
        } else {
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            items.push(DiskSpaceNode {
                name,
                path: path.to_string_lossy().to_string(),
                size,
                files: 1,
                dirs: 0,
                is_dir: false,
            });
        }
    }

    if !dir_entries.is_empty() {
        use std::sync::Mutex as StdMutex;
        let queue = StdMutex::new(dir_entries);
        let dir_nodes = StdMutex::new(Vec::new());

        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .min(8);

        std::thread::scope(|scope| {
            for _ in 0..workers {
                let queue = &queue;
                let dir_nodes = &dir_nodes;
                scope.spawn(move || loop {
                    let next = {
                        let mut guard = queue.lock().unwrap();
                        guard.pop()
                    };
                    let Some((name, path)) = next else {
                        break;
                    };
                    let summary = path_size(&path);
                    let mut guard = dir_nodes.lock().unwrap();
                    guard.push(DiskSpaceNode {
                        name,
                        path: path.to_string_lossy().to_string(),
                        size: summary.bytes,
                        files: summary.files,
                        dirs: summary.dirs,
                        is_dir: true,
                    });
                });
            }
        });

        let mut dirs_done = dir_nodes.into_inner().unwrap();
        items.append(&mut dirs_done);
    }

    items.sort_by_key(|a| std::cmp::Reverse(a.size));

    let mut total_size = 0u64;
    let mut total_files = 0u64;
    let mut total_dirs = 0u64;

    for it in &items {
        total_size += it.size;
        total_files += it.files;
        total_dirs += if it.is_dir { it.dirs + 1 } else { 0 };
    }

    Ok(DiskSpaceAnalysis {
        ok: true,
        path: root.to_string_lossy().to_string(),
        total_size,
        total_files,
        total_dirs,
        items,
    })
}

pub fn path_size(root: &Path) -> DirSizeSummary {
    let Ok(meta) = std::fs::symlink_metadata(root) else {
        return DirSizeSummary::default();
    };
    if !meta.is_dir() {
        return DirSizeSummary {
            bytes: meta.len(),
            files: 1,
            dirs: 0,
        };
    }
    dir_size(root)
}

pub fn folder_size(root: &Path, cancelled: &AtomicBool) -> Option<DirSizeSummary> {
    let Ok(meta) = std::fs::metadata(root) else {
        return Some(DirSizeSummary::default());
    };
    if !meta.is_dir() {
        return Some(DirSizeSummary {
            bytes: meta.len(),
            files: 1,
            dirs: 0,
        });
    }
    let scan = Scan {
        cancelled,
        device: Some(device_of(&meta)),
    };
    let summary = walk(root, &scan);
    (!cancelled.load(Ordering::Relaxed)).then_some(summary)
}

#[cfg(unix)]
fn device_of(meta: &std::fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::dev(meta)
}

#[cfg(not(unix))]
fn device_of(_: &std::fs::Metadata) -> u64 {
    0
}

static NEVER: AtomicBool = AtomicBool::new(false);

struct Scan<'a> {
    cancelled: &'a AtomicBool,
    device: Option<u64>,
}

impl Scan<'_> {
    fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    fn on_device(&self, entry: &std::fs::DirEntry, kind: std::fs::FileType) -> bool {
        !kind.is_dir()
            || self
                .device
                .is_none_or(|dev| entry.metadata().is_ok_and(|m| device_of(&m) == dev))
    }
}

struct Work {
    queue: Vec<PathBuf>,
    pending: usize,
}

fn dir_size(root: &Path) -> DirSizeSummary {
    let scan = Scan {
        cancelled: &NEVER,
        device: None,
    };
    walk(root, &scan)
}

fn walk(root: &Path, scan: &Scan) -> DirSizeSummary {
    let bytes = AtomicU64::new(0);
    let files = AtomicU64::new(0);
    let dirs = AtomicU64::new(0);
    let work = Mutex::new(Work {
        queue: vec![root.to_path_buf()],
        pending: 1,
    });
    let available = Condvar::new();

    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(8);

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let dir = {
                    let mut guard = work.lock();
                    loop {
                        if let Some(dir) = guard.queue.pop() {
                            break dir;
                        }
                        if guard.pending == 0 {
                            available.notify_all();
                            return;
                        }
                        available.wait(&mut guard);
                    }
                };

                scan_one(&dir, scan, &bytes, &files, &dirs, &work, &available);

                let mut guard = work.lock();
                guard.pending -= 1;
                if guard.pending == 0 {
                    available.notify_all();
                }
            });
        }
    });

    DirSizeSummary {
        bytes: bytes.load(Ordering::SeqCst),
        files: files.load(Ordering::SeqCst),
        dirs: dirs.load(Ordering::SeqCst),
    }
}

fn scan_one(
    dir: &Path,
    scan: &Scan,
    bytes: &AtomicU64,
    files: &AtomicU64,
    dirs: &AtomicU64,
    work: &Mutex<Work>,
    available: &Condvar,
) {
    if scan.stopped() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() || !scan.on_device(&entry, ft) {
            continue;
        }
        if ft.is_dir() {
            dirs.fetch_add(1, Ordering::Relaxed);
            let mut guard = work.lock();
            guard.queue.push(entry.path());
            guard.pending += 1;
            available.notify_one();
        } else {
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            files.fetch_add(1, Ordering::Relaxed);
            bytes.fetch_add(size, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{analyze_directory, folder_size, path_size};
    use std::fs;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn live() -> AtomicBool {
        AtomicBool::new(false)
    }

    #[test]
    fn folder_size_totals_nested_files() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("a"), vec![0u8; 100]).unwrap();
        fs::create_dir_all(tmp.path().join("x/y")).unwrap();
        fs::write(tmp.path().join("x/b"), vec![0u8; 30]).unwrap();
        fs::write(tmp.path().join("x/y/c"), vec![0u8; 20]).unwrap();

        let s = folder_size(tmp.path(), &live()).unwrap();
        assert_eq!((s.bytes, s.files, s.dirs), (150, 3, 2));
    }

    #[test]
    fn folder_size_of_a_file_is_its_length() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("a.bin");
        fs::write(&f, vec![0u8; 512]).unwrap();
        let s = folder_size(&f, &live()).unwrap();
        assert_eq!((s.bytes, s.files, s.dirs), (512, 1, 0));
    }

    #[test]
    fn folder_size_of_a_missing_path_is_zero() {
        let s = folder_size(std::path::Path::new("/no/such/path"), &live()).unwrap();
        assert_eq!(s.bytes, 0);
    }

    #[test]
    fn a_cancelled_walk_returns_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        for i in 0..40 {
            let d = tmp.path().join(format!("d{i}/inner"));
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("f"), vec![0u8; 10]).unwrap();
        }
        let stop = AtomicBool::new(true);
        let started = std::time::Instant::now();
        assert_eq!(folder_size(tmp.path(), &stop), None);
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        stop.store(false, Ordering::SeqCst);
        assert_eq!(folder_size(tmp.path(), &stop).unwrap().bytes, 400);
    }

    #[cfg(unix)]
    #[test]
    fn folder_size_does_not_follow_links_inside() {
        let tmp = tempfile::tempdir().unwrap();
        let sub = tmp.path().join("sub");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("f"), vec![0u8; 10]).unwrap();
        std::os::unix::fs::symlink(tmp.path(), sub.join("loop")).unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("big"), vec![0u8; 999]).unwrap();
        std::os::unix::fs::symlink(outside.path(), sub.join("away")).unwrap();

        let s = folder_size(tmp.path(), &live()).unwrap();
        assert_eq!((s.bytes, s.files, s.dirs), (10, 1, 1));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_folder_is_measured_by_its_target() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        fs::create_dir(&real).unwrap();
        fs::write(real.join("f"), vec![0u8; 25]).unwrap();
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(folder_size(&link, &live()).unwrap().bytes, 25);
    }

    #[cfg(unix)]
    #[test]
    fn folder_size_stays_on_the_device_of_its_root() {
        use std::os::unix::fs::MetadataExt;
        let on_root = |want_same: bool| {
            let root_dev = fs::metadata("/").unwrap().dev();
            fs::read_dir("/")
                .unwrap()
                .flatten()
                .find(|e| {
                    e.metadata()
                        .is_ok_and(|m| m.is_dir() && (m.dev() == root_dev) == want_same)
                })
                .expect("a folder to compare")
        };
        let scan = super::Scan {
            cancelled: &super::NEVER,
            device: Some(fs::metadata("/").unwrap().dev()),
        };
        let (same, other) = (on_root(true), on_root(false));
        let dir = |e: &fs::DirEntry| e.file_type().unwrap();
        assert!(scan.on_device(&same, dir(&same)));
        assert!(!scan.on_device(&other, dir(&other)));
    }

    #[cfg(unix)]
    #[test]
    fn file_size_is_its_length() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("a.bin");
        fs::write(&f, vec![0u8; 512]).unwrap();
        let s = path_size(&f);
        assert_eq!((s.bytes, s.files, s.dirs), (512, 1, 0));
    }

    #[test]
    fn dir_size_sums_nested_files() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("a"), vec![0u8; 100]).unwrap();
        fs::create_dir_all(tmp.path().join("x/y")).unwrap();
        fs::write(tmp.path().join("x/b"), vec![0u8; 30]).unwrap();
        fs::write(tmp.path().join("x/y/c"), vec![0u8; 20]).unwrap();

        let s = path_size(tmp.path());
        assert_eq!(s.bytes, 150);
        assert_eq!(s.files, 3);
        assert_eq!(s.dirs, 2);
    }

    #[test]
    fn deep_tree_does_not_overflow_stack() {
        let tmp = tempfile::tempdir().unwrap();
        let mut p = tmp.path().to_path_buf();
        for i in 0..200 {
            p.push(format!("d{i}"));
        }
        fs::create_dir_all(&p).unwrap();
        fs::write(p.join("leaf"), vec![0u8; 7]).unwrap();

        let s = path_size(tmp.path());
        assert_eq!(s.bytes, 7);
        assert_eq!(s.dirs, 200);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_cycle_terminates() {
        let tmp = tempfile::tempdir().unwrap();
        let sub = tmp.path().join("sub");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("f"), vec![0u8; 10]).unwrap();
        std::os::unix::fs::symlink(tmp.path(), sub.join("loop")).unwrap();

        let s = path_size(tmp.path());
        assert_eq!(s.bytes, 10, "symlink must not be followed");
    }

    #[test]
    fn missing_path_is_zero() {
        assert_eq!(path_size(std::path::Path::new("/no/such/path")).bytes, 0);
    }

    #[test]
    fn wide_tree_drains_across_workers() {
        let tmp = tempfile::tempdir().unwrap();
        for i in 0..60 {
            let d = tmp.path().join(format!("d{i}"));
            fs::create_dir_all(d.join("inner")).unwrap();
            fs::write(d.join("a"), vec![0u8; 3]).unwrap();
            fs::write(d.join("inner").join("b"), vec![0u8; 5]).unwrap();
        }
        let s = path_size(tmp.path());
        assert_eq!(s.bytes, 60 * 8);
        assert_eq!(s.files, 120);
        assert_eq!(s.dirs, 120);
    }

    #[test]
    fn test_analyze_directory() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("big_file.bin"), vec![0u8; 1000]).unwrap();
        let sub = tmp.path().join("sub_folder");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("nested.bin"), vec![0u8; 500]).unwrap();

        let analysis = analyze_directory(tmp.path()).unwrap();
        assert!(analysis.ok);
        assert_eq!(analysis.total_size, 1500);
        assert_eq!(analysis.total_files, 2);
        assert_eq!(analysis.items.len(), 2);
        assert_eq!(analysis.items[0].name, "big_file.bin");
        assert_eq!(analysis.items[0].size, 1000);
        assert_eq!(analysis.items[1].name, "sub_folder");
        assert_eq!(analysis.items[1].size, 500);
    }
}
