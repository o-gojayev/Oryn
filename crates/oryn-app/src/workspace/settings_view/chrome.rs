use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::Workspace;
use crate::actions::*;
use crate::icons::icon;
use crate::scale::px;
use crate::scrollbar::{Scroll, Scrollbar, Step};
use crate::theme::{Palette, black_alpha};
use oryn_core::settings_sections::Section;

pub(super) fn overlay(
    ws: &Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
    focus: &FocusHandle,
    scroll: &Scroll,
    body: Vec<AnyElement>,
    searching: bool,
) -> AnyElement {
    div()
        .id("settings-overlay")
        .key_context("Dialog SettingsDialog")
        .track_focus(focus)
        .on_action(cx.listener(|this, _: &CancelPrompt, w, cx| this.close_settings(w, cx)))
        .on_action(
            cx.listener(|this, _: &MoveUp, _, cx| this.scroll_settings(Step::Line(-1.0), cx)),
        )
        .on_action(
            cx.listener(|this, _: &MoveDown, _, cx| this.scroll_settings(Step::Line(1.0), cx)),
        )
        .on_action(
            cx.listener(|this, _: &PageUp, _, cx| this.scroll_settings(Step::Page(-1.0), cx)),
        )
        .on_action(
            cx.listener(|this, _: &PageDown, _, cx| this.scroll_settings(Step::Page(1.0), cx)),
        )
        .on_action(cx.listener(|this, _: &MoveHome, _, cx| this.scroll_settings(Step::Start, cx)))
        .on_action(cx.listener(|this, _: &MoveEnd, _, cx| this.scroll_settings(Step::End, cx)))
        .on_action(
            cx.listener(|this, _: &SettingsNextFocus, w, cx| this.settings_tab(false, w, cx)),
        )
        .on_action(
            cx.listener(|this, _: &SettingsPreviousFocus, w, cx| this.settings_tab(true, w, cx)),
        )
        .occlude()
        .absolute()
        .inset_0()
        .flex()
        .items_start()
        .justify_center()
        .pt(relative(0.05))
        .bg(black_alpha(0.55))
        .on_click(cx.listener(|this, _, w, cx| this.close_settings(w, cx)))
        .child(dialog(ws, p, cx, scroll, body, searching))
        .into_any_element()
}

fn dialog(
    ws: &Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
    scroll: &Scroll,
    body: Vec<AnyElement>,
    searching: bool,
) -> Stateful<Div> {
    let heading = if searching {
        "Search results"
    } else {
        ws.settings_section.title()
    };
    let summary = (!searching).then(|| ws.settings_section.summary());
    div()
        .id("settings")
        .tab_group()
        .debug_selector(|| "settings-dialog".into())
        .role(Role::Dialog)
        .aria_label("Settings")
        .on_click(|_, _, cx| cx.stop_propagation())
        .w(px(780.0))
        .max_w(relative(0.95))
        .h(px(1120.0))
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
        .child(rule(p, "settings-rule-top"))
        .child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(sidebar(ws, p, cx, searching))
                .child(section_pane(p, heading, summary, scroll, body)),
        )
        .child(rule(p, "settings-rule-bottom"))
        .child(footer(p, cx))
}

fn rule(p: &Palette, sel: &'static str) -> Div {
    div()
        .debug_selector(move || sel.into())
        .flex_none()
        .h(px(1.0))
        .bg(p.ink(0.1))
}

fn sidebar(
    ws: &Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
    searching: bool,
) -> Stateful<Div> {
    let search_box = ws.settings_search.as_ref().map(|search| {
        div()
            .debug_selector(|| "settings-search".into())
            .flex()
            .pb(px(8.0))
            .child(crate::tools::field(search, p))
    });
    let sidebar_rows = Section::ALL.iter().enumerate().map(|(ix, &s)| {
        let on = !searching && s == ws.settings_section;
        div()
            .id(super::selector(s))
            .track_focus(&ws.settings_rows[ix])
            .debug_selector(move || super::selector(s).into())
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
    div()
        .id("settings-sidebar")
        .debug_selector(|| "settings-sidebar".into())
        .flex_none()
        .w(px(190.0))
        .min_h_0()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .pt(px(10.0))
        .pr(px(14.0))
        .mr(px(18.0))
        .border_r_1()
        .border_color(p.ink(0.08))
        .overflow_y_scroll()
        .children(search_box)
        .child(
            div()
                .key_context("SettingsSections")
                .on_action(
                    cx.listener(|this, _: &MoveSectionUp, w, cx| this.step_section(-1, w, cx)),
                )
                .on_action(
                    cx.listener(|this, _: &MoveSectionDown, w, cx| this.step_section(1, w, cx)),
                )
                .flex()
                .flex_col()
                .gap(px(2.0))
                .children(sidebar_rows),
        )
}

fn section_pane(
    p: &Palette,
    heading: &'static str,
    summary: Option<&'static str>,
    scroll: &Scroll,
    body: Vec<AnyElement>,
) -> Div {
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
                .child(Scrollbar::new("settings-scrollbar", scroll)),
        )
}

fn footer(p: &Palette, cx: &mut Context<Workspace>) -> Div {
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
                .hover(|s| s.bg(p.accent_hover).text_color(p.on_accent_hover))
                .on_click(cx.listener(|this, _, w, cx| this.close_settings(w, cx)))
                .child("Done"),
        )
}
