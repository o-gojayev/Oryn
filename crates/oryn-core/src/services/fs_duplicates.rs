use anyhow::Result;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use walkdir::WalkDir;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateFile {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub mtime: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    pub hash: String,
    pub size: u64,
    pub files: Vec<DuplicateFile>,
    pub total_wasted: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateScanResult {
    pub ok: bool,
    pub total_scanned: u64,
    pub duplicate_groups: Vec<DuplicateGroup>,
    pub total_wasted_bytes: u64,
    pub duplicate_files_count: u64,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateScanOptions {
    pub path: String,
    pub min_size_bytes: Option<u64>,
    pub max_results: Option<usize>,
}

pub trait ContentDigest: Send + Sync {
    fn digest(&self, path: &Path) -> Result<String>;
}

pub struct SampledDigest {
    chunk: usize,
}

impl SampledDigest {
    pub fn new(chunk: usize) -> Self {
        Self {
            chunk: chunk.max(1),
        }
    }
}

impl Default for SampledDigest {
    fn default() -> Self {
        Self::new(64 * 1024)
    }
}

impl ContentDigest for SampledDigest {
    fn digest(&self, path: &Path) -> Result<String> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let chunk = self.chunk as u64;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; self.chunk];
        let offsets = if len <= 3 * chunk {
            vec![0]
        } else {
            vec![0, len / 2, len - chunk]
        };
        for offset in offsets {
            file.seek(SeekFrom::Start(offset))?;
            let limit = if len <= 3 * chunk { len } else { chunk };
            let mut reader = (&mut file).take(limit);
            loop {
                let n = reader.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
            }
        }
        hasher.update(len.to_le_bytes());
        Ok(hex::encode(hasher.finalize()))
    }
}

pub struct FullDigest {
    buffer: usize,
}

impl FullDigest {
    pub fn new(buffer: usize) -> Self {
        Self {
            buffer: buffer.max(1),
        }
    }
}

impl Default for FullDigest {
    fn default() -> Self {
        Self::new(256 * 1024)
    }
}

impl ContentDigest for FullDigest {
    fn digest(&self, path: &Path) -> Result<String> {
        let mut file = File::open(path)?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; self.buffer];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        Ok(hex::encode(hasher.finalize()))
    }
}

struct Candidates {
    size: u64,
    digest: String,
    paths: Vec<PathBuf>,
}

pub struct DuplicateFinder<Q: ContentDigest, F: ContentDigest> {
    quick: Q,
    full: F,
    workers: usize,
}

impl Default for DuplicateFinder<SampledDigest, FullDigest> {
    fn default() -> Self {
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .min(8);
        Self::new(SampledDigest::default(), FullDigest::default(), workers)
    }
}

impl<Q: ContentDigest, F: ContentDigest> DuplicateFinder<Q, F> {
    pub fn new(quick: Q, full: F, workers: usize) -> Self {
        Self {
            quick,
            full,
            workers: workers.max(1),
        }
    }

    pub fn scan(&self, opts: DuplicateScanOptions) -> Result<DuplicateScanResult> {
        let root = Path::new(&opts.path);
        if !root.exists() {
            return Err(anyhow::anyhow!("Directory does not exist: {}", opts.path));
        }
        let min_size = opts.min_size_bytes.unwrap_or(1024);
        let (total_scanned, by_size) = group_by_size(root, min_size);
        let sampled = self.refine(by_size, &self.quick);
        let confirmed = self.refine(sampled, &self.full);

        let mut duplicate_groups: Vec<DuplicateGroup> =
            confirmed.into_iter().map(to_group).collect();
        let total_wasted_bytes = duplicate_groups.iter().map(|g| g.total_wasted).sum();
        let duplicate_files_count = duplicate_groups.iter().map(|g| g.files.len() as u64).sum();
        duplicate_groups.sort_by_key(|a| std::cmp::Reverse(a.total_wasted));
        if let Some(max) = opts.max_results {
            duplicate_groups.truncate(max);
        }

        Ok(DuplicateScanResult {
            ok: true,
            total_scanned,
            duplicate_groups,
            total_wasted_bytes,
            duplicate_files_count,
        })
    }

    fn refine(&self, groups: Vec<Candidates>, digest: &dyn ContentDigest) -> Vec<Candidates> {
        let sizes: Vec<u64> = groups.iter().map(|g| g.size).collect();
        let queue = Mutex::new(
            groups
                .into_iter()
                .enumerate()
                .flat_map(|(i, g)| g.paths.into_iter().map(move |p| (i, p)))
                .collect::<Vec<_>>(),
        );
        let results = Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..self.workers {
                let queue = &queue;
                let results = &results;
                scope.spawn(move || {
                    while let Some((i, path)) = queue.lock().unwrap().pop() {
                        if let Ok(hash) = digest.digest(&path) {
                            results.lock().unwrap().push((i, hash, path));
                        }
                    }
                });
            }
        });

        let mut regrouped: HashMap<(usize, String), Vec<PathBuf>> = HashMap::new();
        for (i, hash, path) in results.into_inner().unwrap() {
            regrouped.entry((i, hash)).or_default().push(path);
        }
        regrouped
            .into_iter()
            .filter(|(_, paths)| paths.len() > 1)
            .map(|((i, digest), mut paths)| {
                paths.sort();
                Candidates {
                    size: sizes[i],
                    digest,
                    paths,
                }
            })
            .collect()
    }
}

pub fn scan_duplicates(opts: DuplicateScanOptions) -> Result<DuplicateScanResult> {
    DuplicateFinder::default().scan(opts)
}

fn group_by_size(root: &Path, min_size: u64) -> (u64, Vec<Candidates>) {
    let mut total_scanned = 0u64;
    let mut size_map: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    for entry in WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !is_vcs_dir(e))
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
    {
        total_scanned += 1;
        if let Ok(meta) = entry.metadata() {
            if meta.len() >= min_size {
                size_map
                    .entry(meta.len())
                    .or_default()
                    .push(entry.into_path());
            }
        }
    }
    let groups = size_map
        .into_iter()
        .filter(|(_, paths)| paths.len() > 1)
        .map(|(size, paths)| Candidates {
            size,
            digest: String::new(),
            paths,
        })
        .collect();
    (total_scanned, groups)
}

fn to_group(candidates: Candidates) -> DuplicateGroup {
    let size = candidates.size;
    let files: Vec<DuplicateFile> = candidates
        .paths
        .iter()
        .map(|p| DuplicateFile {
            path: p.to_string_lossy().to_string(),
            name: p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string(),
            size,
            mtime: mtime_text(p),
        })
        .collect();
    let total_wasted = (files.len() as u64 - 1) * size;
    DuplicateGroup {
        hash: candidates.digest,
        size,
        files,
        total_wasted,
    }
}

fn mtime_text(path: &Path) -> String {
    path.metadata()
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| {
            let secs = t
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as i64;
            chrono::DateTime::from_timestamp(secs, 0)
        })
        .map(|d| d.to_rfc3339())
        .unwrap_or_default()
}

const VCS_DIRS: [&str; 6] = [".git", ".hg", ".svn", ".bzr", ".jj", "_darcs"];

fn is_vcs_dir(entry: &walkdir::DirEntry) -> bool {
    entry.file_type().is_dir()
        && entry
            .file_name()
            .to_str()
            .is_some_and(|name| VCS_DIRS.contains(&name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_scan_duplicates() {
        let tmp = tempfile::tempdir().unwrap();
        let content_a = b"Exact duplicate content here 1234567890";
        let content_b = b"Different unique file contents";

        fs::write(tmp.path().join("file1.txt"), content_a).unwrap();
        fs::write(tmp.path().join("file2.txt"), content_a).unwrap();
        fs::write(tmp.path().join("file3.txt"), content_b).unwrap();

        let sub = tmp.path().join("sub");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("file1_copy.txt"), content_a).unwrap();

        let res = scan_duplicates(DuplicateScanOptions {
            path: tmp.path().to_string_lossy().to_string(),
            min_size_bytes: Some(10),
            max_results: None,
        })
        .unwrap();

        assert!(res.ok);
        assert_eq!(res.total_scanned, 4);
        assert_eq!(res.duplicate_groups.len(), 1);
        assert_eq!(res.duplicate_groups[0].files.len(), 3);
        assert_eq!(res.duplicate_files_count, 3);
    }

    #[test]
    fn version_control_folders_are_skipped() {
        let tmp = tempfile::tempdir().unwrap();
        let body = b"same bytes in every copy of this file";
        for vcs in [".git", ".hg", ".svn", ".jj"] {
            let dir = tmp.path().join(vcs).join("objects");
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("a"), body).unwrap();
            fs::write(dir.join("b"), body).unwrap();
        }
        fs::write(tmp.path().join("one.txt"), body).unwrap();
        fs::write(tmp.path().join(".gitignore"), body).unwrap();

        let res = scan_duplicates(DuplicateScanOptions {
            path: tmp.path().to_string_lossy().to_string(),
            min_size_bytes: Some(1),
            max_results: None,
        })
        .unwrap();

        assert_eq!(res.total_scanned, 2);
        assert_eq!(res.duplicate_files_count, 2);
    }

    #[test]
    fn test_scan_duplicates_nonexistent_and_empty() {
        assert!(scan_duplicates(DuplicateScanOptions {
            path: "non_existent_dir_12345".into(),
            min_size_bytes: None,
            max_results: None,
        })
        .is_err());

        let tmp = tempfile::tempdir().unwrap();
        let res = scan_duplicates(DuplicateScanOptions {
            path: tmp.path().to_string_lossy().to_string(),
            min_size_bytes: None,
            max_results: None,
        })
        .unwrap();
        assert!(res.ok);
        assert_eq!(res.total_scanned, 0);
        assert_eq!(res.duplicate_groups.len(), 0);
    }

    #[test]
    fn test_scan_duplicates_large_file_hashing_and_max_results() {
        let tmp = tempfile::tempdir().unwrap();
        let size = 2500 * 1024;
        let mut data = vec![0xABu8; size];
        data[0] = 0x12;
        data[size / 2] = 0x34;
        data[size - 1] = 0x56;

        fs::write(tmp.path().join("large1.bin"), &data).unwrap();
        fs::write(tmp.path().join("large2.bin"), &data).unwrap();

        let small = b"small duplicate pair 123456789";
        fs::write(tmp.path().join("small1.txt"), small).unwrap();
        fs::write(tmp.path().join("small2.txt"), small).unwrap();

        let res = scan_duplicates(DuplicateScanOptions {
            path: tmp.path().to_string_lossy().to_string(),
            min_size_bytes: Some(10),
            max_results: Some(1),
        })
        .unwrap();

        assert!(res.ok);
        assert_eq!(res.total_scanned, 4);
        assert_eq!(res.duplicate_groups.len(), 1);
        assert_eq!(res.duplicate_groups[0].size, size as u64);
    }

    fn scan_dir(path: &Path) -> DuplicateScanResult {
        scan_duplicates(DuplicateScanOptions {
            path: path.to_string_lossy().to_string(),
            min_size_bytes: Some(1),
            max_results: None,
        })
        .unwrap()
    }

    #[test]
    fn large_files_differing_outside_sampled_chunks_are_not_duplicates() {
        let tmp = tempfile::tempdir().unwrap();
        let size = 3 * 1024 * 1024;
        let original = vec![7u8; size];
        let mut changed = original.clone();
        changed[1024 * 1024] = 8;
        fs::write(tmp.path().join("a.bin"), &original).unwrap();
        fs::write(tmp.path().join("b.bin"), &changed).unwrap();

        let res = scan_dir(tmp.path());

        assert!(res.duplicate_groups.is_empty());
        assert_eq!(res.duplicate_files_count, 0);
        assert_eq!(res.total_wasted_bytes, 0);
    }

    #[test]
    fn identical_large_files_report_the_full_content_hash() {
        let tmp = tempfile::tempdir().unwrap();
        let data: Vec<u8> = (0..3 * 1024 * 1024).map(|i| (i % 251) as u8).collect();
        fs::write(tmp.path().join("a.bin"), &data).unwrap();
        fs::write(tmp.path().join("b.bin"), &data).unwrap();

        let res = scan_dir(tmp.path());

        assert_eq!(res.duplicate_groups.len(), 1);
        assert_eq!(
            res.duplicate_groups[0].hash,
            hex::encode(Sha256::digest(&data))
        );
        assert_eq!(res.total_wasted_bytes, data.len() as u64);
    }

    struct SameDigest;

    impl ContentDigest for SameDigest {
        fn digest(&self, _: &Path) -> Result<String> {
            Ok("same".into())
        }
    }

    struct FailingDigest;

    impl ContentDigest for FailingDigest {
        fn digest(&self, _: &Path) -> Result<String> {
            Err(anyhow::anyhow!("unreadable"))
        }
    }

    fn write_pair(dir: &Path, a: &[u8], b: &[u8]) {
        fs::write(dir.join("a.bin"), a).unwrap();
        fs::write(dir.join("b.bin"), b).unwrap();
    }

    fn options(dir: &Path) -> DuplicateScanOptions {
        DuplicateScanOptions {
            path: dir.to_string_lossy().to_string(),
            min_size_bytes: Some(1),
            max_results: None,
        }
    }

    #[test]
    fn full_digest_separates_files_that_the_quick_digest_groups() {
        let tmp = tempfile::tempdir().unwrap();
        write_pair(tmp.path(), b"left side", b"rightside");

        let finder = DuplicateFinder::new(SameDigest, FullDigest::new(2), 2);
        let res = finder.scan(options(tmp.path())).unwrap();

        assert!(res.duplicate_groups.is_empty());
    }

    #[test]
    fn unreadable_files_are_never_reported_as_duplicates() {
        let tmp = tempfile::tempdir().unwrap();
        write_pair(tmp.path(), b"same bytes", b"same bytes");

        let finder = DuplicateFinder::new(SampledDigest::new(4), FailingDigest, 1);
        let res = finder.scan(options(tmp.path())).unwrap();
        assert!(res.duplicate_groups.is_empty());

        let finder = DuplicateFinder::new(FailingDigest, SameDigest, 0);
        let res = finder.scan(options(tmp.path())).unwrap();
        assert!(res.duplicate_groups.is_empty());
    }

    #[test]
    fn sampled_digest_reads_start_middle_and_end_of_long_files() {
        let tmp = tempfile::tempdir().unwrap();
        let base = vec![1u8; 40];
        let mut middle = base.clone();
        middle[20] = 2;
        let mut untouched = base.clone();
        untouched[10] = 2;
        fs::write(tmp.path().join("base"), &base).unwrap();
        fs::write(tmp.path().join("middle"), &middle).unwrap();
        fs::write(tmp.path().join("untouched"), &untouched).unwrap();

        let digest = SampledDigest::new(4);
        let of = |name: &str| digest.digest(&tmp.path().join(name)).unwrap();

        assert_ne!(of("base"), of("middle"));
        assert_eq!(of("base"), of("untouched"));
        assert_ne!(
            FullDigest::default()
                .digest(&tmp.path().join("base"))
                .unwrap(),
            FullDigest::default()
                .digest(&tmp.path().join("untouched"))
                .unwrap()
        );
    }

    #[test]
    fn digests_fail_for_missing_files() {
        let missing = Path::new("missing_file_for_digest_12345");
        assert!(SampledDigest::default().digest(missing).is_err());
        assert!(FullDigest::default().digest(missing).is_err());
    }
}
