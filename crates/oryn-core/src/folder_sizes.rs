use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const NO_STAMP: i128 = i128::MIN;

#[derive(Debug, Default)]
pub struct SizeCache {
    entries: HashMap<PathBuf, (u64, i128)>,
}

impl SizeCache {
    pub fn put(&mut self, path: &Path, bytes: u64, stamp: i128) {
        if stamp != NO_STAMP {
            self.entries.insert(path.to_path_buf(), (bytes, stamp));
        }
    }

    pub fn get(&self, path: &Path, stamp: i128) -> Option<u64> {
        self.entries
            .get(path)
            .filter(|(_, saved)| *saved == stamp && stamp != NO_STAMP)
            .map(|(bytes, _)| *bytes)
    }

    pub fn invalidate(&mut self, path: &Path) {
        for each in path.ancestors() {
            self.entries.remove(each);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_returned_for_the_same_stamp_only() {
        let mut cache = SizeCache::default();
        let dir = Path::new("/data/photos");
        assert_eq!(cache.get(dir, 7), None);
        cache.put(dir, 1234, 7);
        assert_eq!(cache.get(dir, 7), Some(1234));
        assert_eq!(cache.get(dir, 8), None);
    }

    #[test]
    fn an_unavailable_stamp_is_never_trusted() {
        let mut cache = SizeCache::default();
        let dir = Path::new("/data/photos");
        cache.put(dir, 5, NO_STAMP);
        assert_eq!(cache.get(dir, NO_STAMP), None);
        cache.put(dir, 5, 0);
        assert_eq!(cache.get(dir, NO_STAMP), None);
        assert_eq!(cache.get(dir, 0), Some(5));
        assert_eq!(cache.get(dir, -3), None);
    }

    #[test]
    fn putting_again_replaces_the_old_size() {
        let mut cache = SizeCache::default();
        let dir = Path::new("/data/photos");
        cache.put(dir, 1, 7);
        cache.put(dir, 2, 9);
        assert_eq!(cache.get(dir, 7), None);
        assert_eq!(cache.get(dir, 9), Some(2));
    }

    #[test]
    fn invalidating_a_path_drops_it_and_every_ancestor_only() {
        let mut cache = SizeCache::default();
        for (path, bytes) in [
            ("/data", 10),
            ("/data/photos", 6),
            ("/data/photos/2024", 4),
            ("/data/photos/2024/raw", 3),
            ("/data/music", 4),
        ] {
            cache.put(Path::new(path), bytes, 1);
        }
        cache.invalidate(Path::new("/data/photos/2024"));
        assert_eq!(cache.get(Path::new("/data"), 1), None);
        assert_eq!(cache.get(Path::new("/data/photos"), 1), None);
        assert_eq!(cache.get(Path::new("/data/photos/2024"), 1), None);
        assert_eq!(cache.get(Path::new("/data/photos/2024/raw"), 1), Some(3));
        assert_eq!(cache.get(Path::new("/data/music"), 1), Some(4));
    }
}
