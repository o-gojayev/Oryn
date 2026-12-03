use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::RenderImage;
use image::{DynamicImage, Frame, ImageFormat, RgbaImage};
use oryn_core::thumbs::{CAP_BYTES, Cache, Key};

const MAX_GRID_EDGE: u32 = 384;

pub fn grid_edge(icon: u16) -> u32 {
    (u32::from(icon) * 2).min(MAX_GRID_EDGE)
}
pub const INSPECTOR_EDGE: u32 = 240;
const MAX_RUNNING: usize = 3;
const MAX_IDLE: usize = 256;
const MAX_SOURCE_BYTES: u64 = 40 * 1024 * 1024;

enum Slot {
    Queued,
    Running,
    Ready(Arc<RenderImage>),
    Failed,
}

#[derive(Default)]
pub struct Thumbs {
    dir: Option<PathBuf>,
    slots: HashMap<Key, Slot>,
    queue: VecDeque<Key>,
    running: usize,
}

impl Thumbs {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            ..Self::default()
        }
    }

    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    pub fn ready(&self, key: &Key) -> Option<Arc<RenderImage>> {
        match self.slots.get(key) {
            Some(Slot::Ready(image)) => Some(image.clone()),
            _ => None,
        }
    }

    pub fn want(&mut self, keys: Vec<Key>) {
        let mut wanted: HashSet<Key> = HashSet::new();
        let keys: Vec<Key> = keys
            .into_iter()
            .filter(|k| wanted.insert(k.clone()))
            .collect();
        if self.slots.len() > MAX_IDLE {
            self.slots
                .retain(|k, s| matches!(s, Slot::Running) || wanted.contains(k));
        } else {
            self.slots
                .retain(|k, s| !matches!(s, Slot::Queued) || wanted.contains(k));
        }
        self.queue.clear();
        for key in keys {
            match self.slots.entry(key.clone()) {
                Entry::Vacant(v) => {
                    v.insert(Slot::Queued);
                    self.queue.push_back(key);
                }
                Entry::Occupied(o) if matches!(o.get(), Slot::Queued) => self.queue.push_back(key),
                Entry::Occupied(_) => {}
            }
        }
    }

    pub fn next(&mut self) -> Option<Key> {
        if self.running >= MAX_RUNNING {
            return None;
        }
        let key = self.queue.pop_front()?;
        self.slots.insert(key.clone(), Slot::Running);
        self.running += 1;
        Some(key)
    }

    pub fn finish(&mut self, key: Key, image: Option<Arc<RenderImage>>) {
        self.running -= 1;
        let slot = match image {
            Some(image) => Slot::Ready(image),
            None => Slot::Failed,
        };
        self.slots.insert(key, slot);
    }

    #[cfg(test)]
    pub fn pixel(&self, path: &Path) -> Option<[u8; 4]> {
        self.slots.iter().find_map(|(key, slot)| match slot {
            Slot::Ready(image) if key.path == path => {
                image.as_bytes(0).map(|b| [b[2], b[1], b[0], b[3]])
            }
            _ => None,
        })
    }
}

pub fn key_for(path: &Path, size: Option<u64>, mtime_ms: i64, edge: u32) -> Option<Key> {
    let raster = matches!(
        oryn_core::preview::extension(path).as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
    );
    size.filter(|len| raster && *len < MAX_SOURCE_BYTES)
        .map(|len| Key {
            path: path.to_path_buf(),
            len,
            mtime_ms,
            edge,
        })
}

pub fn load(key: &Key, dir: Option<&Path>) -> Option<Arc<RenderImage>> {
    let cache = dir.map(|d| Cache::new(d, CAP_BYTES));
    let cached = cache
        .as_ref()
        .and_then(|c| c.get(key))
        .and_then(|png| image::load_from_memory_with_format(&png, ImageFormat::Png).ok());
    if let Some(decoded) = cached {
        return Some(render(decoded.into_rgba8()));
    }
    let rgba = decode_source(key)?;
    let _ = cache.as_ref().map(|c| store(c, key, &rgba));
    Some(render(rgba))
}

fn decode_source(key: &Key) -> Option<RgbaImage> {
    let source = image::open(&key.path).ok()?;
    Some(
        if source.width() <= key.edge && source.height() <= key.edge {
            source.into_rgba8()
        } else {
            source.thumbnail(key.edge, key.edge).into_rgba8()
        },
    )
}

fn store(cache: &Cache, key: &Key, rgba: &RgbaImage) -> io::Result<()> {
    let mut png = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(rgba.clone())
        .write_to(&mut png, ImageFormat::Png)
        .map_err(io::Error::other)?;
    cache.put(key, &png.into_inner())
}

fn render(mut rgba: RgbaImage) -> Arc<RenderImage> {
    for px in rgba.pixels_mut() {
        px.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(rgba)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> Key {
        Key {
            path: PathBuf::from(name),
            len: 1,
            mtime_ms: 1,
            edge: grid_edge(64),
        }
    }

    #[test]
    fn finished_thumbnails_stay_while_the_map_is_small() {
        let mut thumbs = Thumbs::new(None);
        thumbs.want(vec![key("a.png")]);
        let started = thumbs.next().unwrap();
        thumbs.finish(started, Some(render(RgbaImage::new(1, 1))));
        thumbs.want(vec![key("b.png")]);
        assert!(thumbs.ready(&key("a.png")).is_some());
    }

    #[test]
    fn finished_thumbnails_are_trimmed_once_the_map_is_large() {
        let mut thumbs = Thumbs::new(None);
        for n in 0..=MAX_IDLE {
            let k = key(&format!("{n}.png"));
            thumbs
                .slots
                .insert(k, Slot::Ready(render(RgbaImage::new(1, 1))));
        }
        thumbs.want(vec![key("0.png")]);
        assert_eq!(thumbs.slots.len(), 1);
        assert!(thumbs.ready(&key("0.png")).is_some());
    }

    #[test]
    fn queued_jobs_that_scrolled_away_are_dropped() {
        let mut thumbs = Thumbs::new(None);
        thumbs.want(vec![key("a.png"), key("b.png")]);
        thumbs.want(vec![key("b.png")]);
        assert_eq!(thumbs.next(), Some(key("b.png")));
        assert_eq!(thumbs.next(), None);
    }

    #[test]
    fn pixel_reads_back_bgra_as_rgba() {
        let mut thumbs = Thumbs::new(None);
        let mut rgba = RgbaImage::new(1, 1);
        rgba.put_pixel(0, 0, image::Rgba([10, 20, 30, 40]));
        thumbs.want(vec![key("p.png")]);
        let k = thumbs.next().unwrap();
        thumbs.finish(k, Some(render(rgba)));
        assert_eq!(thumbs.pixel(Path::new("p.png")), Some([10, 20, 30, 40]));
    }

    #[test]
    fn key_for_accepts_only_small_raster_files_with_known_size() {
        assert!(key_for(Path::new("a.png"), Some(10), 1, grid_edge(64)).is_some());
        assert!(key_for(Path::new("a.txt"), Some(10), 1, grid_edge(64)).is_none());
        assert!(key_for(Path::new("a.png"), None, 1, grid_edge(64)).is_none());
        assert!(key_for(Path::new("a.png"), Some(MAX_SOURCE_BYTES), 1, grid_edge(64)).is_none());
    }

    #[test]
    fn load_reads_a_source_then_serves_the_cache_entry() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src.png");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([1, 2, 3, 255]))
            .save(&src)
            .unwrap();
        let cache_dir = dir.path().join("cache");
        let k = Key {
            path: src.clone(),
            len: std::fs::metadata(&src).unwrap().len(),
            mtime_ms: 0,
            edge: grid_edge(64),
        };
        assert!(load(&k, Some(&cache_dir)).is_some());
        assert!(Cache::new(&cache_dir, CAP_BYTES).path_of(&k).exists());
        let again = load(&k, Some(&cache_dir)).unwrap();
        assert_eq!(again.as_bytes(0).map(|b| b[0]), Some(3));
        assert!(load(&key("missing.png"), None).is_none());
    }
}
