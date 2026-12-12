use super::*;
use crate::actions::{add_layout_keys, typed_key};
use gpui_kit::{DummyKeyboardMapper, KeyContext};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

type Layout = &'static [(&'static str, &'static str)];

type Bound = Rc<RefCell<HashSet<String>>>;

const UKRAINIAN: Layout = &[(",", "б"), ("`", "'")];
const RUSSIAN: Layout = &[(",", "б"), ("`", "ё"), ("\\", "\\")];
const DVORAK: Layout = &[(",", "w"), ("-", "["), ("=", "]"), ("\\", "\\")];
const CROSSED: Layout = &[(",", "-"), ("-", ",")];
const SHIFTED: Layout = &[(",", "b")];

fn add(cx: &mut TestAppContext, layout: Layout, bound: &Bound, on: bool) {
    let typed = |stroke: &'static str| {
        let key = stroke.split_once('-').unwrap().1;
        let key = key.strip_prefix("alt-").unwrap_or(key);
        layout
            .iter()
            .find(|(us, _)| *us == key)
            .map_or(key, |(_, typed)| typed)
            .to_string()
    };
    cx.update(|cx| add_layout_keys(cx, &typed, bound, on));
}

fn press(cx: &mut TestAppContext, window: AnyWindowHandle, keystrokes: &str) {
    VisualTestContext::from_window(window, cx).simulate_keystrokes(keystrokes);
    cx.run_until_parked();
}

fn has_key(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    action: impl Action,
    key: &str,
) -> bool {
    cx.update_window(window, |_, window, _| {
        window
            .bindings_for_action_in_context(&action, KeyContext::parse("FilePane").unwrap())
            .iter()
            .any(|b| b.keystrokes().iter().any(|k| k.inner().key == key))
    })
    .unwrap()
}

#[gpui_kit::test]
fn the_comma_key_opens_settings_in_a_cyrillic_layout(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    add(cx, UKRAINIAN, &Bound::default(), true);
    press(cx, window, crate::actions::sec("б"));
    assert_eq!(overlays(cx, &ws), ["settings"]);
}

#[gpui_kit::test]
fn the_backtick_key_toggles_the_terminal_in_a_cyrillic_layout(cx: &mut TestAppContext) {
    let _serial = serial();
    cx.executor().allow_parking();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    add(cx, RUSSIAN, &Bound::default(), true);
    press(cx, window, "ctrl-ё");
    assert_eq!(overlays(cx, &ws), ["terminal"]);
}

#[gpui_kit::test]
fn the_zoom_and_pane_keys_follow_the_place_of_the_key(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    add(cx, DVORAK, &Bound::default(), true);
    assert!(has_key(cx, window, crate::actions::ZoomIn, "]"));
    assert!(has_key(cx, window, crate::actions::ZoomOut, "["));
    assert!(has_key(cx, window, crate::actions::ZoomIn, "="));
    assert!(has_key(cx, window, crate::actions::ScaleUp, "]"));
    assert!(has_key(cx, window, crate::actions::ScaleDown, "["));
    assert!(has_key(cx, window, crate::actions::ScaleUp, "="));
    assert!(has_key(cx, window, crate::actions::TogglePanes, "\\"));
}

#[gpui_kit::test]
fn the_shortcuts_of_the_us_layout_keep_working(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    add(cx, UKRAINIAN, &Bound::default(), true);
    press(cx, window, crate::actions::sec(","));
    assert_eq!(overlays(cx, &ws), ["settings"]);
}

#[gpui_kit::test]
fn switching_the_layout_adds_the_keys_of_the_new_one_and_keeps_the_old(cx: &mut TestAppContext) {
    let _serial = serial();
    cx.executor().allow_parking();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let seen = Bound::default();
    add(cx, UKRAINIAN, &seen, true);
    add(cx, RUSSIAN, &seen, true);
    add(cx, UKRAINIAN, &seen, true);
    assert_eq!(seen.borrow().len(), 3);
    press(cx, window, "ctrl-'");
    assert_eq!(overlays(cx, &ws), ["terminal"]);
    press(cx, window, "ctrl-ё");
    assert!(overlays(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn a_letter_on_a_punctuation_key_does_not_take_the_letter_shortcut(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let seen = Bound::default();
    add(cx, SHIFTED, &seen, true);
    assert!(seen.borrow().is_empty());
    press(cx, window, crate::actions::sec("b"));
    assert!(overlays(cx, &ws).is_empty());
    assert!(!has_key(cx, window, crate::actions::OpenSettings, "b"));
}

#[gpui_kit::test]
fn swapped_punctuation_keys_do_not_steal_each_others_shortcuts(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let seen = Bound::default();
    add(cx, CROSSED, &seen, true);
    assert!(seen.borrow().is_empty());
    press(cx, window, crate::actions::sec(","));
    assert_eq!(overlays(cx, &ws), ["settings"]);
}

#[gpui_kit::test]
fn nothing_is_bound_when_the_system_does_not_need_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let seen = Bound::default();
    add(cx, UKRAINIAN, &seen, false);
    assert!(seen.borrow().is_empty());
    press(cx, window, crate::actions::sec("б"));
    assert!(overlays(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn a_bare_character_key_is_not_taken_from_text_fields(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    add(cx, UKRAINIAN, &Bound::default(), true);
    press(cx, window, "б");
    assert!(overlays(cx, &ws).is_empty());
}

#[test]
fn a_mapper_that_changes_nothing_types_the_same_key() {
    assert_eq!(typed_key(&DummyKeyboardMapper, "ctrl-`"), "`");
    assert_eq!(typed_key(&DummyKeyboardMapper, "ctrl--"), "-");
}
