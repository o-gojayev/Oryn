use gpui_kit::{Action, App, Global, KeyBinding, Keystroke};
use oryn_core::keymap::{self, Shortcuts};

use crate::actions::RunCommand;

const RUN: &str = "run:";

pub(crate) struct Keys {
    base: Vec<KeyBinding>,
    defaults: Vec<KeyBinding>,
    custom: Shortcuts,
}

impl Global for Keys {}

pub(crate) fn install(cx: &mut App) {
    let base = cx.key_bindings().borrow().bindings().cloned().collect();
    cx.set_global(Keys {
        base,
        defaults: Vec::new(),
        custom: keymap::load(),
    });
    apply(cx);
    cx.on_keyboard_layout_change(apply).detach();
}

fn apply(cx: &mut App) {
    cx.clear_key_bindings();
    crate::actions::bind_keys(cx);
    let defaults: Vec<KeyBinding> = cx.key_bindings().borrow().bindings().cloned().collect();
    let keys = cx.global::<Keys>();
    let custom = keys.custom.clone();
    let mut bindings = keys.base.clone();
    bindings.extend(
        defaults
            .iter()
            .filter(|b| !custom.contains_key(b.action().name()))
            .cloned(),
    );
    for (name, strokes) in &custom {
        let built = match user_command(name) {
            Some(command) => Ok(RunCommand(command.into()).boxed_clone()),
            None => cx.build_action(name, None),
        };
        let Ok(action) = built else {
            continue;
        };
        let mut contexts = Vec::new();
        for b in defaults.iter().filter(|b| b.action().name() == name) {
            if !contexts.contains(&b.predicate()) {
                contexts.push(b.predicate());
            }
        }
        if contexts.is_empty() {
            contexts.push(None);
        }
        for stroke in strokes {
            for context in &contexts {
                bindings.extend(
                    KeyBinding::load(
                        stroke,
                        action.boxed_clone(),
                        context.clone(),
                        false,
                        None,
                        cx,
                    )
                    .ok(),
                );
            }
        }
    }
    cx.clear_key_bindings();
    cx.bind_keys(bindings);
    cx.global_mut::<Keys>().defaults = defaults;
}

pub(crate) fn change(cx: &mut App, edit: impl FnOnce(&mut Shortcuts)) {
    edit(&mut cx.global_mut::<Keys>().custom);
    keymap::save(&cx.global::<Keys>().custom);
    apply(cx);
}

pub(crate) fn run_key(name: &str) -> String {
    format!("{RUN}{name}")
}

pub(crate) fn user_command(key: &str) -> Option<&str> {
    key.strip_prefix(RUN)
}

pub(crate) fn stroke(k: &Keystroke) -> String {
    let m = k.modifiers;
    [
        (m.control, "ctrl-"),
        (m.alt, "alt-"),
        (m.platform, "cmd-"),
        (m.shift, "shift-"),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .map(|(_, text)| *text)
    .chain([k.key.as_str()])
    .collect()
}

pub(crate) fn strokes(name: &str, cx: &App) -> Vec<String> {
    let keys = cx.global::<Keys>();
    if let Some(custom) = keys.custom.get(name) {
        return custom.clone();
    }
    keys.defaults
        .iter()
        .filter(|b| b.action().name() == name)
        .map(|b| {
            b.keystrokes()
                .iter()
                .map(|k| stroke(k.inner()))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

pub(crate) fn is_custom(name: &str, cx: &App) -> bool {
    cx.global::<Keys>().custom.contains_key(name)
}

pub(crate) fn hint(name: &str, default: String, cx: &App) -> String {
    match cx.try_global::<Keys>().and_then(|k| k.custom.get(name)) {
        Some(strokes) => strokes
            .first()
            .map(|s| keymap::pretty(s))
            .unwrap_or_default(),
        None => default,
    }
}
