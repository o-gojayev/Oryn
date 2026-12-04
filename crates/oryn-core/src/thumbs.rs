use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use parking_lot::Mutex;
use sha2::{Digest, Sha256};

pub const CAP_BYTES: u64 = 64 * 1024 * 1024;

static TOTALS: Mutex<BTreeMap<PathBuf, u64>> = Mutex::new(BTreeMap::new());

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub path: PathBuf,
    pub len: u64,
    pub mtime_ms: i64,
    pub edge: u32,
}

impl Key {
    pub fn file_name(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.path.to_string_lossy().as_bytes());
        h.update(self.len.to_le_bytes());
        h.update(self.mtime_ms.to_le_bytes());
        h.update(self.edge.to_le_bytes());
        format!("{}.png", hex::encode(h.finalize()))
    }
}

pub struct Cache {
    dir: PathBuf,
    cap: u64,
}

impl Cache {
    pub fn new(dir: impl Into<PathBuf>, cap: u64) -> Self {
        Self {
            dir: dir.into(),
            cap,
        }
    }

    pub fn path_of(&self, key: &Key) -> PathBuf {
        self.dir.join(key.file_name())
    }

    pub fn get(&self, key: &Key) -> Option<Vec<u8>> {
        let path = self.path_of(key);
        let bytes = fs::read(&path).ok()?;
        let file = fs::OpenOptions::new().write(true).open(&path).ok()?;
        file.set_modified(SystemTime::now()).ok()?;
        Some(bytes)
    }

    pub fn put(&self, key: &Key, png: &[u8]) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let path = self.path_of(key);
        let replaced = fs::metadata(&path).map_or(0, |m| m.len());
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, png)?;
        fs::rename(&tmp, &path)?;
        let mut totals = TOTALS.lock();
        let total = match totals.get(&self.dir) {
            Some(total) => (total + png.len() as u64).saturating_sub(replaced),
            None => self.total()?,
        };
        let total = match total > self.cap {
            true => self.evict()?,
            false => total,
        };
        totals.insert(self.dir.clone(), total);
        Ok(())
    }

    fn total(&self) -> io::Result<u64> {
        Ok(self.listed()?.iter().map(|f| f.1).sum())
    }

    fn listed(&self) -> io::Result<Vec<(SystemTime, u64, PathBuf)>> {
        let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "png") {
                continue;
            }
            let meta = entry.metadata()?;
            files.push((meta.modified()?, meta.len(), path));
        }
        Ok(files)
    }

    fn evict(&self) -> io::Result<u64> {
        let mut files = self.listed()?;
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        files.sort_by_key(|f| f.0);
        for (_, len, path) in files {
            if total <= self.cap {
                break;
            }
            fs::remove_file(&path)?;
            total -= len;
        }
        Ok(total)
    }
}

pub fn dir_under(data: &Path) -> PathBuf {
    data.join("cache").join("thumbs")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    fn key(name: &str, len: u64, mtime_ms: i64, edge: u32) -> Key {
        Key {
            path: PathBuf::from(name),
            len,
            mtime_ms,
            edge,
        }
    }

    #[test]
    fn file_name_depends_on_every_field() {
        let base = key("a.png", 10, 5, 88);
        assert_eq!(base.file_name(), key("a.png", 10, 5, 88).file_name());
        assert_ne!(base.file_name(), key("b.png", 10, 5, 88).file_name());
        assert_ne!(base.file_name(), key("a.png", 11, 5, 88).file_name());
        assert_ne!(base.file_name(), key("a.png", 10, 6, 88).file_name());
        assert_ne!(base.file_name(), key("a.png", 10, 5, 89).file_name());
        assert!(base.file_name().ends_with(".png"));
    }

    #[test]
    fn put_then_get_round_trips_and_missing_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path(), CAP_BYTES);
        let k = key("a.png", 1, 1, 8);
        assert_eq!(cache.get(&k), None);
        cache.put(&k, b"thumb").unwrap();
        assert_eq!(cache.get(&k).as_deref(), Some(&b"thumb"[..]));
        assert!(cache.path_of(&k).exists());
    }

    #[test]
    fn oldest_entries_are_evicted_first_and_hits_refresh_age() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path(), 12);
        let (k1, k2, k3) = (key("1", 1, 1, 8), key("2", 1, 1, 8), key("3", 1, 1, 8));
        cache.put(&k1, b"aaaaaa").unwrap();
        cache.put(&k2, b"bbbbbb").unwrap();
        let old = UNIX_EPOCH + Duration::from_secs(1000);
        fs::File::options()
            .write(true)
            .open(cache.path_of(&k1))
            .unwrap()
            .set_modified(old)
            .unwrap();
        fs::File::options()
            .write(true)
            .open(cache.path_of(&k2))
            .unwrap()
            .set_modified(old + Duration::from_secs(1))
            .unwrap();
        assert!(cache.get(&k1).is_some());
        cache.put(&k3, b"cccccc").unwrap();
        assert!(cache.path_of(&k1).exists());
        assert!(!cache.path_of(&k2).exists());
        assert!(cache.path_of(&k3).exists());
    }

    #[test]
    fn the_running_total_starts_from_what_is_on_disk_and_counts_a_rewrite_once() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("old.png"), "xxxxxxxx").unwrap();
        fs::File::options()
            .write(true)
            .open(dir.path().join("old.png"))
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(1000))
            .unwrap();
        let cache = Cache::new(dir.path(), 16);
        let (k1, k2) = (key("1", 1, 1, 8), key("2", 1, 1, 8));
        cache.put(&k1, b"aaaa").unwrap();
        cache.put(&k1, b"bbbb").unwrap();
        cache.put(&k1, b"cccc").unwrap();
        assert!(dir.path().join("old.png").exists());
        assert_eq!(TOTALS.lock().get(dir.path()), Some(&12));
        cache.put(&k2, b"ddddd").unwrap();
        assert!(!dir.path().join("old.png").exists());
        assert_eq!(cache.get(&k1).as_deref(), Some(&b"cccc"[..]));
        assert_eq!(TOTALS.lock().get(dir.path()), Some(&9));
    }

    #[test]
    fn many_writes_keep_the_cache_under_its_cap_and_drop_the_oldest() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path(), 100);
        for i in 0..60 {
            let k = key(&i.to_string(), 1, 1, 8);
            cache.put(&k, b"0123456789").unwrap();
            fs::File::options()
                .write(true)
                .open(cache.path_of(&k))
                .unwrap()
                .set_modified(UNIX_EPOCH + Duration::from_secs(1000 + i))
                .unwrap();
        }
        let left: Vec<bool> = (0..60)
            .map(|i| cache.path_of(&key(&i.to_string(), 1, 1, 8)).exists())
            .collect();
        assert_eq!(left.iter().filter(|kept| **kept).count(), 10);
        assert!(left[50..].iter().all(|kept| *kept));
    }

    #[test]
    fn evict_ignores_non_png_files() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("note.txt"), "xxxxxxxxxxxxxxxxxxxx").unwrap();
        let cache = Cache::new(dir.path(), 4);
        cache.put(&key("a", 1, 1, 8), b"abcd").unwrap();
        assert!(dir.path().join("note.txt").exists());
    }

    #[test]
    fn dir_under_puts_thumbs_inside_the_data_dir() {
        assert_eq!(
            dir_under(Path::new("/d")),
            PathBuf::from("/d").join("cache").join("thumbs")
        );
    }
}
