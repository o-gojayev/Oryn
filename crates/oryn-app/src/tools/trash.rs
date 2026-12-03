use std::collections::BTreeSet;

use oryn_core::plain_error::plain_error;
use oryn_core::trash_view::{self, TrashEntry};

use super::*;
use crate::theme::palette;

enum Note {
    Done(String),
    Failed(String),
}

impl Note {
    fn parts(&self) -> (&str, bool) {
        match self {
            Note::Done(text) => (text, false),
            Note::Failed(text) => (text, true),
        }
    }
}

pub struct TrashTool {
    rows: Vec<TrashEntry>,
    selected: BTreeSet<usize>,
    anchor: Option<usize>,
    loading: bool,
    note: Option<Note>,
    pub focus: FocusHandle,
    _load: Option<Task<()>>,
}

impl EventEmitter<ToolEvent> for TrashTool {}

impl TrashTool {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut tool = Self {
            rows: Vec::new(),
            selected: BTreeSet::new(),
            anchor: None,
            loading: false,
            note: None,
            focus: cx.focus_handle(),
            _load: None,
        };
        tool.reload(cx);
        tool
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        self._load = Some(run_bg(cx, trash_view::list, |this, found, _| {
            this.loading = false;
            this.selected.clear();
            this.anchor = None;
            this.note = found
                .as_ref()
                .err()
                .cloned()
                .map(Note::Failed)
                .or(this.note.take());
            this.rows = found.unwrap_or_default();
        }));
    }

    pub fn busy(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        cx.notify();
    }

    pub fn fail(&mut self, text: String, cx: &mut Context<Self>) {
        self.note = Some(Note::Failed(plain_error(&text)));
        self.reload(cx);
    }

    pub fn done(&mut self, text: String, cx: &mut Context<Self>) {
        self.note = Some(Note::Done(text));
        self.reload(cx);
    }

    fn chosen(&self) -> Vec<TrashEntry> {
        self.selected
            .iter()
            .filter_map(|&ix| self.rows.get(ix).cloned())
            .collect()
    }

    fn pick(&mut self, ix: usize, mods: Modifiers, cx: &mut Context<Self>) {
        if mods.shift {
            let from_ix = self.anchor.unwrap_or(ix);
            let (from, to) = (from_ix.min(ix), from_ix.max(ix));
            self.selected = (from..=to).collect();
        } else if mods.platform || mods.control {
            if !self.selected.remove(&ix) {
                self.selected.insert(ix);
            }
            self.anchor = Some(ix);
        } else {
            self.selected = BTreeSet::from([ix]);
            self.anchor = Some(ix);
        }
        cx.notify();
    }

    fn can_restore(&self) -> bool {
        let chosen = self.chosen();
        !chosen.is_empty() && chosen.iter().all(TrashEntry::restorable)
    }

    fn restore(&mut self, cx: &mut Context<Self>) {
        if !self.loading && self.can_restore() {
            cx.emit(ToolEvent::TrashRestore(self.chosen()));
        }
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        if !self.loading && !self.selected.is_empty() {
            cx.emit(ToolEvent::TrashPurge(self.chosen(), false));
        }
    }

    fn empty_all(&mut self, cx: &mut Context<Self>) {
        if !self.loading && !self.rows.is_empty() {
            cx.emit(ToolEvent::TrashPurge(self.rows.clone(), true));
        }
    }

    #[cfg(test)]
    pub fn loading(&self) -> bool {
        self.loading
    }

    #[cfg(test)]
    pub fn listed(&self) -> Vec<(String, String)> {
        self.rows
            .iter()
            .map(|r| (r.name.clone(), r.place()))
            .collect()
    }

    #[cfg(test)]
    pub fn selection(&self) -> Vec<usize> {
        self.selected.iter().copied().collect()
    }

    #[cfg(test)]
    pub fn message(&self) -> Option<String> {
        self.note.as_ref().map(|n| n.parts().0.to_string())
    }

    fn row(
        &self,
        ix: usize,
        entry: &TrashEntry,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let on = self.selected.contains(&ix);
        let cell = |text: String, width: Option<f32>, muted: bool| {
            div()
                .truncate()
                .text_size(px(12.0))
                .text_color(if muted { p.text_muted } else { p.text_strong })
                .map(|d| match width {
                    Some(w) => d.flex_none().w(px(w)),
                    None => d.flex_1().min_w_0(),
                })
                .child(text)
        };
        div()
            .id(("trash-row", ix))
            .debug_selector(move || format!("trash-row-{ix}"))
            .role(Role::Row)
            .aria_label(entry.name.clone())
            .aria_selected(on)
            .flex()
            .items_center()
            .gap(px(12.0))
            .h(px(32.0))
            .px(px(12.0))
            .cursor_pointer()
            .when(on, |d| d.bg(with_alpha(p.accent, 0.22)))
            .when(!on, |d| d.hover(|s| s.bg(white_alpha(0.05))))
            .on_click(
                cx.listener(move |this, ev: &ClickEvent, _, cx| this.pick(ix, ev.modifiers(), cx)),
            )
            .child(cell(entry.name.clone(), Some(200.0), false))
            .child(cell(entry.place(), None, true))
            .child(cell(entry.deleted_text(), Some(150.0), true))
            .child(cell(entry.size_text(), Some(80.0), true))
    }

    fn action(
        &self,
        id: &'static str,
        label: &'static str,
        tone: Tone,
        enabled: bool,
        p: &Palette,
    ) -> Stateful<Div> {
        button(id, label, tone, p)
            .debug_selector(move || id.to_string())
            .when(!enabled, |d| d.opacity(0.4))
    }
}

impl Focusable for TrashTool {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TrashTool {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let rows: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .map(|(ix, e)| self.row(ix, e, &p, cx))
            .collect();
        let body = if rows.is_empty() {
            let text = if self.loading {
                "Loading the Trash"
            } else {
                "The Trash is empty"
            };
            empty("trash", text, &p).into_any_element()
        } else {
            div()
                .id("trash-body")
                .flex_1()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .children(rows)
                .into_any_element()
        };
        let restore = self.can_restore();
        let chosen = !self.selected.is_empty();
        let any = !self.rows.is_empty();
        div()
            .id("trash-tool")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(12.0))
                    .child(header(
                        "Trash",
                        "Deleted files, with where they came from",
                        &p,
                    ))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(
                                self.action("trash-restore", "Restore", Tone::Primary, restore, &p)
                                    .on_click(cx.listener(|this, _, _, cx| this.restore(cx))),
                            )
                            .child(
                                self.action(
                                    "trash-delete",
                                    "Delete Permanently",
                                    Tone::Danger,
                                    chosen,
                                    &p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.delete(cx))),
                            )
                            .child(
                                self.action("trash-empty", "Empty Trash", Tone::Danger, any, &p)
                                    .on_click(cx.listener(|this, _, _, cx| this.empty_all(cx))),
                            ),
                    ),
            )
            .children(
                self.note
                    .as_ref()
                    .map(|n| status_line(n.parts().0.to_string(), n.parts().1, &p)),
            )
            .child(list_box(&p).child(body))
    }
}
