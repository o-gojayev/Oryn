use super::*;
use crate::actions::{DeleteItems, OpenPalette, OpenSettings, ShowHome, sec};

const SWAP: &str = "keys-oryn::SwapPanes";

fn press(cx: &mut TestAppContext, window: AnyWindowHandle, keys: &str) {
    VisualTestContext::from_window(window, cx).simulate_keystrokes(keys);
    cx.run_until_parked();
}

fn search(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) {
    click(cx, window, "settings-search");
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_input(text);
    v.run_until_parked();
}

fn record(cx: &mut TestAppContext, window: AnyWindowHandle, keys: &str) {
    send(cx, window, OpenSettings);
    search(cx, window, "Swap Panes");
    click(cx, window, SWAP);
    press(cx, window, keys);
}

fn keymap() -> String {
    std::fs::read_to_string(data_dir().join("keymap.json")).unwrap_or_default()
}

fn left(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> PathBuf {
    pane_path(cx, ws, 0)
}

fn palette_keys(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
) -> String {
    send(cx, window, OpenPalette);
    let input = cx.update(|cx| ws.read(cx).palette_input()).unwrap();
    cx.update_window(window, |_, w, cx| {
        input.update(cx, |s, cx| s.set_value("Swap Panes", w, cx))
    })
    .unwrap();
    let keys = cx.update(|cx| ws.read(cx).palette_keys(cx));
    press(cx, window, "escape");
    keys.into_iter()
        .find(|(label, _)| label == "Swap Panes")
        .unwrap()
        .1
}

fn more_menu_keys(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
) -> String {
    click(cx, window, "tool-more");
    let keys = cx.update(|cx| ws.read(cx).menu_item_keys(cx));
    press(cx, window, "escape");
    keys.into_iter()
        .find(|(label, _)| label == "Swap Panes")
        .unwrap()
        .1
}

#[gpui_kit::test]
fn a_rebound_command_runs_from_its_new_keys_and_its_old_keys_do_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    record(cx, window, "f12");
    assert!(keymap().contains("\"f12\""));
    press(cx, window, "escape");
    assert!(overlays(cx, &ws).is_empty());
    assert_eq!(palette_keys(cx, window, &ws), "F12");
    assert_eq!(more_menu_keys(cx, window, &ws), "F12");
    press(cx, window, "f12");
    assert_eq!(left(cx, &ws), b);
    press(cx, window, sec("u"));
    assert_eq!(left(cx, &ws), b);
    press(cx, window, "f12");
    assert_eq!(left(cx, &ws), a);
}

#[gpui_kit::test]
fn a_rebound_command_keeps_its_new_keys_after_a_restart(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    record(cx, window, "f12");
    std::fs::write(
        data_dir().join("keymap.json"),
        keymap().replacen(
            '{',
            "{\"oryn::NoSuchCommand\": [\"f10\"], \"oryn::ShowHome\": [\"f11\"], \"oryn::DeleteItems\": [\"shift-f12\"],",
            1,
        ),
    )
    .unwrap();
    let (window, ws) = open(cx, &a, &b);
    press(cx, window, sec("u"));
    assert_eq!(left(cx, &ws), a);
    press(cx, window, "f12");
    assert_eq!(left(cx, &ws), b);
    let bound = cx.update(|cx| {
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        [
            keymap.bindings_for_action(&ShowHome).count(),
            keymap.bindings_for_action(&DeleteItems).count(),
        ]
    });
    assert_eq!(bound, [1, 1]);
}

#[gpui_kit::test]
fn a_broken_keymap_file_is_set_aside_and_the_default_keys_work(cx: &mut TestAppContext) {
    let _serial = serial();
    std::fs::write(data_dir().join("keymap.json"), "{ not json").unwrap();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    assert!(data_dir().join("keymap.json.bad").exists());
    assert!(!data_dir().join("keymap.json").exists());
    press(cx, window, sec("u"));
    assert_eq!(left(cx, &ws), b);
}

#[gpui_kit::test]
fn keys_that_another_command_uses_ask_before_they_move(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    record(cx, window, sec("r"));
    assert_eq!(dialog_kind_of(cx, &ws), Some("key-clash"));
    let text = cx.update(|cx| ws.read(cx).dialog_subtitle());
    assert!(text.contains("\u{201c}Refresh\u{201d}"), "{text}");
    assert!(text.contains("\u{201c}Swap Panes\u{201d}"), "{text}");
    click(cx, window, "dialog-Cancel");
    assert_eq!(overlays(cx, &ws), ["settings"]);
    assert_eq!(keymap(), "");
    click(cx, window, SWAP);
    press(cx, window, sec("r"));
    click(cx, window, "dialog-Replace");
    assert_eq!(overlays(cx, &ws), ["settings"]);
    let saved = keymap();
    assert!(saved.contains("\"oryn::RefreshPanes\": []"), "{saved}");
    assert!(saved.contains(&format!("\"{}\"", sec("r"))), "{saved}");
    press(cx, window, "escape");
    press(cx, window, sec("r"));
    assert_eq!(left(cx, &ws), b);
}

#[gpui_kit::test]
fn escape_while_waiting_for_keys_leaves_the_shortcut_as_it_was(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    record(cx, window, "escape");
    assert_eq!(overlays(cx, &ws), ["settings"]);
    assert_eq!(keymap(), "");
}

#[gpui_kit::test]
fn reset_puts_one_command_or_every_command_back_on_its_default_keys(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    record(cx, window, "f12");
    click(cx, window, "keys-reset-oryn::SwapPanes");
    assert_eq!(keymap().trim(), "{}");
    press(cx, window, "escape");
    press(cx, window, "f12");
    assert_eq!(left(cx, &ws), a);
    press(cx, window, sec("u"));
    assert_eq!(left(cx, &ws), b);

    record(cx, window, "f12");
    press(cx, window, "escape");
    send(cx, window, OpenSettings);
    search(cx, window, "shortcut");
    click(cx, window, "keys-reset-all");
    assert_eq!(keymap().trim(), "{}");
    press(cx, window, "escape");
    press(cx, window, sec("u"));
    assert_eq!(left(cx, &ws), a);
}

#[test]
fn every_command_in_the_keyboard_list_has_its_own_name() {
    let names: std::collections::HashSet<&str> = crate::workspace::palette::COMMANDS
        .iter()
        .map(|c| (c.3)().name())
        .collect();
    assert_eq!(names.len(), crate::workspace::palette::COMMANDS.len());
}

#[gpui_kit::test]
fn the_keyboard_section_shows_each_command_with_its_keys(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    send(cx, window, OpenSettings);
    click(cx, window, "section-keyboard");
    bounds_of(cx, window, "keys-reset-all");
    bounds_of(cx, window, "keys-oryn::OpenEntry");
}
