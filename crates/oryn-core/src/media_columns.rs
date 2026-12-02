use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::file_types::{self, FileType};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaColumn {
    Dimensions,
    Length,
}

impl MediaColumn {
    pub fn of(name: &str) -> Option<Self> {
        match file_types::type_of(name, false)? {
            FileType::Images => Some(Self::Dimensions),
            FileType::Videos | FileType::Audio => Some(Self::Length),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaValue {
    Dimensions(u32, u32),
    Length(Duration),
}

impl MediaValue {
    pub fn pixels(self) -> Option<u64> {
        match self {
            Self::Dimensions(w, h) => Some(u64::from(w) * u64::from(h)),
            Self::Length(_) => None,
        }
    }

    pub fn length_ms(self) -> Option<u64> {
        match self {
            Self::Length(span) => Some(span.as_millis() as u64),
            Self::Dimensions(..) => None,
        }
    }
}

#[derive(Debug, Default)]
pub struct MediaCache {
    entries: HashMap<PathBuf, (u64, i64, Option<MediaValue>)>,
}

impl MediaCache {
    pub fn put(&mut self, path: &Path, size: u64, mtime_ms: i64, value: Option<MediaValue>) {
        self.entries
            .insert(path.to_path_buf(), (size, mtime_ms, value));
    }

    pub fn get(&self, path: &Path, size: u64, mtime_ms: i64) -> Option<Option<MediaValue>> {
        self.entries
            .get(path)
            .filter(|(s, m, _)| *s == size && *m == mtime_ms)
            .map(|(_, _, value)| *value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_get_dimensions_and_audio_and_video_get_a_length() {
        assert_eq!(MediaColumn::of("a.PNG"), Some(MediaColumn::Dimensions));
        assert_eq!(MediaColumn::of("sub/b.jpg"), Some(MediaColumn::Dimensions));
        assert_eq!(MediaColumn::of("c.mp3"), Some(MediaColumn::Length));
        assert_eq!(MediaColumn::of("d.mkv"), Some(MediaColumn::Length));
        assert_eq!(MediaColumn::of("notes.txt"), None);
        assert_eq!(MediaColumn::of("no_extension"), None);
    }

    #[test]
    fn a_value_orders_by_its_own_measure_only() {
        let image = MediaValue::Dimensions(40, 30);
        let song = MediaValue::Length(Duration::from_millis(3_500));
        assert_eq!((image.pixels(), image.length_ms()), (Some(1200), None));
        assert_eq!((song.pixels(), song.length_ms()), (None, Some(3_500)));
        let huge = MediaValue::Dimensions(u32::MAX, u32::MAX);
        assert!(huge.pixels().unwrap() > u64::from(u32::MAX));
    }

    #[test]
    fn a_value_is_returned_only_for_the_same_size_and_modified_time() {
        let mut cache = MediaCache::default();
        let path = Path::new("/photos/a.png");
        let value = MediaValue::Dimensions(40, 30);
        assert_eq!(cache.get(path, 10, 5), None);
        cache.put(path, 10, 5, Some(value));
        assert_eq!(cache.get(path, 10, 5), Some(Some(value)));
        assert_eq!(cache.get(path, 11, 5), None);
        assert_eq!(cache.get(path, 10, 6), None);
        assert_eq!(cache.get(Path::new("/photos/b.png"), 10, 5), None);
    }

    #[test]
    fn an_unreadable_file_is_remembered_as_unreadable_until_it_changes() {
        let mut cache = MediaCache::default();
        let path = Path::new("/photos/broken.png");
        cache.put(path, 7, 1, None);
        assert_eq!(cache.get(path, 7, 1), Some(None));
        assert_eq!(cache.get(path, 8, 1), None);
        cache.put(path, 8, 2, Some(MediaValue::Dimensions(1, 1)));
        assert_eq!(cache.get(path, 7, 1), None);
        assert_eq!(
            cache.get(path, 8, 2),
            Some(Some(MediaValue::Dimensions(1, 1)))
        );
    }
}
