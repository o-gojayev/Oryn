use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::scale::px;

use oryn_core::media_columns::MediaColumn;
use oryn_core::settings::{RowHeight, ThemeChoice, UI_SCALES};
use oryn_core::settings_sections::{Section, matches};
use oryn_core::shown::{SidebarSection, ToolbarButton, Visibility};
use oryn_core::spring::Delay;
use oryn_core::ui::arrange::FoldersOnTop;

use super::Workspace;
use crate::actions::*;
use crate::icons::icon;
use crate::pane::ViewMode;
use crate::scrollbar::{Scroll, Scrollbar, Step};
use crate::theme::{OrynTheme, Palette, TRAYS, black_alpha, hex, with_alpha};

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
        "Compare a checksum of each copied file with its source and report any mismatch. Copying takes longer.",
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
        "Searches",
        "Show your saved searches in the sidebar.",
    ),
    (
        Toggle::Section(SidebarSection::Remote),
        Section::Sidebar,
        "settings-show-remote",
        "Remote (SFTP)",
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
        Section::Updates => "section-updates",
    }
}

struct Control {
    section: Section,
    title: &'static str,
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
        self.set_view(view, window, cx);
        if let Some(f) = &self.settings_open {
            window.focus(f, cx);
        }
    }

    fn pick_scale(&mut self, percent: u16, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.ui_scale = percent;
        crate::scale::apply(percent, window);
        self.persist(cx);
        cx.refresh_windows();
    }

    pub(super) fn set_folders_on_top(&mut self, folders: FoldersOnTop, cx: &mut Context<Self>) {
        self.settings.folders_on_top = folders;
        for pane in self.tabs.iter().flatten().cloned().collect::<Vec<_>>() {
            pane.update(cx, |p, cx| p.set_folders_on_top(folders, cx));
        }
        self.persist(cx);
        cx.notify();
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
        let current = cx.try_global::<OrynTheme>().map(|t| t.tray).unwrap_or(0) % TRAYS.len();
        let section = |label: &'static str, hint: &'static str| {
            div()
                .mb(px(10.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(p.text_strong)
                        .child(label),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.text_muted)
                        .child(hint),
                )
        };
        let rule = |sel: &'static str| {
            div()
                .debug_selector(move || sel.into())
                .flex_none()
                .h(px(1.0))
                .bg(p.ink(0.1))
        };
        let theme_choice = self.settings.theme;
        let theme_modes = [
            (ThemeChoice::Light, "Light"),
            (ThemeChoice::Dark, "Dark"),
            (ThemeChoice::System, "System"),
        ]
        .into_iter()
        .enumerate()
        .map(|(ix, (choice, label))| {
            let on = theme_choice == choice;
            let handle = self.theme_focus[ix].clone().tab_stop(on);
            div()
                .id(("theme", ix))
                .debug_selector(move || format!("theme-{}", label.to_lowercase()))
                .track_focus(&handle)
                .role(Role::RadioButton)
                .aria_label(label)
                .aria_selected(on)
                .flex_1()
                .flex()
                .justify_center()
                .py(px(5.0))
                .rounded(px(6.0))
                .text_size(px(12.5))
                .cursor_pointer()
                .text_color(if on { p.on_accent } else { p.text })
                .when(on, |d| d.bg(p.accent))
                .when(!on, |d| d.hover(|s| s.bg(p.ink(0.08))))
                .on_click(cx.listener(move |this, _, w, cx| {
                    w.focus(&this.theme_focus[ix], cx);
                    this.pick_theme(choice, cx)
                }))
                .child(label)
        });
        let row_height = self.settings.row_height;
        let row_height_modes = [
            (RowHeight::Compact, "Compact"),
            (RowHeight::Normal, "Normal"),
            (RowHeight::Roomy, "Roomy"),
        ]
        .into_iter()
        .enumerate()
        .map(|(ix, (choice, label))| {
            let on = row_height == choice;
            let handle = self.row_height_focus[ix].clone().tab_stop(on);
            div()
                .id(("row-height", ix))
                .debug_selector(move || format!("row-height-{}", label.to_lowercase()))
                .track_focus(&handle)
                .role(Role::RadioButton)
                .aria_label(label)
                .aria_selected(on)
                .flex_1()
                .flex()
                .justify_center()
                .py(px(5.0))
                .rounded(px(6.0))
                .text_size(px(12.5))
                .cursor_pointer()
                .text_color(if on { p.on_accent } else { p.text })
                .when(on, |d| d.bg(p.accent))
                .when(!on, |d| d.hover(|s| s.bg(p.ink(0.08))))
                .on_click(cx.listener(move |this, _, w, cx| {
                    w.focus(&this.row_height_focus[ix], cx);
                    this.pick_row_height(choice, cx)
                }))
                .child(label)
        });
        let swatches = TRAYS.iter().enumerate().map(|(ix, tray)| {
            let on = ix == current;
            let c = hex(tray.accent);
            div()
                .id(("tray", ix))
                .debug_selector(move || format!("tray-{ix}"))
                .role(Role::RadioButton)
                .aria_label(tray.name)
                .aria_selected(on)
                .tab_stop(true)
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .w(px(72.0))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.pick_tray(ix, cx)))
                .child(
                    div()
                        .size(px(30.0))
                        .rounded_full()
                        .bg(c)
                        .border_2()
                        .border_color(if on {
                            hex(0xffffff)
                        } else {
                            with_alpha(c, 0.4)
                        })
                        .shadow(vec![BoxShadow {
                            color: with_alpha(c, if on { 0.55 } else { 0.25 }),
                            offset: point(px(0.0), px(3.0)),
                            blur_radius: px(10.0),
                            spread_radius: px(0.0),
                            inset: false,
                        }]),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_center()
                        .text_color(if on { p.text_strong } else { p.text_muted })
                        .child(tray.name),
                )
        });
        let views = [
            (ViewMode::List, "List"),
            (ViewMode::Grid, "Grid"),
            (ViewMode::Columns, "Columns"),
        ]
        .into_iter()
        .map(|(mode, label)| {
            let on = self.view == mode;
            div()
                .id(SharedString::from(format!("view-{label}")))
                .role(Role::RadioButton)
                .aria_label(label)
                .aria_selected(on)
                .tab_stop(true)
                .flex_1()
                .flex()
                .justify_center()
                .py(px(5.0))
                .rounded(px(6.0))
                .text_size(px(12.5))
                .cursor_pointer()
                .text_color(if on { p.on_accent } else { p.text })
                .when(on, |d| d.bg(p.accent))
                .when(!on, |d| d.hover(|s| s.bg(p.ink(0.08))))
                .on_click(cx.listener(move |this, _, w, cx| this.pick_view(mode, w, cx)))
                .child(label)
        });
        let folder_modes = [
            (FoldersOnTop::Always, "Always"),
            (FoldersOnTop::ExceptDate, "Except by date"),
            (FoldersOnTop::Never, "Never"),
        ]
        .into_iter()
        .map(|(mode, label)| {
            let on = self.settings.folders_on_top == mode;
            div()
                .id(SharedString::from(format!("folders-{label}")))
                .debug_selector(move || format!("folders-{label}"))
                .role(Role::RadioButton)
                .aria_label(label)
                .aria_selected(on)
                .tab_stop(true)
                .flex_1()
                .flex()
                .justify_center()
                .py(px(5.0))
                .rounded(px(6.0))
                .text_size(px(12.5))
                .cursor_pointer()
                .text_color(if on { p.on_accent } else { p.text })
                .when(on, |d| d.bg(p.accent))
                .when(!on, |d| d.hover(|s| s.bg(p.ink(0.08))))
                .on_click(cx.listener(move |this, _, _, cx| this.set_folders_on_top(mode, cx)))
                .child(label)
        });
        let scales = UI_SCALES.into_iter().map(|percent| {
            let on = self.settings.ui_scale == percent;
            div()
                .id(("scale", usize::from(percent)))
                .debug_selector(move || format!("settings-scale-{percent}"))
                .role(Role::RadioButton)
                .aria_label(format!("{percent}%"))
                .aria_selected(on)
                .tab_stop(true)
                .flex_1()
                .flex()
                .justify_center()
                .py(px(5.0))
                .rounded(px(6.0))
                .text_size(px(12.5))
                .cursor_pointer()
                .text_color(if on { p.on_accent } else { p.text })
                .when(on, |d| d.bg(p.accent))
                .when(!on, |d| d.hover(|s| s.bg(p.ink(0.08))))
                .on_click(cx.listener(move |this, _, w, cx| this.pick_scale(percent, w, cx)))
                .child(format!("{percent}%"))
        });
        let spring_on = self.settings.spring_loading;
        let delays = Delay::ALL.into_iter().map(|delay| {
            let on = self.settings.spring_delay == delay;
            let label = delay.label();
            div()
                .id(SharedString::from(format!("spring-delay-{label}")))
                .debug_selector(move || format!("spring-delay-{label}"))
                .role(Role::RadioButton)
                .aria_label(label)
                .aria_selected(on)
                .tab_stop(true)
                .flex_1()
                .flex()
                .justify_center()
                .py(px(5.0))
                .rounded(px(6.0))
                .text_size(px(12.5))
                .text_color(if on { p.on_accent } else { p.text })
                .when(on, |d| d.bg(p.accent))
                .when(!on, |d| d.hover(|s| s.bg(p.ink(0.08))))
                .when(spring_on, |d| {
                    d.cursor_pointer().on_click(
                        cx.listener(move |this, _, _, cx| this.set_spring(true, delay, cx)),
                    )
                })
                .child(label)
        });
        let group = div()
            .id("spring-delay-group")
            .debug_selector(|| "spring-delay-group".into())
            .role(Role::RadioGroup)
            .aria_label(DELAY_TITLE)
            .test_support()
            .flex()
            .flex_col()
            .pb(px(8.0))
            .when(!spring_on, |d| d.opacity(0.5))
            .child(
                div()
                    .mt(px(4.0))
                    .flex()
                    .p(px(2.0))
                    .gap(px(2.0))
                    .rounded(px(8.0))
                    .bg(p.ink(0.06))
                    .children(delays),
            )
            .child(
                div()
                    .mt(px(6.0))
                    .text_size(px(11.5))
                    .text_color(p.text_muted)
                    .child("How long to hold a drag over a folder before it opens: 0.4, 0.7 or 1.2 seconds."),
            );
        let editor = if self.settings.editor.trim().is_empty() {
            "System text editor".to_string()
        } else {
            self.settings.editor.clone()
        };
        let editor_row = div()
            .id("editor-row")
            .debug_selector(|| "editor-row".into())
            .role(Role::Button)
            .aria_label("Editor")
            .tab_stop(true)
            .flex()
            .items_center()
            .gap(px(12.0))
            .py(px(8.0))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, w, cx| this.set_editor(&SetEditor, w, cx)))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(p.text_strong)
                            .child("Editor"),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(p.text_muted)
                            .child(editor),
                    ),
            );
        let theme_control =
            Control {
                section: Section::Look,
                title: "Theme",
                words: "Light Dark System colour theme follows the computer",
                el: div()
                    .flex()
                    .flex_col()
                    .child(section("Theme", "Light, dark, or follow the computer."))
                    .child(
                        div()
                            .id("theme-group")
                            .debug_selector(|| "theme-group".into())
                            .key_context("ThemeGroup")
                            .on_action(cx.listener(|this, _: &PickThemeBefore, w, cx| {
                                this.step_theme(-1, w, cx)
                            }))
                            .on_action(cx.listener(|this, _: &PickThemeAfter, w, cx| {
                                this.step_theme(1, w, cx)
                            }))
                            .role(Role::RadioGroup)
                            .aria_label("Theme")
                            .flex()
                            .p(px(2.0))
                            .gap(px(2.0))
                            .rounded(px(8.0))
                            .bg(p.ink(0.06))
                            .children(theme_modes),
                    )
                    .into_any_element(),
            };
        let mut controls: Vec<Control> = vec![
            theme_control,
            Control {
                section: Section::Look,
                title: "Accent color",
                words: "Selection, folders and buttons. Pick a colour theme tray.",
                el: div()
                    .flex()
                    .flex_col()
                    .child(section(
                        "Accent colour",
                        "The colour of selections, folders and buttons.",
                    ))
                    .child(
                        div()
                            .debug_selector(|| "settings-accent".into())
                            .flex()
                            .justify_between()
                            .children(swatches),
                    )
                    .into_any_element(),
            },
            Control {
                section: Section::Look,
                title: "Row height",
                words: "How close the rows of a list are. Compact Normal Roomy",
                el: div()
                    .flex()
                    .flex_col()
                    .child(section("Row height", "How close the rows of a list are."))
                    .child(
                        div()
                            .id("row-height-group")
                            .debug_selector(|| "row-height-group".into())
                            .key_context("RowHeightGroup")
                            .on_action(cx.listener(|this, _: &PickRowHeightBefore, w, cx| {
                                this.step_row_height(-1, w, cx)
                            }))
                            .on_action(cx.listener(|this, _: &PickRowHeightAfter, w, cx| {
                                this.step_row_height(1, w, cx)
                            }))
                            .role(Role::RadioGroup)
                            .aria_label("Row height")
                            .flex()
                            .p(px(2.0))
                            .gap(px(2.0))
                            .rounded(px(8.0))
                            .bg(p.ink(0.06))
                            .children(row_height_modes),
                    )
                    .into_any_element(),
            },
            Control {
                section: Section::Files,
                title: "View",
                words: "List Grid Columns how a folder opens",
                el: div()
                    .flex()
                    .flex_col()
                    .child(section(
                        "View",
                        "How folders open: as a list, as a grid of icons or in columns.",
                    ))
                    .child(
                        div()
                            .debug_selector(|| "settings-view".into())
                            .flex()
                            .p(px(2.0))
                            .gap(px(2.0))
                            .rounded(px(8.0))
                            .bg(p.ink(0.06))
                            .children(views),
                    )
                    .into_any_element(),
            },
        ];
        controls.push(Control {
            section: Section::Look,
            title: "Interface scale",
            words: "Zoom the whole interface from 80% to 150%",
            el: div()
                .flex()
                .flex_col()
                .child(section(
                    "Interface scale",
                    "Makes all text and controls larger or smaller.",
                ))
                .child(
                    div()
                        .flex()
                        .p(px(2.0))
                        .gap(px(2.0))
                        .rounded(px(8.0))
                        .bg(p.ink(0.06))
                        .children(scales),
                )
                .into_any_element(),
        });
        controls.push(Control {
            section: Section::Files,
            title: "Folders on top",
            words: "Keep folders above files when sorting. Except by date mixes them when sorting by date modified.",
            el: div()
                .flex()
                .flex_col()
                .child(section(
                    "Folders on top",
                    "Keep folders above files when sorting. \"Except by date\" mixes them when sorting by date modified.",
                ))
                .child(
                    div()
                        .debug_selector(|| "settings-folders".into())
                        .flex()
                        .p(px(2.0))
                        .gap(px(2.0))
                        .rounded(px(8.0))
                        .bg(p.ink(0.06))
                        .children(folder_modes),
                )
                .into_any_element(),
        });
        let mut group = Some(group);
        for (t, sec, sel, label, hint) in TOGGLES {
            let on = self.toggle_value(t);
            let el = div()
                .id(sel)
                .debug_selector(|| sel.into())
                .role(Role::Switch)
                .aria_label(label)
                .aria_toggled(if on { Toggled::True } else { Toggled::False })
                .tab_stop(true)
                .flex()
                .items_center()
                .gap(px(12.0))
                .py(px(2.0))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, w, cx| this.flip(t, w, cx)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(p.text_strong)
                                .child(label),
                        )
                        .child(
                            div()
                                .debug_selector(|| format!("{sel}-hint"))
                                .text_size(px(11.5))
                                .text_color(p.text_muted)
                                .child(hint),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .w(px(36.0))
                        .h(px(20.0))
                        .p(px(2.0))
                        .rounded_full()
                        .flex()
                        .when(on, |d| d.justify_end().bg(p.accent))
                        .when(!on, |d| d.bg(p.ink(0.16)))
                        .child(div().size(px(16.0)).rounded_full().bg(hex(0xffffff))),
                )
                .into_any_element();
            controls.push(Control {
                section: sec,
                title: label,
                words: hint,
                el,
            });
            if matches!(t, Toggle::Spring) {
                controls.extend(group.take().map(|el| Control {
                    section: Section::Files,
                    title: DELAY_TITLE,
                    words: "Short Normal Long 0.4 0.7 1.2 seconds",
                    el: el.into_any_element(),
                }));
            }
        }
        controls.push(Control {
            section: Section::Editor,
            title: "Editor",
            words: "Program used to open a file with F4",
            el: editor_row.into_any_element(),
        });
        let mut cards: Vec<(Section, Vec<AnyElement>)> = Vec::new();
        for control in controls {
            let visible = if searching {
                matches(&query, &[control.title, control.words])
            } else {
                control.section == self.settings_section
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
            body.push(Self::settings_card(rows, p).into_any_element());
        }
        if searching && body.is_empty() {
            body.push(
                div()
                    .py(px(12.0))
                    .text_size(px(13.0))
                    .text_color(p.text_muted)
                    .child(format!("No settings match \"{query}\"."))
                    .into_any_element(),
            );
        }
        let heading = if searching {
            "Search results"
        } else {
            self.settings_section.title()
        };
        let summary = (!searching).then(|| self.settings_section.summary());
        let sidebar_rows = Section::ALL.iter().enumerate().map(|(ix, &s)| {
            let on = !searching && s == self.settings_section;
            div()
                .id(selector(s))
                .track_focus(&self.settings_rows[ix])
                .debug_selector(move || selector(s).into())
                .role(Role::Tab)
                .aria_label(s.title())
                .aria_selected(on)
                .tab_stop(true)
                .flex()
                .items_center()
                .gap(px(9.0))
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(7.0))
                .text_size(px(13.0))
                .cursor_pointer()
                .text_color(if on { p.on_accent } else { p.text })
                .when(on, |d| d.bg(p.accent))
                .when(!on, |d| d.hover(|h| h.bg(p.ink(0.08))))
                .on_click(cx.listener(move |this, _, w, cx| this.pick_section(s, w, cx)))
                .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, w, cx| {
                    if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                        this.pick_section(s, w, cx);
                    }
                }))
                .child(icon(
                    s.icon(),
                    15.0,
                    if on { p.on_accent } else { p.text_muted },
                ))
                .child(s.title())
        });
        let search_box = self.settings_search.as_ref().map(|search| {
            div()
                .debug_selector(|| "settings-search".into())
                .flex()
                .pb(px(8.0))
                .child(crate::tools::field(search, p))
        });
        Some(
            div()
                .id("settings-overlay")
                .key_context("Dialog SettingsDialog")
                .track_focus(focus)
                .on_action(cx.listener(|this, _: &CancelPrompt, w, cx| this.close_settings(w, cx)))
                .on_action(
                    cx.listener(|this, _: &MoveUp, _, cx| {
                        this.scroll_settings(Step::Line(-1.0), cx)
                    }),
                )
                .on_action(cx.listener(|this, _: &MoveDown, _, cx| {
                    this.scroll_settings(Step::Line(1.0), cx)
                }))
                .on_action(
                    cx.listener(|this, _: &PageUp, _, cx| {
                        this.scroll_settings(Step::Page(-1.0), cx)
                    }),
                )
                .on_action(cx.listener(|this, _: &PageDown, _, cx| {
                    this.scroll_settings(Step::Page(1.0), cx)
                }))
                .on_action(
                    cx.listener(|this, _: &MoveHome, _, cx| this.scroll_settings(Step::Start, cx)),
                )
                .on_action(
                    cx.listener(|this, _: &MoveEnd, _, cx| this.scroll_settings(Step::End, cx)),
                )
                .on_action(
                    cx.listener(|this, _: &SettingsNextFocus, w, cx| {
                        this.settings_tab(false, w, cx)
                    }),
                )
                .on_action(cx.listener(|this, _: &SettingsPreviousFocus, w, cx| {
                    this.settings_tab(true, w, cx)
                }))
                .occlude()
                .absolute()
                .inset_0()
                .flex()
                .items_start()
                .justify_center()
                .pt(relative(0.05))
                .bg(black_alpha(0.55))
                .on_click(cx.listener(|this, _, w, cx| this.close_settings(w, cx)))
                .child(
                    div()
                        .id("settings")
                        .tab_group()
                        .debug_selector(|| "settings-dialog".into())
                        .role(Role::Dialog)
                        .aria_label("Settings")
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .w(px(780.0))
                        .max_w(relative(0.95))
                        .max_h(relative(0.9))
                        .flex()
                        .flex_col()
                        .py(px(20.0))
                        .px(px(24.0))
                        .rounded(px(14.0))
                        .bg(p.card.opacity(0.97))
                        .border_1()
                        .border_color(p.ink(0.12))
                        .shadow(vec![BoxShadow {
                            color: black_alpha(0.75),
                            offset: point(px(0.0), px(28.0)),
                            blur_radius: px(70.0),
                            spread_radius: px(0.0),
                            inset: false,
                        }])
                        .child(
                            div()
                                .debug_selector(|| "settings-title".into())
                                .pb(px(12.0))
                                .text_size(px(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text_strong)
                                .child("Settings"),
                        )
                        .child(rule("settings-rule-top"))
                        .child(
                            div()
                                .flex()
                                .flex_1()
                                .min_h_0()
                                .child(
                                    div()
                                        .flex_none()
                                        .w(px(190.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .pt(px(10.0))
                                        .pr(px(14.0))
                                        .mr(px(18.0))
                                        .border_r_1()
                                        .border_color(p.ink(0.08))
                                        .children(search_box)
                                        .child(
                                            div()
                                                .key_context("SettingsSections")
                                                .on_action(cx.listener(
                                                    |this, _: &MoveSectionUp, w, cx| {
                                                        this.step_section(-1, w, cx)
                                                    },
                                                ))
                                                .on_action(cx.listener(
                                                    |this, _: &MoveSectionDown, w, cx| {
                                                        this.step_section(1, w, cx)
                                                    },
                                                ))
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.0))
                                                .children(sidebar_rows),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .min_h_0()
                                        .child(
                                            div()
                                                .debug_selector(|| "settings-section-title".into())
                                                .pt(px(10.0))
                                                .pb(px(12.0))
                                                .flex()
                                                .flex_col()
                                                .gap(px(3.0))
                                                .child(
                                                    div()
                                                        .text_size(px(17.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(p.text_strong)
                                                        .child(heading),
                                                )
                                                .when_some(summary, |d, text| {
                                                    d.child(
                                                        div()
                                                            .text_size(px(12.0))
                                                            .text_color(p.text_muted)
                                                            .child(text),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .relative()
                                                .flex()
                                                .flex_col()
                                                .flex_1()
                                                .min_h_0()
                                                .child(
                                                    div()
                                                        .id("settings-body")
                                                        .debug_selector(|| "settings-body".into())
                                                        .track_scroll(scroll.handle())
                                                        .flex()
                                                        .flex_col()
                                                        .flex_1()
                                                        .min_h_0()
                                                        .pt(px(4.0))
                                                        .pb(px(4.0))
                                                        .overflow_y_scroll()
                                                        .children(body),
                                                )
                                                .child(Scrollbar::new(
                                                    "settings-scrollbar",
                                                    &scroll,
                                                )),
                                        ),
                                ),
                        )
                        .child(rule("settings-rule-bottom"))
                        .child(
                            div()
                                .mt(px(16.0))
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(p.text_muted)
                                        .child(concat!("Oryn ", env!("CARGO_PKG_VERSION"))),
                                )
                                .child(
                                    div()
                                        .id("settings-done")
                                        .debug_selector(|| "btn-settings-done".into())
                                        .role(Role::Button)
                                        .aria_label("Done")
                                        .tab_stop(true)
                                        .px(px(16.0))
                                        .py(px(6.0))
                                        .rounded(px(7.0))
                                        .bg(p.accent)
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.on_accent)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(p.accent_hover))
                                        .on_click(
                                            cx.listener(|this, _, w, cx| {
                                                this.close_settings(w, cx)
                                            }),
                                        )
                                        .child("Done"),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}
