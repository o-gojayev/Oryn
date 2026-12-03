use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui_kit::*;

use crate::scale::px;
use oryn_core::pdf::{PageImage, PageSize, PdfDocument};
use parking_lot::Mutex;

use super::DocumentServices;
use crate::media::Load;
use crate::theme::{Palette, black_alpha, hex, palette};

pub const PAGE_WIDTH: u32 = 1400;
const NEARBY: usize = 2;
const VIEW_WIDTH: f32 = 720.0;
const PLACEHOLDER: u32 = 0x6e6e73;

pub enum Slot {
    Waiting,
    Ready(Arc<RenderImage>),
    Failed(String),
}

enum Update {
    Opened(Vec<PageSize>),
    Failed(String),
    Page(usize, Result<PageImage, String>),
    Skipped(usize),
}

pub struct PdfPanel {
    pages: Load<Vec<PageSize>>,
    slots: BTreeMap<usize, Slot>,
    requests: UnboundedSender<usize>,
    visible: Arc<Mutex<Range<usize>>>,
    latest: Option<Range<usize>>,
    settling: bool,
    _tasks: [Task<()>; 2],
}

fn nearby(range: &Range<usize>) -> Range<usize> {
    range.start.saturating_sub(NEARBY)..range.end + NEARBY
}

pub fn render_image(page: PageImage) -> Option<Arc<RenderImage>> {
    let mut bgra = page.rgba;
    for px in bgra.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    let buffer = image::RgbaImage::from_raw(page.width, page.height, bgra)?;
    Some(Arc::new(RenderImage::new([image::Frame::new(buffer)])))
}

fn page_update(doc: &dyn PdfDocument, window: &Mutex<Range<usize>>, index: usize) -> Update {
    if nearby(&window.lock()).contains(&index) {
        Update::Page(
            index,
            doc.render(index, PAGE_WIDTH).map_err(|e| e.to_string()),
        )
    } else {
        Update::Skipped(index)
    }
}

impl PdfPanel {
    pub fn new(path: PathBuf, services: DocumentServices, cx: &mut Context<Self>) -> Self {
        let (requests, mut wanted) = unbounded::<usize>();
        let (results, mut updates) = unbounded::<Update>();
        let visible = Arc::new(Mutex::new(0..0));
        let window = visible.clone();
        let engine = services.pdf.clone();
        let worker = cx.background_spawn(async move {
            let doc = match engine.open(&path) {
                Ok(doc) => doc,
                Err(e) => {
                    let _ = results.unbounded_send(Update::Failed(e.to_string()));
                    return;
                }
            };
            let _ = results.unbounded_send(Update::Opened(doc.pages().to_vec()));
            while let Some(index) = wanted.next().await
                && results
                    .unbounded_send(page_update(doc.as_ref(), &window, index))
                    .is_ok()
            {}
        });
        let listen = cx.spawn(async move |this, cx| {
            while let Some(update) = updates.next().await
                && this.update(cx, |panel, cx| panel.apply(update, cx)).is_ok()
            {}
        });
        cx.on_release(|this: &mut Self, cx| {
            for slot in std::mem::take(&mut this.slots).into_values() {
                if let Slot::Ready(image) = slot {
                    cx.drop_image(image, None);
                }
            }
        })
        .detach();
        Self {
            pages: Load::Loading,
            slots: BTreeMap::new(),
            requests,
            visible,
            latest: None,
            settling: false,
            _tasks: [worker, listen],
        }
    }

    fn apply(&mut self, update: Update, cx: &mut Context<Self>) {
        match update {
            Update::Opened(sizes) => self.pages = Load::Ready(sizes),
            Update::Failed(e) => self.pages = Load::Failed(e),
            Update::Page(index, page) => {
                let slot = page
                    .and_then(|p| render_image(p).ok_or_else(|| "this page can't be shown".into()))
                    .map_or_else(Slot::Failed, Slot::Ready);
                if let Some(Slot::Ready(old)) = self.slots.insert(index, slot) {
                    cx.drop_image(old, None);
                }
            }
            Update::Skipped(index) => {
                self.slots.remove(&index);
            }
        }
        cx.notify();
    }

    fn note(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.latest = Some(range);
        if !self.settling {
            self.settling = true;
            cx.defer_in(window, |this, window, cx| {
                this.settling = false;
                if let Some(range) = this.latest.take() {
                    this.show(range, window, cx);
                }
            });
        }
    }

    pub fn show(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let changed = std::mem::replace(&mut *self.visible.lock(), range.clone()) != range;
        let keep = nearby(&range);
        let last = self.pages.ready().map_or(range.end, Vec::len);
        for index in range.clone().chain(keep.start..keep.end.min(last)) {
            if let Entry::Vacant(slot) = self.slots.entry(index) {
                slot.insert(Slot::Waiting);
                let _ = self.requests.unbounded_send(index);
            }
        }
        let gone: Vec<usize> = self
            .slots
            .keys()
            .copied()
            .filter(|i| !keep.contains(i))
            .collect();
        for index in gone {
            if let Some(Slot::Ready(image)) = self.slots.remove(&index) {
                cx.drop_image(image, Some(window));
            }
        }
        if changed {
            cx.notify();
        }
    }

    #[cfg(test)]
    pub fn page_count(&self) -> Option<usize> {
        self.pages.ready().map(Vec::len)
    }

    #[cfg(test)]
    pub fn error(&self) -> Option<&str> {
        match &self.pages {
            Load::Failed(e) => Some(e),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn slot(&self, index: usize) -> Option<&Slot> {
        self.slots.get(&index)
    }

    fn current_page(&self) -> usize {
        self.visible.lock().start + 1
    }

    fn page(&self, index: usize, ratio: f32, p: &Palette) -> AnyElement {
        let content = match self.slots.get(&index) {
            Some(Slot::Ready(image)) => img(image.clone())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            Some(Slot::Failed(e)) => div()
                .text_color(hex(PLACEHOLDER))
                .child(e.clone())
                .into_any_element(),
            _ => div()
                .text_color(hex(PLACEHOLDER))
                .child(format!("Page {}", index + 1))
                .into_any_element(),
        };
        div()
            .id(("pdf-page", index))
            .debug_selector(move || format!("pdf-page-{index}"))
            .w_full()
            .flex()
            .justify_center()
            .px(px(20.0))
            .py(px(8.0))
            .child(
                div()
                    .w(px(VIEW_WIDTH))
                    .h(px(VIEW_WIDTH / ratio))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(p.ink(0.04))
                    .text_size(px(12.0))
                    .rounded(px(3.0))
                    .overflow_hidden()
                    .border_1()
                    .border_color(p.ink(0.08))
                    .shadow(vec![BoxShadow {
                        color: black_alpha(0.45),
                        offset: point(px(0.0), px(6.0)),
                        blur_radius: px(18.0),
                        spread_radius: px(0.0),
                        inset: false,
                    }])
                    .child(content),
            )
            .into_any_element()
    }
}

impl Render for PdfPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let sizes = match &self.pages {
            Load::Loading => {
                return div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(p.text_muted)
                    .child("Opening the PDF\u{2026}")
                    .into_any_element();
            }
            Load::Failed(e) => {
                return div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(p.text_muted)
                    .child(e.clone())
                    .into_any_element();
            }
            Load::Ready(sizes) => sizes,
        };
        let count = sizes.len();
        let ratio = sizes
            .first()
            .filter(|s| s.height > 0.0)
            .map(|s| (s.width / s.height).clamp(0.2, 5.0))
            .unwrap_or(0.75);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                uniform_list(
                    "pdf-pages",
                    count,
                    cx.processor(move |this, range: Range<usize>, window, cx| {
                        this.note(range.clone(), window, cx);
                        let p = palette(cx);
                        range.map(|i| this.page(i, ratio, &p)).collect()
                    }),
                )
                .flex_1()
                .py(px(12.0)),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(14.0))
                    .py(px(5.0))
                    .text_size(px(11.5))
                    .text_color(p.text_muted)
                    .border_t_1()
                    .border_color(p.ink(0.06))
                    .child(format!(
                        "Page {} of {count}",
                        self.current_page().min(count)
                    )),
            )
            .into_any_element()
    }
}
