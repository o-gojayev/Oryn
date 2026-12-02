use std::path::{Path, PathBuf};

use oryn_core::format::fmt_size;
use oryn_core::recent::{Entry, Reason};

use super::*;
use crate::theme::palette;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Files,
    Folders,
    Favorites,
    Drives,
}

impl Section {
    fn key(self) -> &'static str {
        match self {
            Section::Files => "file",
            Section::Folders => "folder",
            Section::Favorites => "favorite",
            Section::Drives => "drive",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Drive {
    pub label: String,
    pub mount: PathBuf,
    pub total: u64,
    pub free: u64,
}

#[derive(Clone, Debug, Default)]
pub struct HomeData {
    pub files: Vec<Entry>,
    pub folders: Vec<Entry>,
    pub favorites: Vec<PathBuf>,
    pub drives: Vec<Drive>,
}

#[derive(Clone, Debug)]
struct Row {
    section: Section,
    index: usize,
    path: PathBuf,
    label: String,
    detail: String,
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn where_from(entry: &Entry) -> String {
    let reason = match entry.reason {
        Reason::Opened => "Opened",
        Reason::Changed => "Changed",
    };
    let parent = entry.path.parent().unwrap_or(&entry.path);
    format!("{reason} \u{2022} {}", parent.display())
}

fn rows_of(data: HomeData) -> Vec<Row> {
    let recent = |section, entries: Vec<Entry>| {
        entries.into_iter().enumerate().map(move |(index, e)| Row {
            section,
            index,
            label: name_of(&e.path),
            detail: where_from(&e),
            path: e.path,
        })
    };
    let favorites = data
        .favorites
        .into_iter()
        .enumerate()
        .map(|(index, path)| Row {
            section: Section::Favorites,
            index,
            label: name_of(&path),
            detail: path.display().to_string(),
            path,
        });
    let drives = data.drives.into_iter().enumerate().map(|(index, d)| Row {
        section: Section::Drives,
        index,
        detail: format!(
            "{} free of {}",
            fmt_size(Some(d.free)),
            fmt_size(Some(d.total))
        ),
        label: d.label,
        path: d.mount,
    });
    recent(Section::Files, data.files)
        .chain(recent(Section::Folders, data.folders))
        .chain(favorites)
        .chain(drives)
        .collect()
}

pub struct HomeTool {
    rows: Vec<Row>,
    selected: usize,
    pub focus: FocusHandle,
}

impl EventEmitter<ToolEvent> for HomeTool {}

impl HomeTool {
    pub fn new(data: HomeData, cx: &mut Context<Self>) -> Self {
        Self {
            rows: rows_of(data),
            selected: 0,
            focus: cx.focus_handle(),
        }
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let last = self.rows.len().saturating_sub(1) as isize;
        self.selected = (self.selected as isize + delta).clamp(0, last) as usize;
        cx.notify();
    }

    fn open(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.rows.get(ix).into_iter().for_each(|row| {
            cx.emit(match row.section {
                Section::Files => ToolEvent::OpenFile(row.path.clone()),
                _ => ToolEvent::Open(row.path.clone()),
            })
        });
    }

    fn reveal(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.rows
            .get(ix)
            .into_iter()
            .for_each(|row| cx.emit(ToolEvent::Reveal(row.path.clone())));
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.rows
            .retain(|r| !matches!(r.section, Section::Files | Section::Folders));
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
        cx.emit(ToolEvent::ClearRecent);
        cx.notify();
    }

    #[cfg(test)]
    pub fn listed(&self, section: Section) -> Vec<(String, String)> {
        self.rows
            .iter()
            .filter(|r| r.section == section)
            .map(|r| (r.label.clone(), r.detail.clone()))
            .collect()
    }

    #[cfg(test)]
    pub fn selected_path(&self) -> Option<PathBuf> {
        self.rows.get(self.selected).map(|r| r.path.clone())
    }

    fn row(&self, ix: usize, row: &Row, p: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let key = row.section.key();
        let i = row.index;
        let recent = matches!(row.section, Section::Files | Section::Folders);
        div()
            .id((key, i))
            .debug_selector(move || format!("home-{key}-{i}"))
            .role(Role::Link)
            .aria_label(row.label.clone())
            .flex()
            .items_center()
            .gap(px(10.0))
            .h(px(34.0))
            .px(px(12.0))
            .cursor_pointer()
            .when(ix == self.selected, |d| d.bg(with_alpha(p.accent, 0.22)))
            .when(ix != self.selected, |d| {
                d.hover(|s| s.bg(white_alpha(0.05)))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = ix;
                this.open(ix, cx);
            }))
            .child(
                div()
                    .flex_none()
                    .max_w(px(300.0))
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(p.text_strong)
                    .child(row.label.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.5))
                    .text_color(p.text_muted)
                    .child(row.detail.clone()),
            )
            .when(recent, |d| {
                d.child(
                    div()
                        .id(SharedString::from(format!("home-reveal-{key}-{i}")))
                        .debug_selector(move || format!("home-reveal-{key}-{i}"))
                        .role(Role::Button)
                        .aria_label("Reveal in folder")
                        .flex_none()
                        .px(px(8.0))
                        .h(px(22.0))
                        .flex()
                        .items_center()
                        .rounded(px(5.0))
                        .text_size(px(11.0))
                        .text_color(p.text_muted)
                        .hover(|s| s.bg(white_alpha(0.1)).text_color(p.text_strong))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.reveal(ix, cx);
                        }))
                        .child("Reveal"),
                )
            })
    }

    fn block(
        &self,
        id: &'static str,
        title: &'static str,
        section: Section,
        none: &'static str,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let rows: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.section == section)
            .map(|(ix, r)| self.row(ix, r, p, cx))
            .collect();
        let none_here = rows.is_empty();
        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(12.0))
                    .pb(px(4.0))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text_muted)
                    .child(title.to_uppercase()),
            )
            .children(rows)
            .when(none_here, |d| {
                d.child(
                    div()
                        .px(px(12.0))
                        .py(px(6.0))
                        .text_size(px(12.0))
                        .text_color(p.text_dim)
                        .child(none),
                )
            })
    }
}

impl Focusable for HomeTool {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for HomeTool {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let body = div()
            .id("home-body")
            .flex_1()
            .overflow_y_scroll()
            .py(px(12.0))
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(self.block(
                "home-files",
                "Recent files",
                Section::Files,
                "Files you open or change in Oryn show up here.",
                &p,
                cx,
            ))
            .child(self.block(
                "home-folders",
                "Recent folders",
                Section::Folders,
                "Folders you visit show up here.",
                &p,
                cx,
            ))
            .child(self.block(
                "home-favorites",
                "Favourites",
                Section::Favorites,
                "Press + in the sidebar to add a favourite.",
                &p,
                cx,
            ))
            .child(self.block(
                "home-drives",
                "Drives",
                Section::Drives,
                "No drives found.",
                &p,
                cx,
            ));
        div()
            .id("home-tool")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                let ix = this.selected;
                match ev.keystroke.key.as_str() {
                    "up" => this.step(-1, cx),
                    "down" => this.step(1, cx),
                    "enter"
                        if ev.keystroke.modifiers.platform || ev.keystroke.modifiers.control =>
                    {
                        this.reveal(ix, cx)
                    }
                    "enter" => this.open(ix, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(12.0))
                    .child(header(
                        "Home",
                        "Recent files and folders, favourites and drives",
                        &p,
                    ))
                    .child(
                        button("home-clear", "Clear recent", Tone::Plain, &p)
                            .debug_selector(|| "home-clear".into())
                            .on_click(cx.listener(|this, _, _, cx| this.clear(cx))),
                    ),
            )
            .child(list_box(&p).child(body))
    }
}
