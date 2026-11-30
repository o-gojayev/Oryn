use std::sync::Arc;

use gpui_kit::{App, Global};
use oryn_core::office::{OfficeReader, OfficeReaders};
use oryn_core::pdf::{HayroEngine, PdfEngine};

#[derive(Clone)]
pub struct DocumentServices {
    pub pdf: Arc<dyn PdfEngine>,
    pub office: Arc<dyn OfficeReader>,
}

impl Global for DocumentServices {}

impl Default for DocumentServices {
    fn default() -> Self {
        Self {
            pdf: Arc::new(HayroEngine),
            office: Arc::new(OfficeReaders::default()),
        }
    }
}

impl DocumentServices {
    pub fn from_app(cx: &mut App) -> Self {
        cx.default_global::<Self>().clone()
    }
}
