use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use oryn_core::empty_folders::{self, Scan, Trashed};

use super::*;
use crate::icons::icon;
use crate::theme::palette;

const SHOWN_SKIPPED: usize = 3;

pub struct EmptyFoldersTool {
    base: PathBuf,
    roots: Vec<PathBuf>,
    ignore_system: bool,
    found: Vec<PathBuf>,
    marked: BTreeSet<PathBuf>,
    scanned: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    busy: bool,
    note: Option<(String, bool)>,
    task: Option<Task<()>>,
    pub focus: FocusHandle,
}

impl EventEmitter<ToolEvent> for EmptyFoldersTool {}

fn folders(n: usize) -> String {
    match n {
        1 => "1 folder".into(),
        n => format!("{n} folders"),
    }
}

impl EmptyFoldersTool {
    pub fn new(ctx: &ToolContext, cx: &mut Context<Self>) -> Self {
        let mut roots: Vec<PathBuf> = ctx
            .targets
            .iter()
            .filter(|p| p.symlink_metadata().is_ok_and(|m| m.is_dir()))
            .cloned()
            .collect();
        if roots.is_empty() {
            roots.push(ctx.dir.clone());
        }
        let mut tool = Self {
            base: ctx.dir.clone(),
            roots,
            ignore_system: true,
            found: Vec::new(),
            marked: BTreeSet::new(),
            scanned: Arc::new(AtomicUsize::new(0)),
            stop: Arc::new(AtomicBool::new(false)),
            busy: false,
            note: None,
            task: None,
            focus: cx.focus_handle(),
        };
        tool.scan(cx);
        tool
    }

    fn scan(&mut self, cx: &mut Context<Self>) {
        self.stop.store(true, Ordering::Relaxed);
        self.stop = Arc::new(AtomicBool::new(false));
        self.scanned = Arc::new(AtomicUsize::new(0));
        self.busy = true;
        self.found.clear();
        self.marked.clear();
        self.note = None;
        let (roots, ignore) = (self.roots.clone(), self.ignore_system);
        let (stop, count) = (self.stop.clone(), self.scanned.clone());
        self.task = Some(run_bg(
            cx,
            move || empty_folders::scan(&roots, ignore, &stop, &count),
            |t, scan, _| t.scanned_all(scan),
        ));
        cx.notify();
    }

    fn scanned_all(&mut self, scan: Scan) {
        self.busy = false;
        let seen = folders(self.scanned.load(Ordering::Relaxed));
        let mut text = match (scan.stopped, scan.empty.len()) {
            (true, n) => format!("Stopped after {seen}. {n} empty so far."),
            (false, 0) => format!("No empty folders among {seen}."),
            (false, 1) => format!("1 empty folder among {seen}."),
            (false, n) => format!("{n} empty folders among {seen}."),
        };
        if !scan.skipped.is_empty() {
            let names: Vec<String> = scan
                .skipped
                .iter()
                .take(SHOWN_SKIPPED)
                .map(|p| rel_to(p, &self.base))
                .collect();
            let more = scan.skipped.len().saturating_sub(SHOWN_SKIPPED);
            text.push_str(&format!(
                " Skipped {} that could not be read: {}{}.",
                folders(scan.skipped.len()),
                names.join(", "),
                if more > 0 {
                    format!(" and {more} more")
                } else {
                    String::new()
                }
            ));
        }
        self.marked = scan.empty.iter().cloned().collect();
        self.found = scan.empty;
        self.note = Some((text, false));
    }

    fn trash_marked(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.marked.is_empty() {
            return;
        }
        let paths: Vec<PathBuf> = self.marked.iter().cloned().collect();
        let ignore = self.ignore_system;
        self.busy = true;
        self.task = Some(run_bg(
            cx,
            move || empty_folders::trash(&paths, ignore),
            |t, out, cx| t.trashed(out, cx),
        ));
        cx.notify();
    }

    fn trashed(&mut self, out: Trashed, cx: &mut Context<Self>) {
        self.busy = false;
        let gone: HashSet<&PathBuf> = out.done.iter().collect();
        self.found.retain(|p| !gone.contains(p));
        self.marked.retain(|p| !gone.contains(p));
        let n = out.done.len();
        let mut text = format!("Moved {} to the Trash.", folders(n));
        if !out.kept.is_empty() {
            text.push_str(&format!(
                " Left alone, no longer empty: {}.",
                folders(out.kept.len())
            ));
        }
        if !out.failed.is_empty() {
            text.push_str(&format!(
                " {} could not be moved: {}",
                folders(out.failed.len()),
                out.failed[0].1
            ));
        }
        self.note = Some((text, !out.failed.is_empty()));
        if n > 0 {
            let label = format!("Move to Trash of {} (empty)", folders(n));
            cx.emit(ToolEvent::Undoable(label, out.changes));
        }
        cx.emit(ToolEvent::Changed);
    }

    fn subtitle(&self) -> String {
        match self.roots.as_slice() {
            [one] => format!("Folders with nothing in them, inside {}", one.display()),
            many => format!(
                "Folders with nothing in them, inside {} folders",
                many.len()
            ),
        }
    }

    #[cfg(test)]
    pub fn listed(&self) -> Vec<PathBuf> {
        self.found.clone()
    }

    #[cfg(test)]
    pub fn ticked(&self) -> Vec<PathBuf> {
        self.marked.iter().cloned().collect()
    }

    #[cfg(test)]
    pub fn note(&self) -> Option<String> {
        self.note.as_ref().map(|(t, _)| t.clone())
    }

    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.busy
    }

    #[cfg(test)]
    pub fn start_scan(&mut self, cx: &mut Context<Self>) {
        self.scan(cx);
    }

    fn render_row(&self, ix: usize, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let path = self.found[ix].clone();
        let on = self.marked.contains(&path);
        let text = rel_to(&path, &self.base);
        div()
            .id(("empty-row", ix))
            .debug_selector(move || format!("empty-row-{ix}"))
            .role(Role::CheckBox)
            .aria_label(text.clone())
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .w_full()
            .h(px(30.0))
            .px(px(12.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .text_size(px(12.5))
            .cursor_pointer()
            .hover(|s| s.bg(white_alpha(0.04)))
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.marked.remove(&path) {
                    this.marked.insert(path.clone());
                }
                cx.notify();
            }))
            .child(
                div()
                    .size(px(14.0))
                    .flex_none()
                    .rounded(px(3.0))
                    .border_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.0))
                    .when(on, |d| {
                        d.bg(hex(0xff453a))
                            .border_color(hex(0xff453a))
                            .text_color(hex(0xffffff))
                            .child("\u{2713}")
                    })
                    .when(!on, |d| d.border_color(white_alpha(0.3))),
            )
            .child(icon("folder", 16.0, p.accent))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(if on { p.text_strong } else { p.text_muted })
                    .child(text),
            )
            .into_any_element()
    }
}

impl Focusable for EmptyFoldersTool {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for EmptyFoldersTool {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let n = self.found.len();
        let marked = self.marked.len();
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().flex_1().min_w_0().child(header(
                        "Empty Folders",
                        self.subtitle(),
                        &p,
                    )))
                    .child(if self.busy {
                        button("empty-stop", "Stop", Tone::Plain, &p)
                            .debug_selector(|| "empty-stop".to_string())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.stop.store(true, Ordering::Relaxed);
                                cx.notify();
                            }))
                    } else {
                        button("empty-scan", "Scan", Tone::Primary, &p)
                            .debug_selector(|| "empty-scan".to_string())
                            .on_click(cx.listener(|this, _, _, cx| this.scan(cx)))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        chip(
                            "empty-system",
                            "Count .DS_Store, Thumbs.db and desktop.ini as empty",
                            self.ignore_system,
                            &p,
                        )
                        .debug_selector(|| "empty-system".to_string())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ignore_system = !this.ignore_system;
                            this.scan(cx);
                        })),
                    )
                    .child(div().flex_1())
                    .when(n > 0, |d| {
                        d.child(
                            button(
                                "empty-trash",
                                if marked == 0 {
                                    "Move to Trash".to_string()
                                } else {
                                    format!("Move {marked} to Trash")
                                },
                                Tone::Danger,
                                &p,
                            )
                            .debug_selector(|| "empty-trash".to_string())
                            .when(marked == 0, |d| d.opacity(0.5))
                            .on_click(cx.listener(|this, _, _, cx| this.trash_marked(cx))),
                        )
                    }),
            )
            .child(if n == 0 {
                list_box(&p).child(empty(
                    "folder-x",
                    if self.busy {
                        format!(
                            "Looking in {}\u{2026}",
                            folders(self.scanned.load(Ordering::Relaxed))
                        )
                    } else {
                        "No empty folders.".to_string()
                    },
                    &p,
                ))
            } else {
                list_box(&p).child(
                    uniform_list(
                        "empty-lines",
                        n,
                        cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                            let p = palette(cx);
                            range
                                .map(|i| this.render_row(i, &p, cx))
                                .collect::<Vec<_>>()
                        }),
                    )
                    .flex_1(),
                )
            })
            .children(self.note.clone().map(|(s, e)| status_line(s, e, &p)))
    }
}
