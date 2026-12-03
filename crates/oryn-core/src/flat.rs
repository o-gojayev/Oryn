use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use walkdir::{DirEntry, WalkDir};

use crate::format::rfc3339_millis;
use crate::services::fs_listing::filetime_to_iso;

pub const BATCH: usize = 500;
pub const CAP: usize = 100_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatFile {
    pub rel: PathBuf,
    pub size: u64,
    pub mtime: String,
    pub mtime_ms: i64,
}

pub fn walk(
    root: &Path,
    show_hidden: bool,
    cap: usize,
    cancelled: &AtomicBool,
    mut on_batch: impl FnMut(Vec<FlatFile>),
) -> bool {
    let files = WalkDir::new(root)
        .min_depth(1)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| !cancelled.load(Ordering::Relaxed) && (show_hidden || !is_hidden(e)))
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file());
    let mut batch = Vec::with_capacity(BATCH);
    let mut sent = 0;
    let mut capped = false;
    for entry in files {
        if sent + batch.len() == cap {
            capped = true;
            break;
        }
        batch.push(file_of(root, &entry));
        if batch.len() == BATCH {
            sent += batch.len();
            on_batch(std::mem::take(&mut batch));
        }
    }
    if !batch.is_empty() && !cancelled.load(Ordering::Relaxed) {
        on_batch(batch);
    }
    capped
}

fn is_hidden(entry: &DirEntry) -> bool {
    crate::hidden::is_hidden(
        &entry.file_name().to_string_lossy(),
        entry.metadata().ok().as_ref(),
    )
}

fn file_of(root: &Path, entry: &DirEntry) -> FlatFile {
    let meta = entry.metadata().ok();
    let mtime = meta.as_ref().map(filetime_to_iso).unwrap_or_default();
    FlatFile {
        rel: entry
            .path()
            .strip_prefix(root)
            .unwrap_or(entry.path())
            .to_path_buf(),
        size: meta.as_ref().map_or(0, |m| m.len()),
        mtime_ms: rfc3339_millis(&mtime),
        mtime,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tree() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir_all(root.join("2024").join("05")).unwrap();
        fs::create_dir_all(root.join("2024").join("06")).unwrap();
        fs::create_dir_all(root.join(".cache")).unwrap();
        fs::write(root.join("top.txt"), "1").unwrap();
        fs::write(root.join("2024").join("05").join("a.jpg"), "12345").unwrap();
        fs::write(root.join("2024").join("06").join("b.jpg"), "123").unwrap();
        fs::write(root.join(".cache").join("c.tmp"), "1").unwrap();
        fs::write(root.join(".dot"), "1").unwrap();
        tmp
    }

    fn collect(root: &Path, hidden: bool, cap: usize) -> (Vec<FlatFile>, bool) {
        let mut all = Vec::new();
        let capped = walk(root, hidden, cap, &AtomicBool::new(false), |b| {
            all.extend(b)
        });
        (all, capped)
    }

    fn rels(files: &[FlatFile]) -> Vec<PathBuf> {
        let mut rels: Vec<PathBuf> = files.iter().map(|f| f.rel.clone()).collect();
        rels.sort();
        rels
    }

    #[test]
    fn every_file_below_the_root_is_listed_with_its_relative_path() {
        let tmp = tree();
        let (files, capped) = collect(tmp.path(), true, CAP);
        assert!(!capped);
        assert_eq!(
            rels(&files),
            [
                PathBuf::from(".cache").join("c.tmp"),
                PathBuf::from(".dot"),
                PathBuf::from("2024").join("05").join("a.jpg"),
                PathBuf::from("2024").join("06").join("b.jpg"),
                PathBuf::from("top.txt"),
            ]
        );
    }

    #[test]
    fn a_file_carries_its_size_and_modified_time() {
        let tmp = tree();
        let (files, _) = collect(tmp.path(), false, CAP);
        let a = files
            .iter()
            .find(|f| f.rel.ends_with("a.jpg"))
            .expect("a.jpg");
        assert_eq!(a.size, 5);
        assert!(a.mtime_ms > 0);
        assert!(a.mtime.contains('T'));
    }

    #[test]
    fn hidden_folders_and_files_are_skipped_unless_asked_for() {
        let tmp = tree();
        let (files, _) = collect(tmp.path(), false, CAP);
        assert_eq!(
            rels(&files),
            [
                PathBuf::from("2024").join("05").join("a.jpg"),
                PathBuf::from("2024").join("06").join("b.jpg"),
                PathBuf::from("top.txt"),
            ]
        );
    }

    #[test]
    fn a_hidden_root_is_still_walked() {
        let tmp = tempfile::Builder::new().prefix(".root").tempdir().unwrap();
        fs::write(tmp.path().join("x.txt"), "1").unwrap();
        let (files, _) = collect(tmp.path(), false, CAP);
        assert_eq!(rels(&files), [PathBuf::from("x.txt")]);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_folder_is_not_followed_and_links_are_not_listed() {
        let tmp = tree();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("far.txt"), "1").unwrap();
        std::os::unix::fs::symlink(outside.path(), tmp.path().join("link")).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("top.txt"), tmp.path().join("top-link.txt"))
            .unwrap();
        let (files, _) = collect(tmp.path(), false, CAP);
        assert_eq!(files.len(), 3);
        assert!(files.iter().all(|f| !f.rel.starts_with("link")));
        assert!(files.iter().all(|f| f.rel != Path::new("top-link.txt")));
    }

    #[test]
    fn the_cap_stops_the_walk_and_says_so() {
        let tmp = tree();
        let (files, capped) = collect(tmp.path(), true, 2);
        assert_eq!(files.len(), 2);
        assert!(capped);
    }

    #[test]
    fn a_tree_exactly_at_the_cap_is_not_capped() {
        let tmp = tree();
        let (files, capped) = collect(tmp.path(), true, 5);
        assert_eq!(files.len(), 5);
        assert!(!capped);
    }

    fn batch_sizes(root: &Path, cap: usize, cancelled: &AtomicBool) -> (Vec<usize>, bool) {
        let mut sizes = Vec::new();
        let capped = walk(root, true, cap, cancelled, |b| sizes.push(b.len()));
        (sizes, capped)
    }

    fn many(count: usize) -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        for i in 0..count {
            fs::write(tmp.path().join(format!("f{i:04}")), "").unwrap();
        }
        tmp
    }

    #[test]
    fn a_cap_larger_than_a_batch_counts_across_batches() {
        let tmp = many(BATCH + 20);
        let (sizes, capped) = batch_sizes(tmp.path(), BATCH + 5, &AtomicBool::new(false));
        assert!(capped);
        assert_eq!(sizes, [BATCH, 5]);
    }

    #[test]
    fn files_arrive_in_batches() {
        let tmp = many(BATCH * 2 + 7);
        let (sizes, capped) = batch_sizes(tmp.path(), CAP, &AtomicBool::new(false));
        assert!(!capped);
        assert_eq!(sizes, [BATCH, BATCH, 7]);
    }

    #[test]
    fn a_walk_cancelled_before_it_starts_sends_nothing() {
        let tmp = many(10);
        let (sizes, capped) = batch_sizes(tmp.path(), CAP, &AtomicBool::new(true));
        assert!(sizes.is_empty());
        assert!(!capped);
    }

    #[test]
    fn a_walk_cancelled_between_batches_stops_there() {
        let tmp = tempfile::tempdir().unwrap();
        for i in 0..BATCH * 3 {
            fs::write(tmp.path().join(format!("f{i:04}")), "").unwrap();
        }
        let cancelled = AtomicBool::new(false);
        let mut sizes = Vec::new();
        walk(tmp.path(), true, CAP, &cancelled, |b| {
            sizes.push(b.len());
            cancelled.store(true, Ordering::Relaxed);
        });
        assert_eq!(sizes, [BATCH]);
    }
}
