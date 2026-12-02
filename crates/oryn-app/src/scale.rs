use std::sync::atomic::{AtomicU16, Ordering};

use gpui_kit::{Pixels, Window};

static PERCENT: AtomicU16 = AtomicU16::new(100);

pub fn set(percent: u16) {
    PERCENT.store(percent, Ordering::Relaxed);
}

pub fn apply(percent: u16, window: &mut Window) {
    set(percent);
    window.set_rem_size(px(16.0));
}

pub fn factor() -> f32 {
    f32::from(PERCENT.load(Ordering::Relaxed)) / 100.0
}

pub fn px(logical: f32) -> Pixels {
    gpui_kit::px(logical * factor())
}

pub fn logical(real: f32) -> f32 {
    real / factor()
}
