use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::scale::px;

use oryn_core::media_columns::MediaColumn;
use oryn_core::settings::{DEFAULT_TEXT_SIZE, RowHeight, ThemeChoice, step_text_size};
use oryn_core::settings_sections::{Section, matches};
use oryn_core::shown::{SidebarSection, ToolbarButton, Visibility};
use oryn_core::ui::arrange::FoldersOnTop;

use super::Workspace;
use crate::actions::*;
use crate::pane::ViewMode;
use crate::scrollbar::{Scroll, Step};
use crate::theme::{OrynTheme, Palette};

mod choices;
mod chrome;
mod commands;
mod shortcuts;
mod toggles;

#[derive(Clone, Copy)]
enum Toggle {
    ShowHidden,
    ConfirmDelete,
    UseTrash,
    VerifyCopies,
    Dual,
    Sidebar,
    StartOnHome,
    FolderSizes,
    Spring,
    CheckUpdates,
    TypeChips,
    Dimensions,
    Length,
    Preview,
    SelectionBar,
    Section(SidebarSection),
    Button(ToolbarButton),
}

pub(crate) const HIDDEN_HELP: &str = if cfg!(windows) {
    "List files and folders whose names start with a dot, and those with the Windows Hidden attribute."
} else if cfg!(target_os = "macos") {
    "List files and folders whose names start with a dot, and those with the macOS hidden flag."
} else {
    "List files and folders whose names start with a dot."
};

const TOGGLES: [(Toggle, Section, &str, &str, &str); 23] = [
    (
        Toggle::ShowHidden,
        Section::Files,
        "settings-hidden",
        "Show hidden files",
        HIDDEN_HELP,
    ),
    (
        Toggle::TypeChips,
        Section::Files,
        "settings-type-chips",
        "Show type filters",
        "Show a row of chips above the file list that show only images, videos, documents and other types.",
    ),
    (
        Toggle::ConfirmDelete,
        Section::Deleting,
        "settings-confirm",
        "Ask before deleting",
        "Show a confirmation before moving items to the Trash or deleting them.",
    ),
    (
        Toggle::UseTrash,
        Section::Deleting,
        "settings-trash",
        "Move to Trash",
        "Delete sends items to the Trash. Turn off to delete them right away.",
    ),
    (
        Toggle::VerifyCopies,
        Section::CopyMove,
        "settings-verify",
        "Verify after copy",
        "Read each copy back and compare its BLAKE3 checksum with the source before it counts as done. A mismatch is reported, the bad copy is removed and a move keeps the original. Copying takes longer.",
    ),
    (
        Toggle::Dual,
        Section::Window,
        "settings-dual",
        "Dual pane",
        "Show two file panes side by side.",
    ),
    (
        Toggle::Sidebar,
        Section::Sidebar,
        "settings-sidebar",
        "Show sidebar",
        "Show favourites and drives on the left.",
    ),
    (
        Toggle::StartOnHome,
        Section::Window,
        "settings-home",
        "Start on Home",
        "Open Home with your recent files, favourites and drives when Oryn starts.",
    ),
    (
        Toggle::FolderSizes,
        Section::Files,
        "settings-folder-sizes",
        "Measure folder sizes",
        "Fill the Size column for folders in the background whenever a folder opens.",
    ),
    (
        Toggle::Dimensions,
        Section::Files,
        "settings-dimensions",
        "Show Dimensions column",
        "Add a column to the list view with the width and height of each image, filled in as the files are read.",
    ),
    (
        Toggle::Length,
        Section::Files,
        "settings-length",
        "Show Length column",
        "Add a column to the list view with the length of each audio and video file, filled in as the files are read.",
    ),
    (
        Toggle::Preview,
        Section::Window,
        "settings-preview",
        "Preview panel",
        "Show the selected file on the right.",
    ),
    (
        Toggle::SelectionBar,
        Section::Window,
        "settings-selection-bar",
        "Selection bar",
        "Show cut, copy and delete under the files while some are selected.",
    ),
    (
        Toggle::Section(SidebarSection::Bookmarks),
        Section::Sidebar,
        "settings-show-bookmarks",
        "Bookmarks",
        "Show your bookmarked files and folders in the sidebar.",
    ),
    (
        Toggle::Section(SidebarSection::Searches),
        Section::Sidebar,
        "settings-show-searches",
        "Saved searches",
        "Show your saved searches in the sidebar.",
    ),
    (
        Toggle::Section(SidebarSection::Remote),
        Section::Sidebar,
        "settings-show-remote",
        "Servers",
        "Show your saved SFTP servers in the sidebar.",
    ),
    (
        Toggle::Section(SidebarSection::Tags),
        Section::Sidebar,
        "settings-show-tags",
        "Tags",
        "Show your colour tags in the sidebar.",
    ),
    (
        Toggle::Button(ToolbarButton::Sync),
        Section::Toolbar,
        "settings-show-sync",
        "Sync browsing",
        "Show a button that makes both panes open matching folders together.",
    ),
    (
        Toggle::Button(ToolbarButton::Flat),
        Section::Toolbar,
        "settings-show-flat",
        "Flat view",
        "Show a button that lists the files of every subfolder in one list.",
    ),
    (
        Toggle::Button(ToolbarButton::Remote),
        Section::Toolbar,
        "settings-show-remote-button",
        "Remote servers",
        "Show a button that opens your SFTP servers.",
    ),
    (
        Toggle::Button(ToolbarButton::Shelf),
        Section::Toolbar,
        "settings-show-shelf",
        "Shelf",
        "Show a button that opens the Shelf, a place to gather files before you copy or move them.",
    ),
    (
        Toggle::Spring,
        Section::Files,
        "settings-spring",
        "Open folders while dragging",
        "Hold a drag over a folder, a tile or a path segment to open it in the same pane.",
    ),
    (
        Toggle::CheckUpdates,
        Section::Updates,
        "settings-updates",
        "Check for updates",
        "Look for a newer Oryn release on GitHub when the app starts.",
    ),
];

const ROW_HEIGHTS: [RowHeight; 3] = [RowHeight::Compact, RowHeight::Normal, RowHeight::Roomy];

const DELAY_TITLE: &str = "How long to hold a drag over a folder before it opens";

fn selector(section: Section) -> &'static str {
    match section {
        Section::Look => "section-look",
        Section::Files => "section-files",
        Section::Deleting => "section-deleting",
        Section::CopyMove => "section-copy-move",
        Section::Window => "section-window",
        Section::Sidebar => "section-sidebar",
        Section::Toolbar => "section-toolbar",
        Section::Editor => "section-editor",
        Section::Commands => "section-commands",
        Section::Keyboard => "section-keyboard",
        Section::Updates => "section-updates",
    }
}

struct Control {
    section: Section,
    title: SharedString,
    words: &'static str,
    el: AnyElement,
}

impl Workspace {
    pub(super) fn open_settings(
        &mut self,
        _: &OpenSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.settings_open = Some(focus);
        self.settings_scroll = Default::default();
        self.settings_section = Section::Look;
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings"));
        cx.subscribe_in(&search, window, |_, _, _: &InputEvent, _, cx| cx.notify())
            .detach();
        let focus_search = search.clone();
        cx.defer_in(window, move |_, window, cx| {
            focus_search.update(cx, |s, cx| s.focus(window, cx));
        });
        self.settings_search = Some(search);
        self.settings_rows = Section::ALL.iter().map(|_| cx.focus_handle()).collect();
        self.listen_for_keys(cx);
        cx.notify();
    }

    fn scroll_settings(&mut self, step: Step, cx: &mut Context<Self>) {
        self.settings_scroll.step(step);
        cx.notify();
    }

    fn pick_section(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_search
            .iter()
            .for_each(|search| search.update(cx, |s, cx| s.set_value("", window, cx)));
        self.settings_section = section;
        self.settings_scroll = Default::default();
        cx.notify();
    }

    fn step_section(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let current = Section::ALL
            .iter()
            .position(|s| *s == self.settings_section)
            .unwrap_or(0);
        let next = current
            .saturating_add_signed(step)
            .min(Section::ALL.len() - 1);
        self.pick_section(Section::ALL[next], window, cx);
        window.focus(&self.settings_rows[next], cx);
    }

    fn settings_tab(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.settings_rows.clone();
        let search = self
            .settings_search
            .as_ref()
            .map(|s| s.read(cx).focus_handle(cx));
        let row = rows.iter().position(|h| h.is_focused(window));
        let in_search = search.as_ref().is_some_and(|h| h.is_focused(window));
        let current = Section::ALL
            .iter()
            .position(|s| *s == self.settings_section)
            .unwrap_or(0);
        let target = match (backwards, row, in_search) {
            (false, None, true) => rows.get(current).cloned(),
            (false, Some(i), _) => rows.get(i + 1).cloned(),
            (true, Some(0), _) => search,
            (true, Some(i), _) => rows.get(i - 1).cloned(),
            _ => None,
        };
        match target {
            Some(handle) => window.focus(&handle, cx),
            None if backwards => window.focus_prev(cx),
            None => window.focus_next(cx),
        }
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = None;
        self.settings_search = None;
        self.key_intercept = None;
        self.key_recording = None;
        self.command_edit = None;
        self.focus_pane(self.active, window, cx);
    }

    fn toggle_value(&self, t: Toggle) -> bool {
        match t {
            Toggle::ShowHidden => self.settings.show_hidden,
            Toggle::ConfirmDelete => self.settings.confirm_delete,
            Toggle::UseTrash => self.settings.use_trash,
            Toggle::VerifyCopies => self.settings.verify_copies,
            Toggle::Dual => self.dual,
            Toggle::Sidebar => self.sidebar,
            Toggle::StartOnHome => self.settings.start_on_home,
            Toggle::FolderSizes => self.settings.auto_folder_sizes,
            Toggle::Spring => self.settings.spring_loading,
            Toggle::CheckUpdates => self.settings.check_updates,
            Toggle::TypeChips => self.settings.type_chips,
            Toggle::Dimensions => self.settings.show_dimensions,
            Toggle::Length => self.settings.show_length,
            Toggle::Preview => self.preview_panel,
            Toggle::SelectionBar => self.settings.selection_bar,
            Toggle::Section(section) => self.settings.sidebar_sections.shows(section),
            Toggle::Button(button) => self.settings.toolbar_buttons.shows(button),
        }
    }

    fn flip(&mut self, t: Toggle, window: &mut Window, cx: &mut Context<Self>) {
        match t {
            Toggle::ShowHidden => {
                let show = !self.settings.show_hidden;
                self.settings.show_hidden = show;
                for pane in self.tabs.iter().flatten().cloned().collect::<Vec<_>>() {
                    pane.update(cx, |p, cx| {
                        p.show_hidden = show;
                        p.refresh(None, cx);
                    });
                }
            }
            Toggle::ConfirmDelete => self.settings.confirm_delete = !self.settings.confirm_delete,
            Toggle::UseTrash => self.settings.use_trash = !self.settings.use_trash,
            Toggle::VerifyCopies => self.settings.verify_copies = !self.settings.verify_copies,
            Toggle::Dual => {
                self.toggle_panes(&TogglePanes, window, cx);
                if let Some(f) = &self.settings_open {
                    window.focus(f, cx);
                }
            }
            Toggle::Sidebar => self.toggle_sidebar(&ToggleSidebar, window, cx),
            Toggle::Preview => self.toggle_preview_panel(&TogglePreviewPanel, window, cx),
            Toggle::SelectionBar => self.settings.selection_bar = !self.settings.selection_bar,
            Toggle::Section(section) => self.settings.sidebar_sections.toggle(section),
            Toggle::Button(button) => self.settings.toolbar_buttons.toggle(button),
            Toggle::StartOnHome => self.settings.start_on_home = !self.settings.start_on_home,
            Toggle::FolderSizes => {
                let on = !self.settings.auto_folder_sizes;
                self.settings.auto_folder_sizes = on;
                for pane in self.tabs.iter().flatten().cloned().collect::<Vec<_>>() {
                    pane.update(cx, |p, cx| p.set_auto_sizes(on, cx));
                }
            }
            Toggle::Spring => {
                let on = !self.settings.spring_loading;
                self.set_spring(on, self.settings.spring_delay, cx);
            }
            Toggle::TypeChips => {
                let on = !self.settings.type_chips;
                self.settings.type_chips = on;
                for pane in self.tabs.iter().flatten().cloned().collect::<Vec<_>>() {
                    pane.update(cx, |p, cx| p.set_type_chips(on, cx));
                }
            }
            Toggle::Dimensions => {
                self.set_media_column(MediaColumn::Dimensions, !self.settings.show_dimensions, cx)
            }
            Toggle::Length => {
                self.set_media_column(MediaColumn::Length, !self.settings.show_length, cx)
            }
            Toggle::CheckUpdates => {
                self.settings.check_updates = !self.settings.check_updates;
                if self.settings.check_updates {
                    self.check_updates(cx);
                } else {
                    self.update = None;
                }
            }
        }
        self.persist(cx);
        cx.notify();
    }

    fn set_media_column(&mut self, column: MediaColumn, on: bool, cx: &mut Context<Self>) {
        match column {
            MediaColumn::Dimensions => self.settings.show_dimensions = on,
            MediaColumn::Length => self.settings.show_length = on,
        }
        for pane in self.tabs.iter().flatten().cloned().collect::<Vec<_>>() {
            pane.update(cx, |p, cx| p.set_media_column(column, on, cx));
        }
    }

    pub(super) fn toggle_media_column(
        &mut self,
        column: MediaColumn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on = match column {
            MediaColumn::Dimensions => !self.settings.show_dimensions,
            MediaColumn::Length => !self.settings.show_length,
        };
        self.set_media_column(column, on, cx);
        self.persist(cx);
        self.focus_pane(self.active, window, cx);
        cx.notify();
    }

    fn pick_tray(&mut self, tray: usize, cx: &mut Context<Self>) {
        cx.update_global::<OrynTheme, _>(|t, _| t.tray = tray);
        cx.refresh_windows();
        self.persist(cx);
    }

    fn step_theme(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        const ORDER: [ThemeChoice; 3] =
            [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::System];
        let current = ORDER
            .iter()
            .position(|c| *c == self.settings.theme)
            .unwrap_or(1) as isize;
        let next = (current + step).clamp(0, ORDER.len() as isize - 1) as usize;
        window.focus(&self.theme_focus[next], cx);
        self.pick_theme(ORDER[next], cx);
    }

    fn pick_theme(&mut self, choice: ThemeChoice, cx: &mut Context<Self>) {
        cx.update_global::<OrynTheme, _>(|t, _| t.choice = choice);
        cx.refresh_windows();
        self.persist(cx);
    }

    fn step_row_height(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let current = ROW_HEIGHTS
            .iter()
            .position(|c| *c == self.settings.row_height)
            .unwrap_or(1) as isize;
        let next = (current + step).clamp(0, ROW_HEIGHTS.len() as isize - 1) as usize;
        window.focus(&self.row_height_focus[next], cx);
        self.pick_row_height(ROW_HEIGHTS[next], cx);
    }

    fn pick_row_height(&mut self, height: RowHeight, cx: &mut Context<Self>) {
        self.settings.row_height = height;
        for pane in self.tabs.iter().flatten().cloned().collect::<Vec<_>>() {
            pane.update(cx, |p, cx| p.set_row_height(height, cx));
        }
        self.persist(cx);
        cx.notify();
    }

    fn pick_view(&mut self, view: ViewMode, window: &mut Window, cx: &mut Context<Self>) {
        self.view = view;
        for pane in self.tabs.iter().flatten().cloned().collect::<Vec<_>>() {
            pane.update(cx, |p, cx| p.set_default_view(view, cx));
        }
        self.persist(cx);
        cx.notify();
        if let Some(f) = &self.settings_open {
            window.focus(f, cx);
        }
    }

    fn pick_scale(&mut self, text_size: u16, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.text_size = text_size;
        crate::scale::apply(text_size, window);
        self.persist(cx);
        cx.refresh_windows();
    }

    pub(super) fn step_scale(&mut self, steps: i32, window: &mut Window, cx: &mut Context<Self>) {
        let text_size = step_text_size(self.settings.text_size, steps);
        self.show_scale(text_size, window, cx);
    }

    pub(super) fn reset_scale(
        &mut self,
        _: &ScaleReset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_scale(DEFAULT_TEXT_SIZE, window, cx);
    }

    fn show_scale(&mut self, text_size: u16, window: &mut Window, cx: &mut Context<Self>) {
        if text_size != self.settings.text_size {
            self.pick_scale(text_size, window, cx);
        }
        self.report(format!("Interface size {text_size} px"), cx);
    }

    pub(super) fn set_folders_on_top(&mut self, folders: FoldersOnTop, cx: &mut Context<Self>) {
        self.settings.folders_on_top = folders;
        for pane in self.tabs.iter().flatten().cloned().collect::<Vec<_>>() {
            pane.update(cx, |p, cx| p.set_folders_on_top(folders, cx));
        }
        self.persist(cx);
        cx.notify();
    }

    fn settings_query(&self, cx: &App) -> String {
        self.settings_search
            .as_ref()
            .map(|s| s.read(cx).value().to_string())
            .unwrap_or_default()
    }

    pub(super) fn render_settings(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let focus = self.settings_open.as_ref()?;
        let scroll: Scroll = self.settings_scroll.clone();
        let query = self.settings_query(cx).trim().to_string();
        let searching = !query.is_empty();
        let controls = settings_controls(self, p, cx);
        let body = visible_body(controls, p, self.settings_section, &query, searching);
        Some(chrome::overlay(
            self, p, cx, focus, &scroll, body, searching,
        ))
    }
}

fn settings_controls(ws: &Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Vec<Control> {
    let mut controls = vec![
        choices::theme_control(ws, p, cx),
        choices::accent_control(p, cx),
        choices::row_height_control(ws, p, cx),
        choices::view_control(ws, p, cx),
        choices::scale_control(ws, p, cx),
        choices::folders_control(ws, p, cx),
    ];
    let mut spring = Some(choices::spring_delay_control(ws, p, cx));
    let mut speed = Some(choices::speed_limit_control(ws, p, cx));
    for entry in TOGGLES {
        let after = match entry.0 {
            Toggle::Spring => spring.take(),
            Toggle::VerifyCopies => speed.take(),
            _ => None,
        };
        controls.push(toggles::toggle_control(ws, p, cx, entry));
        controls.extend(after);
    }
    controls.push(toggles::editor_control(ws, p, cx));
    controls.extend(commands::command_controls(ws, p, cx));
    controls.extend(shortcuts::shortcut_controls(ws, p, cx));
    controls
}

fn visible_body(
    controls: Vec<Control>,
    p: &Palette,
    section: Section,
    query: &str,
    searching: bool,
) -> Vec<AnyElement> {
    let mut cards: Vec<(Section, Vec<AnyElement>)> = Vec::new();
    for control in controls {
        let visible = if searching {
            matches(query, &[&control.title, control.words])
        } else {
            control.section == section
        };
        if !visible {
            continue;
        }
        match cards.last_mut() {
            Some((sec, rows)) if *sec == control.section => rows.push(control.el),
            _ => cards.push((control.section, vec![control.el])),
        }
    }
    let mut body: Vec<AnyElement> = Vec::new();
    for (sec, rows) in cards {
        if searching {
            body.push(
                div()
                    .mt(px(if body.is_empty() { 0.0 } else { 14.0 }))
                    .mb(px(6.0))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text_muted)
                    .child(sec.title())
                    .into_any_element(),
            );
        }
        body.push(settings_card(rows, p).into_any_element());
    }
    if searching && body.is_empty() {
        body.push(
            div()
                .py(px(12.0))
                .text_size(px(14.0))
                .text_color(p.text_muted)
                .child(format!("No settings match \"{query}\"."))
                .into_any_element(),
        );
    }
    body
}

fn settings_card(rows: Vec<AnyElement>, p: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .rounded(px(10.0))
        .bg(p.ink(0.035))
        .border_1()
        .border_color(p.ink(0.08))
        .children(rows.into_iter().enumerate().map(|(ix, row)| {
            div()
                .px(px(14.0))
                .py(px(10.0))
                .when(ix > 0, |d| d.border_t_1().border_color(p.ink(0.07)))
                .child(row)
        }))
}
