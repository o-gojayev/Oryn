use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::actions::{UserKeymap, clash_of, keys_of, same_keys, show_keys};
use crate::scale::px;
use crate::theme::{Palette, white_alpha};

use super::Workspace;
use super::palette::COMMANDS;

struct Recording {
    label: &'static str,
    _capture: Subscription,
}

struct Clash {
    label: &'static str,
    other: &'static str,
    chord: String,
}

pub(super) struct Keyboard {
    search: Entity<InputState>,
    recording: Option<Recording>,
    clash: Option<Clash>,
}

impl Keyboard {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search commands or keys"));
        cx.subscribe_in(&search, window, |_, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        Self {
            search,
            recording: None,
            clash: None,
        }
    }

    pub(super) fn cancel(&mut self) {
        self.recording = None;
        self.clash = None;
    }
}

impl Workspace {
    fn start_recording(
        &mut self,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.keyboard.clash = None;
        if let Some(focus) = &self.settings_open {
            window.focus(focus, cx);
        }
        let this = cx.weak_entity();
        let capture = cx.intercept_keystrokes(move |event, _, cx| {
            cx.stop_propagation();
            this.update(cx, |ws, cx| ws.capture_key(label, &event.keystroke, cx))
                .ok();
        });
        self.keyboard.recording = Some(Recording {
            label,
            _capture: capture,
        });
        cx.notify();
    }

    fn capture_key(&mut self, label: &'static str, stroke: &Keystroke, cx: &mut Context<Self>) {
        if stroke.is_modifier_key() {
            return;
        }
        self.keyboard.recording = None;
        let os = cx.platform_info().os;
        if stroke.key == "escape" && !stroke.modifiers.modified() {
            cx.notify();
            return;
        }
        let chord = stroke.unparse(os);
        let keymap = &cx.global::<UserKeymap>().0;
        match clash_of(label, &chord, keymap, os) {
            Some(other) => {
                self.keyboard.clash = Some(Clash {
                    label,
                    other,
                    chord,
                });
                cx.notify();
            }
            None => self.edit_keymap(cx, |keymap| keymap.set(label, vec![chord])),
        }
    }

    fn replace_clash(&mut self, cx: &mut Context<Self>) {
        if let Some(Clash {
            label,
            other,
            chord,
        }) = self.keyboard.clash.take()
        {
            let os = cx.platform_info().os;
            self.edit_keymap(cx, |keymap| {
                let rest = keys_of(other, keymap)
                    .into_iter()
                    .filter(|k| !same_keys(k, &chord, os))
                    .collect();
                keymap.set(other, rest);
                keymap.set(label, vec![chord]);
            });
        }
    }

    fn edit_keymap(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut oryn_core::keymap::Keymap),
    ) {
        cx.update_global(|user: &mut UserKeymap, cx| {
            change(&mut user.0);
            user.0.save();
            crate::actions::apply_keymap(cx, &user.0);
        });
        cx.notify();
    }

    #[cfg(test)]
    pub fn keys_recording(&self) -> Option<&'static str> {
        self.keyboard.recording.as_ref().map(|r| r.label)
    }

    #[cfg(test)]
    pub fn keys_clash(&self) -> Option<(&'static str, &'static str)> {
        self.keyboard.clash.as_ref().map(|c| (c.label, c.other))
    }

    #[cfg(test)]
    pub fn keys_search(&self) -> Entity<InputState> {
        self.keyboard.search.clone()
    }

    pub(super) fn set_page(&mut self, page: super::settings_view::Page, cx: &mut Context<Self>) {
        self.keyboard.cancel();
        self.settings_page = page;
        cx.notify();
    }

    pub(super) fn render_keyboard(&self, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let keymap = &cx.global::<UserKeymap>().0;
        let os = cx.platform_info().os;
        let query = self.keyboard.search.read(cx).value().to_lowercase();
        let recording = self.keyboard.recording.as_ref().map(|r| r.label);
        let rows =
            COMMANDS
                .iter()
                .enumerate()
                .map(|(ix, c)| {
                    let keys = keys_of(c.1, keymap);
                    let shown = keys
                        .iter()
                        .map(|k| show_keys(k, os))
                        .collect::<Vec<_>>()
                        .join(" / ");
                    (ix, c.1, shown)
                })
                .filter(|(_, label, shown)| {
                    label.to_lowercase().contains(&query) || shown.to_lowercase().contains(&query)
                })
                .map(|(ix, label, shown)| {
                    let text = if recording == Some(label) {
                        "Press keys\u{2026}"
                    } else if shown.is_empty() {
                        "None"
                    } else {
                        &shown
                    };
                    div()
                        .id(("keys-row", ix))
                        .debug_selector(|| format!("keys-row-{label}"))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .py(px(4.0))
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .text_size(px(13.0))
                                .text_color(p.text_strong)
                                .child(label),
                        )
                        .child(
                            div()
                                .id(("keys-bind", ix))
                                .debug_selector(|| format!("keys-bind-{label}"))
                                .role(Role::Button)
                                .aria_label(format!("Shortcut for {label}"))
                                .min_w(px(110.0))
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(6.0))
                                .bg(white_alpha(if recording == Some(label) {
                                    0.18
                                } else {
                                    0.08
                                }))
                                .text_size(px(12.0))
                                .text_color(if shown.is_empty() {
                                    p.text_muted
                                } else {
                                    p.text
                                })
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.start_recording(label, w, cx)
                                }))
                                .child(text.to_string()),
                        )
                        .child(div().w(px(48.0)).when(keymap.get(label).is_some(), |d| {
                            d.child(
                                div()
                                    .id(("keys-reset", ix))
                                    .debug_selector(|| format!("keys-reset-{label}"))
                                    .role(Role::Button)
                                    .aria_label(format!("Reset {label}"))
                                    .text_size(px(12.0))
                                    .text_color(p.accent)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.edit_keymap(cx, |keymap| keymap.reset(label))
                                    }))
                                    .child("Reset"),
                            )
                        }))
                });
        let clash = self.keyboard.clash.as_ref().map(|c| {
            div()
                .id("keys-clash")
                .debug_selector(|| "keys-clash".into())
                .flex()
                .flex_col()
                .gap(px(8.0))
                .p(px(10.0))
                .mb(px(8.0))
                .rounded(px(8.0))
                .bg(white_alpha(0.08))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(p.text_strong)
                        .child(format!(
                            "{} is already used by {}.",
                            show_keys(&c.chord, os),
                            c.other
                        )),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(
                            div()
                                .id("keys-clash-replace")
                                .debug_selector(|| "keys-clash-replace".into())
                                .role(Role::Button)
                                .aria_label("Replace")
                                .px(px(12.0))
                                .py(px(4.0))
                                .rounded(px(6.0))
                                .bg(p.accent)
                                .text_size(px(12.5))
                                .text_color(p.on_accent)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| this.replace_clash(cx)))
                                .child("Replace"),
                        )
                        .child(
                            div()
                                .id("keys-clash-cancel")
                                .debug_selector(|| "keys-clash-cancel".into())
                                .role(Role::Button)
                                .aria_label("Cancel")
                                .px(px(12.0))
                                .py(px(4.0))
                                .rounded(px(6.0))
                                .bg(white_alpha(0.1))
                                .text_size(px(12.5))
                                .text_color(p.text)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.keyboard.clash = None;
                                    cx.notify();
                                }))
                                .child("Cancel"),
                        ),
                )
        });
        div()
            .flex()
            .flex_col()
            .mt(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .mb(px(8.0))
                    .child(
                        div()
                            .id("keys-search")
                            .debug_selector(|| "keys-search".into())
                            .flex_1()
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .bg(white_alpha(0.06))
                            .child(
                                Input::new(&self.keyboard.search)
                                    .appearance(false)
                                    .text_size(px(12.5))
                                    .text_color(p.text),
                            ),
                    )
                    .child(
                        div()
                            .id("keys-reset-all")
                            .debug_selector(|| "keys-reset-all".into())
                            .role(Role::Button)
                            .aria_label("Reset all")
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded(px(6.0))
                            .bg(white_alpha(0.08))
                            .text_size(px(12.5))
                            .text_color(p.text)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.edit_keymap(cx, |keymap| keymap.reset_all())
                            }))
                            .child("Reset all"),
                    ),
            )
            .children(clash)
            .children(rows)
            .into_any_element()
    }
}
