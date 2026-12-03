use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::scale::px;

use oryn_core::media_columns::MediaColumn;
use oryn_core::settings::{ThemeChoice, UI_SCALES};
use oryn_core::spring::Delay;
use oryn_core::ui::arrange::FoldersOnTop;

use super::Workspace;
use crate::actions::*;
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
}

pub(crate) const HIDDEN_HELP: &str = if cfg!(windows) {
    "List files and folders whose names start with a dot, and those with the Windows Hidden attribute."
} else if cfg!(target_os = "macos") {
    "List files and folders whose names start with a dot, and those with the macOS hidden flag."
} else {
    "List files and folders whose names start with a dot."
};

const TOGGLES: [(Toggle, &str, &str, &str); 13] = [
    (
        Toggle::ShowHidden,
        "settings-hidden",
        "Show hidden files",
        HIDDEN_HELP,
    ),
    (
        Toggle::TypeChips,
        "settings-type-chips",
        "Show type filters",
        "Show a row of chips above the file list that show only images, videos, documents and other types.",
    ),
    (
        Toggle::ConfirmDelete,
        "settings-confirm",
        "Ask before deleting",
        "Show a confirmation before moving items to the Trash or deleting them.",
    ),
    (
        Toggle::UseTrash,
        "settings-trash",
        "Move to Trash",
        "Delete sends items to the Trash. Turn off to delete them right away.",
    ),
    (
        Toggle::VerifyCopies,
        "settings-verify",
        "Verify after copy",
        "Compare a checksum of each copied file with its source and report any mismatch. Copying takes longer.",
    ),
    (
        Toggle::Dual,
        "settings-dual",
        "Dual pane",
        "Show two file panes side by side.",
    ),
    (
        Toggle::Sidebar,
        "settings-sidebar",
        "Sidebar",
        "Show favourites, drives and tags on the left.",
    ),
    (
        Toggle::StartOnHome,
        "settings-home",
        "Start on Home",
        "Open Home with your recent files, favourites and drives when Oryn starts.",
    ),
    (
        Toggle::FolderSizes,
        "settings-folder-sizes",
        "Measure folder sizes",
        "Fill the Size column for folders in the background whenever a folder opens.",
    ),
    (
        Toggle::Dimensions,
        "settings-dimensions",
        "Show Dimensions column",
        "Add a column to the list view with the width and height of each image, filled in as the files are read.",
    ),
    (
        Toggle::Length,
        "settings-length",
        "Show Length column",
        "Add a column to the list view with the length of each audio and video file, filled in as the files are read.",
    ),
    (
        Toggle::Spring,
        "settings-spring",
        "Open folders while dragging",
        "Hold a drag over a folder, a tile or a path segment to open it in the same pane.",
    ),
    (
        Toggle::CheckUpdates,
        "settings-updates",
        "Check for updates",
        "Look for a newer Oryn release on GitHub when the app starts.",
    ),
];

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
        cx.notify();
    }

    fn scroll_settings(&mut self, step: Step, cx: &mut Context<Self>) {
        self.settings_scroll.step(step);
        cx.notify();
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = None;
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

    #[cfg(test)]
    pub(crate) fn focused_theme_button(&self, window: &Window) -> Option<usize> {
        self.theme_focus.iter().position(|f| f.is_focused(window))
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

    pub(super) fn render_settings(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let focus = self.settings_open.as_ref()?;
        let scroll: Scroll = self.settings_scroll.clone();
        let current = cx.try_global::<OrynTheme>().map(|t| t.tray).unwrap_or(0) % TRAYS.len();
        let section = |label: &'static str| {
            div()
                .mt(px(16.0))
                .mb(px(8.0))
                .text_size(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text_muted)
                .child(label.to_uppercase())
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
            div()
                .id(("theme", ix))
                .debug_selector(move || format!("theme-{}", label.to_lowercase()))
                .track_focus(&self.theme_focus[ix])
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
        let swatches = TRAYS.iter().enumerate().map(|(ix, tray)| {
            let on = ix == current;
            let c = hex(tray.accent);
            div()
                .id(("tray", ix))
                .debug_selector(move || format!("tray-{ix}"))
                .role(Role::RadioButton)
                .aria_label(tray.name)
                .aria_selected(on)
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
            .role(Role::RadioGroup)
            .aria_label("How long to hold a drag over a folder before it opens")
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
        let mut toggles = TOGGLES
            .iter()
            .enumerate()
            .map(|(ix, (t, sel, label, hint))| {
                let t = *t;
                let on = self.toggle_value(t);
                div()
                    .id(("toggle", ix))
                    .debug_selector(|| (*sel).into())
                    .role(Role::Switch)
                    .aria_label(*label)
                    .aria_toggled(if on { Toggled::True } else { Toggled::False })
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .py(px(8.0))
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
                                    .child(*label),
                            )
                            .child(
                                div()
                                    .debug_selector(|| format!("{sel}-hint"))
                                    .text_size(px(11.5))
                                    .text_color(p.text_muted)
                                    .child(*hint),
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
            })
            .map(IntoElement::into_any_element)
            .collect::<Vec<AnyElement>>();
        let spring_at = TOGGLES
            .iter()
            .position(|(t, ..)| matches!(t, Toggle::Spring))
            .expect("the spring toggle is listed")
            + 1;
        toggles.insert(spring_at, group.into_any_element());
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
        Some(
            div()
                .id("settings-overlay")
                .key_context("Dialog SettingsDialog")
                .track_focus(focus)
                .on_action(cx.listener(|this, _: &CancelPrompt, w, cx| this.close_settings(w, cx)))
                .on_action(cx.listener(|this, _: &MoveUp, _, cx| this.scroll_settings(Step::Line(-1.0), cx)))
                .on_action(cx.listener(|this, _: &MoveDown, _, cx| this.scroll_settings(Step::Line(1.0), cx)))
                .on_action(cx.listener(|this, _: &PageUp, _, cx| this.scroll_settings(Step::Page(-1.0), cx)))
                .on_action(cx.listener(|this, _: &PageDown, _, cx| this.scroll_settings(Step::Page(1.0), cx)))
                .on_action(cx.listener(|this, _: &MoveHome, _, cx| this.scroll_settings(Step::Start, cx)))
                .on_action(cx.listener(|this, _: &MoveEnd, _, cx| this.scroll_settings(Step::End, cx)))
                .occlude()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(black_alpha(0.55))
                .on_click(cx.listener(|this, _, w, cx| this.close_settings(w, cx)))
                .child(
                    div()
                        .id("settings")
                        .role(Role::Dialog)
                        .aria_label("Settings")
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .w(px(500.0))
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
                        .child(section("Theme").mt(px(0.0)))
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
                        .child(section("Accent"))
                        .child(
                            div()
                                .debug_selector(|| "settings-accent".into())
                                .flex()
                                .justify_between()
                                .children(swatches),
                        )
                        .child(section("View"))
                        .child(
                            div()
                                .flex()
                                .p(px(2.0))
                                .gap(px(2.0))
                                .rounded(px(8.0))
                                .bg(p.ink(0.06))
                                .children(views),
                        )
                        .child(section("Interface scale"))
                        .child(
                            div()
                                .flex()
                                .p(px(2.0))
                                .gap(px(2.0))
                                .rounded(px(8.0))
                                .bg(p.ink(0.06))
                                .children(scales),
                        )
                        .child(section("Folders on top"))
                        .child(
                            div()
                                .flex()
                                .p(px(2.0))
                                .gap(px(2.0))
                                .rounded(px(8.0))
                                .bg(p.ink(0.06))
                                .children(folder_modes),
                        )
                        .child(
                            div()
                                .mt(px(6.0))
                                .text_size(px(11.5))
                                .text_color(p.text_muted)
                                .child(
                                    "Keep folders above files when sorting. \"Except by date\" mixes them when sorting by date modified.",
                                ),
                        )
                        .child(section("Behaviour"))
                        .children(toggles)
                        .child(editor_row),
                                )
                                .child(Scrollbar::new("settings-scrollbar", &scroll)),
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
