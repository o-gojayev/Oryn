use std::sync::atomic::{AtomicU16, Ordering};

use gpui_kit::{Pixels, Window};
use oryn_core::settings::DEFAULT_TEXT_SIZE;

static TEXT_SIZE: AtomicU16 = AtomicU16::new(DEFAULT_TEXT_SIZE);

pub fn set(text_size: u16) {
    TEXT_SIZE.store(text_size, Ordering::Relaxed);
}

pub fn apply(text_size: u16, window: &mut Window) {
    set(text_size);
    window.set_rem_size(px(16.0));
}

pub fn factor() -> f32 {
    f32::from(TEXT_SIZE.load(Ordering::Relaxed)) / f32::from(DEFAULT_TEXT_SIZE)
}

pub fn px(logical: f32) -> Pixels {
    gpui_kit::px(logical * factor())
}

pub fn logical(real: f32) -> f32 {
    real / factor()
}
