use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::Workspace;
use super::super::dialog::Dialog;
use super::super::palette::COMMANDS;
use super::super::user_commands::{RUN_ICON, run_label};
use super::Control;
use crate::icons::icon;
use crate::keys;
use crate::scale::px;
use crate::theme::Palette;
use oryn_core::keymap::pretty;
use oryn_core::settings_sections::Section;

const WORDS: &str = "Keyboard shortcut keys";

impl Workspace {
    pub(super) fn listen_for_keys(&mut self, cx: &mut Context<Self>) {
        let ws = cx.entity().downgrade();
        self.key_intercept = Some(cx.intercept_keystrokes(move |ev, window, cx| {
            let _ = ws.update(cx, |ws, cx| ws.record_key(&ev.keystroke, window, cx));
        }));
    }

    fn shortcut_targets(&self) -> Vec<(&'static str, String, String)> {
        let user = self.commands.list.iter().map(|c| {
            let key = keys::run_key(&c.name);
            (RUN_ICON, run_label(&c.name), key)
        });
        COMMANDS
            .iter()
            .map(|&(icon, label, _, make)| (icon, label.to_string(), make().name().to_string()))
            .chain(user)
            .collect()
    }

    fn record_key(&mut self, k: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.key_recording.take() else {
            return;
        };
        cx.stop_propagation();
        cx.notify();
        if k.key == "escape" {
            return;
        }
        let stroke = keys::stroke(k);
        let other = self
            .shortcut_targets()
            .into_iter()
            .map(|(_, _, other)| other)
            .find(|other| *other != key && keys::strokes(other, cx).contains(&stroke));
        match other {
            Some(other) => self.open_dialog(
                Dialog::KeyClash {
                    command: key,
                    other,
                    stroke,
                },
                "",
                window,
                cx,
            ),
            None => keys::change(cx, |s| {
                s.insert(key, vec![stroke]);
            }),
        }
    }

    pub(in crate::workspace) fn replace_key(
        &mut self,
        command: String,
        other: String,
        stroke: String,
        cx: &mut Context<Self>,
    ) {
        let mut rest = keys::strokes(&other, cx);
        rest.retain(|s| *s != stroke);
        keys::change(cx, |s| {
            s.insert(other, rest);
            s.insert(command, vec![stroke]);
        });
    }
}

pub(super) fn button(
    p: &Palette,
    id: impl Into<ElementId>,
    sel: String,
    label: String,
) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || sel)
        .role(Role::Button)
        .aria_label(label.clone())
        .tab_stop(true)
        .flex_none()
        .px(px(9.0))
        .py(px(3.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(p.ink(0.12))
        .bg(p.ink(0.05))
        .text_size(px(12.0))
        .text_color(p.text)
        .cursor_pointer()
        .hover(|s| s.bg(p.ink(0.1)))
        .child(label)
}

pub(super) fn shortcut_controls(
    ws: &Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Vec<Control> {
    let reset_all = div()
        .flex()
        .items_center()
        .gap(px(12.0))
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
                        .child("Reset all shortcuts"),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.text_muted)
                        .child("Put every command back on its own keys."),
                ),
        )
        .child(
            button(
                p,
                "keys-reset-all",
                "keys-reset-all".into(),
                "Reset All".into(),
            )
            .on_click(cx.listener(|_, _, _, cx| keys::change(cx, |s| s.clear()))),
        )
        .into_any_element();
    let mut controls = vec![Control {
        section: Section::Keyboard,
        title: "Reset all shortcuts".into(),
        words: WORDS,
        el: reset_all,
    }];
    for (ix, (name, label, action)) in ws.shortcut_targets().into_iter().enumerate() {
        let strokes = keys::strokes(&action, cx);
        let text = if ws.key_recording.as_ref() == Some(&action) {
            "Press keys\u{2026}".to_string()
        } else if strokes.is_empty() {
            "None".to_string()
        } else {
            strokes
                .iter()
                .map(|s| pretty(s))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let el = div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(icon(name, 14.0, p.text_muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(13.0))
                    .text_color(p.text_strong)
                    .child(label.clone()),
            )
            .when(keys::is_custom(&action, cx), |d| {
                let reset = action.clone();
                d.child(
                    button(
                        p,
                        ("keys-reset", ix),
                        format!("keys-reset-{action}"),
                        "Reset".into(),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        keys::change(cx, |s| {
                            s.remove(&reset);
                        })
                    })),
                )
            })
            .child(
                button(p, ("keys", ix), format!("keys-{action}"), text).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.key_recording = Some(action.clone());
                        cx.notify();
                    },
                )),
            )
            .into_any_element();
        controls.push(Control {
            section: Section::Keyboard,
            title: label.into(),
            words: WORDS,
            el,
        });
    }
    controls
}
