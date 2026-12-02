use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::scale::px;
use oryn_core::name_index::{Hit, MAX_ENTRIES, NameIndex, parse_query};
use oryn_core::services::fs_watcher::FsWatcherService;
use parking_lot::Mutex;

use super::Workspace;
use super::watch::Collect;
use crate::icons::icon;
use crate::theme::{Palette, black_alpha, hex, white_alpha};

const LIMIT: usize = 50;
const POLL: Duration = Duration::from_millis(200);

static CAP: AtomicUsize = AtomicUsize::new(MAX_ENTRIES);

#[cfg(test)]
pub static BUILDS: AtomicUsize = AtomicUsize::new(0);

#[cfg(test)]
pub fn set_cap(cap: usize) {
    CAP.store(cap, Ordering::Relaxed);
}

pub struct Instant {
    root: PathBuf,
    hidden: bool,
    index: Option<NameIndex>,
    indexed: bool,
    watching: bool,
    truncated: bool,
    incomplete: bool,
    scroll: ScrollHandle,
    _refresh: Option<Task<()>>,
    _service: FsWatcherService,
    dirty: Arc<Mutex<HashSet<PathBuf>>>,
    cancel: Arc<AtomicBool>,
    hits: Vec<Hit>,
    error: Option<String>,
    highlight: usize,
    _build: Task<()>,
    _poll: Task<()>,
}

impl Drop for Instant {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

fn boost(opens: &HashMap<PathBuf, u32>, path: &Path) -> u32 {
    path.ancestors().filter_map(|dir| opens.get(dir)).sum()
}

impl Workspace {
    pub(super) fn count_open(&mut self, path: PathBuf) {
        *self.opens.entry(path).or_default() += 1;
    }

    pub(super) fn instant_changed(&mut self, cx: &mut Context<Self>) {
        let empty = self.search.read(cx).value().trim().is_empty();
        if empty {
            for instant in self.instant.iter_mut() {
                instant.hits.clear();
                instant.error = None;
            }
        } else {
            self.sync_instant(true, cx);
            for instant in self.instant.iter_mut() {
                instant.highlight = 0;
            }
            self.requery(cx);
        }
        cx.notify();
    }

    fn scope(&self, cx: &App) -> Option<(PathBuf, bool)> {
        let pane = self.active_pane().read(cx);
        (!pane.in_remote() && !pane.in_archive()).then(|| (pane.path.clone(), pane.show_hidden))
    }

    fn sync_instant(&mut self, build: bool, cx: &mut Context<Self>) {
        let target = self.scope(cx);
        let current = self.instant.as_ref().map(|i| (i.root.clone(), i.hidden));
        if current == target {
            return;
        }
        self.instant = target
            .filter(|_| build)
            .map(|(root, hidden)| Self::start_instant(root, hidden, cx));
    }

    fn start_instant(root: PathBuf, hidden: bool, cx: &mut Context<Self>) -> Instant {
        #[cfg(test)]
        BUILDS.fetch_add(1, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let walk_root = root.clone();
        let dirty = Arc::new(Mutex::new(HashSet::new()));
        let service = FsWatcherService::default();
        service.set_sink(Arc::new(Collect(dirty.clone())));
        let watching = service.watch_tree(&root.to_string_lossy()).is_ok();
        let build = cx.background_spawn(async move {
            NameIndex::build_limited(&walk_root, hidden, CAP.load(Ordering::Relaxed), &|| {
                stop.load(Ordering::Relaxed)
            })
        });
        Instant {
            root,
            hidden,
            index: None,
            indexed: false,
            watching,
            truncated: false,
            incomplete: false,
            scroll: ScrollHandle::new(),
            _refresh: None,
            _service: service,
            dirty,
            cancel,
            hits: Vec::new(),
            error: None,
            highlight: 0,
            _build: cx.spawn(async move |this, cx| {
                let index = build.await;
                let _ = this.update(cx, |ws, cx| ws.instant_ready(index, cx));
            }),
            _poll: cx.spawn(async move |this, cx| {
                let mut alive = true;
                while alive {
                    cx.background_executor().timer(POLL).await;
                    alive = this.update(cx, |ws, cx| ws.poll_instant(cx)).is_ok();
                }
            }),
        }
    }

    fn instant_ready(&mut self, index: NameIndex, cx: &mut Context<Self>) {
        let mut ready = Some(index);
        for instant in self.instant.iter_mut() {
            let index = ready.take();
            instant.indexed = true;
            instant.truncated = index.as_ref().is_some_and(NameIndex::truncated);
            instant.incomplete = index.as_ref().is_some_and(NameIndex::incomplete);
            instant.index = index;
        }
        self.requery(cx);
    }

    fn requery(&mut self, cx: &mut Context<Self>) {
        let text = self.search.read(cx).value().to_string();
        let opens = &self.opens;
        for instant in self.instant.iter_mut() {
            let Some(index) = &instant.index else {
                continue;
            };
            match parse_query(&text) {
                Ok(query) => {
                    instant.error = None;
                    instant.hits = index.query(&query, &|path| boost(opens, path), LIMIT);
                }
                Err(message) => {
                    instant.error = Some(message);
                    instant.hits.clear();
                }
            }
            instant.highlight = instant.highlight.min(instant.hits.len().saturating_sub(1));
        }
        cx.notify();
    }

    pub(super) fn poll_instant(&mut self, cx: &mut Context<Self>) {
        let wanted = !self.search.read(cx).value().trim().is_empty();
        let before = self.instant.as_ref().map(|i| (i.root.clone(), i.hidden));
        self.sync_instant(wanted, cx);
        let after = self.instant.as_ref().map(|i| (i.root.clone(), i.hidden));
        let Some(instant) = self.instant.as_mut().filter(|_| after == before) else {
            return;
        };
        let Some(mut index) = instant.index.take() else {
            return;
        };
        let changed = std::mem::take(&mut *instant.dirty.lock());
        if changed.iter().any(|path| index.is_root(path)) {
            self.instant = None;
            self.sync_instant(wanted, cx);
            return;
        }
        let folders: HashSet<PathBuf> = changed
            .iter()
            .filter_map(|path| path.parent().map(Path::to_path_buf))
            .collect();
        if folders.is_empty() {
            instant.index = Some(index);
            return;
        }
        let work = cx.background_spawn(async move {
            for folder in &folders {
                index.refresh_dir(folder);
            }
            index
        });
        instant._refresh = Some(cx.spawn(async move |this, cx| {
            let index = work.await;
            let _ = this.update(cx, |ws, cx| ws.instant_ready(index, cx));
        }));
    }

    fn step_instant(&mut self, delta: isize, cx: &mut Context<Self>) -> bool {
        for instant in self.instant.iter_mut() {
            let last = instant.hits.len().saturating_sub(1) as isize;
            instant.highlight = (instant.highlight as isize + delta).clamp(0, last) as usize;
            instant.scroll.scroll_to_item(instant.highlight);
            cx.notify();
        }
        self.instant.is_some()
    }

    pub(super) fn open_instant(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(instant) = &self.instant else {
            return;
        };
        if Some((instant.root.clone(), instant.hidden)) != self.scope(cx) {
            self.instant_changed(cx);
            return;
        }
        let Some(hit) = instant.hits.get(instant.highlight) else {
            return;
        };
        let path = instant.root.join(&hit.rel);
        self.clear_filter(window, cx);
        let pane = self.active_pane().clone();
        pane.update(cx, |p, cx| p.reveal(&path, cx));
    }

    fn open_instant_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        for instant in self.instant.iter_mut() {
            instant.highlight = row;
        }
        self.open_instant(window, cx);
    }

    pub(super) fn instant_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match ev.keystroke.key.as_str() {
            "up" => self.step_instant(-1, cx),
            "down" => self.step_instant(1, cx),
            "escape" => {
                self.clear_filter(window, cx);
                true
            }
            _ => false,
        }
    }

    #[cfg(test)]
    pub fn instant_rows(&self) -> Vec<String> {
        self.instant.as_ref().map_or_else(Vec::new, |i| {
            i.hits
                .iter()
                .map(|h| h.rel.to_string_lossy().replace('\\', "/"))
                .collect()
        })
    }

    #[cfg(test)]
    pub fn instant_state(&self) -> Option<(bool, Option<String>, usize)> {
        self.instant
            .as_ref()
            .map(|i| (i.indexed, i.error.clone(), i.highlight))
    }

    #[cfg(test)]
    pub fn visits(&self, dir: &Path) -> u32 {
        self.opens.get(dir).copied().unwrap_or_default()
    }

    #[cfg(test)]
    pub fn instant_dirty(&self) -> usize {
        self.instant.as_ref().map_or(0, |i| i.dirty.lock().len())
    }

    #[cfg(test)]
    pub fn search_value(&self, cx: &App) -> String {
        self.search.read(cx).value().to_string()
    }

    #[cfg(test)]
    pub fn type_for_test(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |s, cx| s.set_value(text, window, cx));
        self.instant_changed(cx);
    }

    #[cfg(test)]
    pub fn poll_instant_for_test(&mut self, cx: &mut Context<Self>) {
        self.poll_instant(cx);
    }

    pub(super) fn render_instant(&self, p: &Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let instant = self
            .instant
            .as_ref()
            .filter(|_| !self.search.read(cx).value().trim().is_empty())?;
        let notes: Vec<AnyElement> = [
            (
                !instant.watching,
                "instant-stale",
                "Results may be out of date.".to_string(),
            ),
            (
                instant.truncated,
                "instant-truncated",
                format!("Only the first {MAX_ENTRIES} items are searched."),
            ),
            (
                instant.incomplete,
                "instant-incomplete",
                "Some folders could not be read.".to_string(),
            ),
        ]
        .into_iter()
        .filter(|(shown, _, _)| *shown && instant.indexed)
        .map(|(_, id, text)| note(id, text, p))
        .collect();
        let body: Vec<AnyElement> = if !instant.indexed {
            vec![note("instant-indexing", "Indexing\u{2026}", p)]
        } else if let Some(message) = &instant.error {
            vec![note("instant-error", message.clone(), p)]
        } else if instant.hits.is_empty() {
            vec![note("instant-empty", "No matches", p)]
        } else {
            instant
                .hits
                .iter()
                .enumerate()
                .map(|(i, hit)| {
                    let on = i == instant.highlight;
                    let text = hit.rel.to_string_lossy().replace('\\', "/");
                    div()
                        .id(("instant-row", i))
                        .debug_selector(move || format!("instant-row-{i}"))
                        .role(Role::ListBoxOption)
                        .aria_label(text.clone())
                        .aria_selected(on)
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(10.0))
                        .h(px(28.0))
                        .rounded(px(6.0))
                        .text_size(px(12.5))
                        .cursor_pointer()
                        .text_color(if on { p.on_accent } else { p.text })
                        .when(on, |d| d.bg(p.accent))
                        .when(!on, |d| d.hover(|s| s.bg(white_alpha(0.06))))
                        .on_click(
                            cx.listener(move |this, _, w, cx| this.open_instant_row(i, w, cx)),
                        )
                        .child(icon(
                            if hit.is_dir { "folder" } else { "file-text" },
                            13.0,
                            if on { p.on_accent } else { p.text_muted },
                        ))
                        .child(div().flex_1().min_w_0().truncate().child(text))
                        .into_any_element()
                })
                .collect()
        };
        Some(
            deferred(
                div()
                    .id("instant-results")
                    .debug_selector(|| "instant-results".into())
                    .role(Role::ListBox)
                    .aria_label("Matches in this folder")
                    .occlude()
                    .absolute()
                    .top(px(36.0))
                    .right_0()
                    .w(px(440.0))
                    .max_h(px(420.0))
                    .track_scroll(&instant.scroll)
                    .overflow_y_scroll()
                    .p(px(4.0))
                    .flex()
                    .flex_col()
                    .rounded(px(10.0))
                    .bg(hex(0x1e1e22).opacity(0.98))
                    .border_1()
                    .border_color(white_alpha(0.12))
                    .shadow(vec![BoxShadow {
                        color: black_alpha(0.5),
                        offset: point(px(0.0), px(12.0)),
                        blur_radius: px(36.0),
                        spread_radius: px(0.0),
                        inset: false,
                    }])
                    .children(body)
                    .children(notes),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}

fn note(selector: &'static str, text: impl Into<SharedString>, p: &Palette) -> AnyElement {
    div()
        .debug_selector(move || selector.into())
        .px(px(10.0))
        .py(px(8.0))
        .text_size(px(12.5))
        .text_color(p.text_muted)
        .child(text.into())
        .into_any_element()
}
