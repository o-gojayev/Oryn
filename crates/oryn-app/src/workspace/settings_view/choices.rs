use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::Workspace;
use super::{Control, DELAY_TITLE};
use crate::actions::*;
use crate::pane::ViewMode;
use crate::scale::px;
use crate::theme::{OrynTheme, Palette, TRAYS, hex, with_alpha};
use oryn_core::settings::{RowHeight, ThemeChoice, UI_SCALES};
use oryn_core::settings_sections::Section;
use oryn_core::spring::Delay;
use oryn_core::ui::arrange::FoldersOnTop;

fn section_label(p: &Palette, label: &'static str, hint: &'static str) -> Div {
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
}

fn choice_button(
    p: &Palette,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(id)
        .role(Role::RadioButton)
        .aria_label(label.clone())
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
        .child(label)
}

pub(super) fn theme_control(ws: &Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Control {
    let theme_choice = ws.settings.theme;
    let modes = [
        (ThemeChoice::Light, "Light"),
        (ThemeChoice::Dark, "Dark"),
        (ThemeChoice::System, "System"),
    ]
    .into_iter()
    .enumerate()
    .map(|(ix, (choice, label))| {
        let on = theme_choice == choice;
        let handle = ws.theme_focus[ix].clone().tab_stop(on);
        choice_button(p, ("theme", ix), label, on)
            .debug_selector(move || format!("theme-{}", label.to_lowercase()))
            .track_focus(&handle)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, w, cx| {
                w.focus(&this.theme_focus[ix], cx);
                this.pick_theme(choice, cx)
            }))
    });
    Control {
        section: Section::Look,
        title: "Theme".into(),
        words: "Light Dark System colour theme follows the computer",
        el: div()
            .flex()
            .flex_col()
            .child(section_label(
                p,
                "Theme",
                "Light, dark, or follow the computer.",
            ))
            .child(
                div()
                    .id("theme-group")
                    .debug_selector(|| "theme-group".into())
                    .key_context("ThemeGroup")
                    .on_action(
                        cx.listener(|this, _: &PickThemeBefore, w, cx| this.step_theme(-1, w, cx)),
                    )
                    .on_action(
                        cx.listener(|this, _: &PickThemeAfter, w, cx| this.step_theme(1, w, cx)),
                    )
                    .role(Role::RadioGroup)
                    .aria_label("Theme")
                    .flex()
                    .p(px(2.0))
                    .gap(px(2.0))
                    .rounded(px(8.0))
                    .bg(p.ink(0.06))
                    .children(modes),
            )
            .into_any_element(),
    }
}

pub(super) fn accent_control(p: &Palette, cx: &mut Context<Workspace>) -> Control {
    let current = cx.try_global::<OrynTheme>().map(|t| t.tray).unwrap_or(0) % TRAYS.len();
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
                    .border_color(if on { p.ring() } else { with_alpha(c, 0.4) })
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
    Control {
        section: Section::Look,
        title: "Accent color".into(),
        words: "Selection, folders and buttons. Pick a colour theme tray.",
        el: div()
            .flex()
            .flex_col()
            .child(section_label(
                p,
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
    }
}

pub(super) fn row_height_control(
    ws: &Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Control {
    let row_height = ws.settings.row_height;
    let modes = [
        (RowHeight::Compact, "Compact"),
        (RowHeight::Normal, "Normal"),
        (RowHeight::Roomy, "Roomy"),
    ]
    .into_iter()
    .enumerate()
    .map(|(ix, (choice, label))| {
        let on = row_height == choice;
        let handle = ws.row_height_focus[ix].clone().tab_stop(on);
        choice_button(p, ("row-height", ix), label, on)
            .debug_selector(move || format!("row-height-{}", label.to_lowercase()))
            .track_focus(&handle)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, w, cx| {
                w.focus(&this.row_height_focus[ix], cx);
                this.pick_row_height(choice, cx)
            }))
    });
    Control {
        section: Section::Look,
        title: "Row height".into(),
        words: "How close the rows of a list are. Compact Normal Roomy",
        el: div()
            .flex()
            .flex_col()
            .child(section_label(
                p,
                "Row height",
                "How close the rows of a list are.",
            ))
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
                    .children(modes),
            )
            .into_any_element(),
    }
}

pub(super) fn view_control(ws: &Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Control {
    let modes = [
        (ViewMode::List, "List"),
        (ViewMode::Grid, "Grid"),
        (ViewMode::Columns, "Columns"),
    ]
    .into_iter()
    .map(|(mode, label)| {
        let on = ws.view == mode;
        choice_button(p, SharedString::from(format!("view-{label}")), label, on)
            .debug_selector(move || format!("view-{}", label.to_lowercase()))
            .tab_stop(true)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, w, cx| this.pick_view(mode, w, cx)))
    });
    Control {
        section: Section::Files,
        title: "View".into(),
        words: "List Grid Columns how a folder opens",
        el: div()
            .flex()
            .flex_col()
            .child(section_label(
                p,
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
                    .children(modes),
            )
            .into_any_element(),
    }
}

pub(super) fn scale_control(ws: &Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Control {
    let scales = UI_SCALES.into_iter().map(|percent| {
        let on = ws.settings.ui_scale == percent;
        choice_button(
            p,
            ("scale", usize::from(percent)),
            format!("{percent}%"),
            on,
        )
        .debug_selector(move || format!("settings-scale-{percent}"))
        .tab_stop(true)
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, w, cx| this.pick_scale(percent, w, cx)))
    });
    Control {
        section: Section::Look,
        title: "Interface scale".into(),
        words: "Zoom the whole interface from 80% to 150%",
        el: div()
            .flex()
            .flex_col()
            .child(section_label(
                p,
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
    }
}

pub(super) fn folders_control(ws: &Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Control {
    let folder_modes = [
        (FoldersOnTop::Always, "Always"),
        (FoldersOnTop::ExceptDate, "Except by date"),
        (FoldersOnTop::Never, "Never"),
    ]
    .into_iter()
    .map(|(mode, label)| {
        let on = ws.settings.folders_on_top == mode;
        choice_button(p, SharedString::from(format!("folders-{label}")), label, on)
            .debug_selector(move || format!("folders-{label}"))
            .tab_stop(true)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.set_folders_on_top(mode, cx)))
    });
    Control {
        section: Section::Files,
        title: "Folders on top".into(),
        words: "Keep folders above files when sorting. Except by date mixes them when sorting by date modified.",
        el: div()
            .flex()
            .flex_col()
            .child(section_label(
                p,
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
    }
}

pub(super) fn spring_delay_control(
    ws: &Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Control {
    let spring_on = ws.settings.spring_loading;
    let delays = Delay::ALL.into_iter().map(|delay| {
        let on = ws.settings.spring_delay == delay;
        let label = delay.label();
        choice_button(
            p,
            SharedString::from(format!("spring-delay-{label}")),
            label,
            on,
        )
        .debug_selector(move || format!("spring-delay-{label}"))
        .tab_stop(true)
        .when(spring_on, |d| {
            d.cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.set_spring(true, delay, cx)))
        })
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
    Control {
        section: Section::Files,
        title: DELAY_TITLE.into(),
        words: "Short Normal Long 0.4 0.7 1.2 seconds",
        el: group.into_any_element(),
    }
}

pub(super) const SPEED_LIMITS: [u32; 4] = [0, 10, 50, 100];

pub(super) fn speed_limit_control(
    ws: &Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Control {
    let limits = SPEED_LIMITS.into_iter().map(|limit| {
        let on = ws.settings.speed_limit == limit;
        let label = if limit == 0 {
            "Off".to_string()
        } else {
            format!("{limit} MB/s")
        };
        choice_button(p, ("speed-limit", limit as usize), label, on)
            .debug_selector(move || format!("speed-limit-{limit}"))
            .tab_stop(true)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.settings.speed_limit = limit;
                this.persist(cx);
                cx.notify();
            }))
    });
    Control {
        section: Section::CopyMove,
        title: "Speed limit".into(),
        words: "Copy and move between folders on this computer no faster than this, so other programs keep using the disk. Off 10 50 100 MB/s",
        el: div()
            .flex()
            .flex_col()
            .child(section_label(
                p,
                "Speed limit",
                "Copy and move no faster than this, so other programs can keep using the disk. Applies to jobs that start after the change.",
            ))
            .child(
                div()
                    .id("settings-speed-limit")
                    .debug_selector(|| "settings-speed-limit".into())
                    .role(Role::RadioGroup)
                    .aria_label("Speed limit")
                    .flex()
                    .p(px(2.0))
                    .gap(px(2.0))
                    .rounded(px(8.0))
                    .bg(p.ink(0.06))
                    .children(limits),
            )
            .into_any_element(),
    }
}
