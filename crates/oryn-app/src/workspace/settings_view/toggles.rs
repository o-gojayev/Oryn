use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::Workspace;
use super::{Control, Toggle};
use crate::actions::*;
use crate::scale::px;
use crate::theme::{Palette, hex};
use oryn_core::settings_sections::Section;

pub(super) fn toggle_control(
    ws: &Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
    entry: (Toggle, Section, &'static str, &'static str, &'static str),
) -> Control {
    let (t, sec, sel, label, hint) = entry;
    let on = ws.toggle_value(t);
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
                .when(!on, |d| d.bg(p.off_track()))
                .child(div().size(px(16.0)).rounded_full().bg(hex(0xffffff))),
        )
        .into_any_element();
    Control {
        section: sec,
        title: label.into(),
        words: hint,
        el,
    }
}

pub(super) fn editor_control(ws: &Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Control {
    let editor = if ws.settings.editor.trim().is_empty() {
        "System text editor".to_string()
    } else {
        ws.settings.editor.clone()
    };
    let el = div()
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
        )
        .into_any_element();
    Control {
        section: Section::Editor,
        title: "Editor".into(),
        words: "Program used to open a file with F4",
        el,
    }
}
