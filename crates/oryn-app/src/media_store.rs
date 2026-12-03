use std::path::Path;
use std::sync::Arc;

use gpui_kit::{App, Global};
use oryn_core::media::{MediaProbe, ProbeRouter};
use oryn_core::media_columns::{MediaCache, MediaColumn, MediaValue};
use parking_lot::Mutex;

#[derive(Clone, Default)]
pub struct MediaStore(Arc<Mutex<MediaCache>>);

impl Global for MediaStore {}

impl MediaStore {
    pub fn install(cx: &mut App) {
        cx.set_global(Self::default());
    }

    pub fn shared(cx: &App) -> Self {
        cx.global::<Self>().clone()
    }

    pub fn get(&self, path: &Path, size: u64, mtime_ms: i64) -> Option<Option<MediaValue>> {
        self.0.lock().get(path, size, mtime_ms)
    }

    pub fn put(&self, path: &Path, size: u64, mtime_ms: i64, value: Option<MediaValue>) {
        self.0.lock().put(path, size, mtime_ms, value);
    }
}

#[cfg(test)]
pub static READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn read_media(path: &Path, column: MediaColumn) -> Option<MediaValue> {
    #[cfg(test)]
    READS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    match column {
        MediaColumn::Dimensions => image::image_dimensions(path)
            .ok()
            .map(|(w, h)| MediaValue::Dimensions(w, h)),
        MediaColumn::Length => ProbeRouter::default()
            .probe(path)
            .ok()
            .and_then(|info| info.duration)
            .map(MediaValue::Length),
    }
}

pub struct PreviewRead {
    pub media: Option<MediaValue>,
    pub created: Option<String>,
    pub tags: Vec<String>,
}

pub fn read_preview(
    path: &Path,
    dims: Option<(u64, i64)>,
    with_tags: bool,
    store: &MediaStore,
) -> PreviewRead {
    let media = dims.and_then(|(size, mtime_ms)| {
        let value = read_media(path, MediaColumn::Dimensions);
        store.put(path, size, mtime_ms, value);
        value
    });
    PreviewRead {
        media,
        created: read_created(path),
        tags: if with_tags {
            oryn_core::tools::tags::Tags::load().of(path).to_vec()
        } else {
            Vec::new()
        },
    }
}

pub fn read_created(path: &Path) -> Option<String> {
    #[cfg(test)]
    READS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let created = std::fs::metadata(path).ok()?.created().ok()?;
    Some(oryn_core::format::system_time_rfc3339(created))
}
