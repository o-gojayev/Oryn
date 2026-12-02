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
