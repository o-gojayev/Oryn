use std::path::Path;
use std::sync::Arc;

use gpui_kit::{App, Global};
use oryn_core::folder_sizes::SizeCache;
use parking_lot::Mutex;

#[derive(Clone, Default)]
pub struct SizeStore(Arc<Mutex<SizeCache>>);

impl Global for SizeStore {}

impl SizeStore {
    pub fn install(cx: &mut App) {
        cx.set_global(Self::default());
    }

    pub fn shared(cx: &App) -> Self {
        cx.global::<Self>().clone()
    }

    pub fn get(&self, folder: &Path, stamp: i128) -> Option<u64> {
        self.0.lock().get(folder, stamp)
    }

    pub fn put(&self, folder: &Path, bytes: u64, stamp: i128) {
        self.0.lock().put(folder, bytes, stamp);
    }

    pub fn invalidate(cx: &App, folder: &Path) {
        cx.global::<Self>().0.lock().invalidate(folder);
    }
}

#[cfg(test)]
static HELD: parking_lot::Mutex<
    Vec<(std::path::PathBuf, futures::channel::oneshot::Receiver<()>)>,
> = parking_lot::Mutex::new(Vec::new());

#[cfg(test)]
pub fn hold_measuring(folder: &Path) -> futures::channel::oneshot::Sender<()> {
    let (release, gate) = futures::channel::oneshot::channel();
    HELD.lock().push((folder.to_path_buf(), gate));
    release
}

#[cfg(test)]
pub async fn hold_back(folder: &Path) {
    let gate = {
        let mut held = HELD.lock();
        held.iter()
            .position(|(p, _)| p == folder)
            .map(|i| held.swap_remove(i).1)
    };
    if let Some(gate) = gate {
        let _ = gate.await;
    }
}
