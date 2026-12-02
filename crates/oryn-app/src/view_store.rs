use std::path::Path;

use gpui_kit::{App, Global};
use oryn_core::folder_views::{FolderView, FolderViews};

pub struct ViewStore(FolderViews);

impl Global for ViewStore {}

impl ViewStore {
    pub fn install(cx: &mut App) {
        cx.set_global(Self(FolderViews::load()));
    }

    pub fn saved(cx: &mut App, folder: &Path) -> Option<FolderView> {
        cx.global_mut::<Self>().0.get(folder)
    }

    pub fn remember(cx: &mut App, folder: &Path, state: FolderView) {
        let store = &mut cx.global_mut::<Self>().0;
        store.set(folder, state);
        store.save();
    }

    pub fn forget(cx: &mut App, folder: &Path) {
        let store = &mut cx.global_mut::<Self>().0;
        store.forget(folder);
        store.save();
    }
}
