use super::*;
use crate::actions::{CancelPrompt, OpenContextMenu, OpenPalette, OpenSettings};

const COPY: &str = "Copy to Other Pane";
const MOVE: &str = "Move to Other Pane";

fn press(cx: &mut TestAppContext, window: AnyWindowHandle, keys: &str) {
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_keystrokes(keys);
    v.run_until_parked();
}

fn saved_keymap() -> serde_json::Value {
    let text = std::fs::read_to_string(data_dir().join("keymap.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn keyboard_page(cx: &mut TestAppContext, window: AnyWindowHandle) {
    send(cx, window, OpenSettings);
    click(cx, window, "settings-tab-keyboard");
}

fn set_search(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    text: &str,
) {
    let input = cx.update(|cx| ws.read(cx).keys_search());
    cx.update_window(window, |_, w, cx| {
        input.update(cx, |s, cx| s.set_value(text.to_string(), w, cx))
    })
    .unwrap();
    cx.run_until_parked();
}

fn done(cx: &mut TestAppContext, window: AnyWindowHandle) {
    click(cx, window, "btn-settings-done");
}

fn runs(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    keys: &str,
) -> bool {
    cursor_to(cx, ws, "notes.txt");
    press(cx, window, keys);
    let opened = dialog_kind_of(cx, ws).is_some();
    send(cx, window, CancelPrompt);
    opened
}

#[gpui_kit::test]
fn a_rebound_command_runs_from_its_new_keys_only_and_survives_a_restart(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    assert!(runs(cx, window, &ws, "f5"));
    assert!(!runs(cx, window, &ws, "alt-k"));

    keyboard_page(cx, window);
    click(cx, window, "keys-bind-Copy to Other Pane");
    assert_eq!(cx.update(|cx| ws.read(cx).keys_recording()), Some(COPY));
    press(cx, window, "alt-k");
    assert_eq!(cx.update(|cx| ws.read(cx).keys_recording()), None);
    assert_eq!(saved_keymap(), serde_json::json!({ COPY: ["alt-k"] }));
    done(cx, window);

    assert!(runs(cx, window, &ws, "alt-k"));
    assert!(!runs(cx, window, &ws, "f5"));

    let (window, ws) = open(cx, &a, &b);
    assert!(runs(cx, window, &ws, "alt-k"));
    assert!(!runs(cx, window, &ws, "f5"));
}

#[gpui_kit::test]
fn recording_ignores_a_lone_modifier_and_escape_cancels_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    keyboard_page(cx, window);

    click(cx, window, "keys-bind-Copy to Other Pane");
    press(cx, window, "shift");
    assert_eq!(cx.update(|cx| ws.read(cx).keys_recording()), Some(COPY));
    press(cx, window, "escape");
    assert_eq!(cx.update(|cx| ws.read(cx).keys_recording()), None);
    assert_eq!(overlays(cx, &ws), ["settings"]);
    assert!(!data_dir().join("keymap.json").exists());

    click(cx, window, "keys-bind-Copy to Other Pane");
    click(cx, window, "settings-tab-general");
    assert_eq!(cx.update(|cx| ws.read(cx).keys_recording()), None);
    click(cx, window, "settings-tab-keyboard");
    click(cx, window, "keys-bind-Copy to Other Pane");
    click(cx, window, "btn-settings-done");
    assert_eq!(cx.update(|cx| ws.read(cx).keys_recording()), None);
}

#[gpui_kit::test]
fn a_clash_asks_first_and_cancel_keeps_both_commands(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    keyboard_page(cx, window);
    assert!(!on_screen(cx, window, "keys-clash"));

    click(cx, window, "keys-bind-Copy to Other Pane");
    press(cx, window, "f6");
    assert!(on_screen(cx, window, "keys-clash"));
    assert_eq!(cx.update(|cx| ws.read(cx).keys_clash()), Some((COPY, MOVE)));
    assert!(!data_dir().join("keymap.json").exists());

    click(cx, window, "keys-clash-cancel");
    assert!(!on_screen(cx, window, "keys-clash"));
    assert_eq!(cx.update(|cx| ws.read(cx).keys_clash()), None);
    assert!(!data_dir().join("keymap.json").exists());
    done(cx, window);
    assert!(runs(cx, window, &ws, "f5"));
    assert!(runs(cx, window, &ws, "f6"));
}

#[gpui_kit::test]
fn replace_moves_the_keys_to_the_new_command_and_frees_the_old_one(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    keyboard_page(cx, window);

    click(cx, window, "keys-bind-Copy to Other Pane");
    press(cx, window, "f6");
    click(cx, window, "keys-clash-replace");
    assert!(!on_screen(cx, window, "keys-clash"));
    assert_eq!(
        saved_keymap(),
        serde_json::json!({ COPY: ["f6"], MOVE: [] })
    );
    done(cx, window);
    assert!(runs(cx, window, &ws, "f6"));
    assert!(!runs(cx, window, &ws, "f5"));

    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, OpenContextMenu);
    let keys = |cx: &mut TestAppContext, label: &str| cx.update(|cx| ws.read(cx).menu_keys(label));
    assert_eq!(keys(cx, COPY).as_deref(), Some("F6"));
    assert_eq!(keys(cx, MOVE).as_deref(), Some(""));
    send(cx, window, CancelPrompt);
}

#[gpui_kit::test]
fn a_command_with_several_keys_gives_up_only_the_one_that_was_taken(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    keyboard_page(cx, window);

    click(cx, window, "keys-bind-Rename");
    press(cx, window, "f8");
    click(cx, window, "keys-clash-replace");
    assert_eq!(
        saved_keymap(),
        serde_json::json!({
            "Rename": ["f8"],
            "Move to Trash": ["secondary-backspace", "delete"],
        })
    );
    done(cx, window);
    assert!(runs(cx, window, &ws, "f8"));
    assert!(!runs(cx, window, &ws, "f2"));
}

#[gpui_kit::test]
fn reset_restores_one_command_or_all_of_them(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    keyboard_page(cx, window);
    assert!(!on_screen(cx, window, "keys-reset-Copy to Other Pane"));

    click(cx, window, "keys-bind-Copy to Other Pane");
    press(cx, window, "alt-k");
    click(cx, window, "keys-bind-Rename");
    press(cx, window, "alt-j");
    assert!(on_screen(cx, window, "keys-reset-Copy to Other Pane"));
    assert!(on_screen(cx, window, "keys-reset-Rename"));

    click(cx, window, "keys-reset-Copy to Other Pane");
    assert_eq!(saved_keymap(), serde_json::json!({ "Rename": ["alt-j"] }));
    assert!(!on_screen(cx, window, "keys-reset-Copy to Other Pane"));
    done(cx, window);
    assert!(runs(cx, window, &ws, "f5"));
    assert!(!runs(cx, window, &ws, "alt-k"));
    assert!(runs(cx, window, &ws, "alt-j"));

    keyboard_page(cx, window);
    click(cx, window, "keys-reset-all");
    assert_eq!(saved_keymap(), serde_json::json!({}));
    done(cx, window);
    assert!(runs(cx, window, &ws, "f2"));
    assert!(!runs(cx, window, &ws, "alt-j"));
}

#[gpui_kit::test]
fn search_filters_by_command_name_and_by_keys(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    keyboard_page(cx, window);
    for label in ["keys-row-Rename", "keys-row-Move to Other Pane"] {
        assert!(on_screen(cx, window, label));
    }

    click(cx, window, "keys-search");
    VisualTestContext::from_window(window, cx).simulate_input("renam");
    cx.run_until_parked();
    assert!(on_screen(cx, window, "keys-row-Rename"));
    assert!(on_screen(cx, window, "keys-row-Batch Rename"));
    assert!(!on_screen(cx, window, "keys-row-Move to Other Pane"));

    set_search(cx, window, &ws, "F6");
    assert!(on_screen(cx, window, "keys-row-Move to Other Pane"));
    assert!(!on_screen(cx, window, "keys-row-Rename"));

    set_search(cx, window, &ws, "nothing like this");
    assert!(!on_screen(cx, window, "keys-row-Rename"));
    assert!(!on_screen(cx, window, "keys-row-Move to Other Pane"));
}

#[gpui_kit::test]
fn the_palette_and_the_menus_show_the_current_keys(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let menu_keys = |cx: &mut TestAppContext, label: &str| {
        cursor_to(cx, &ws, "notes.txt");
        send(cx, window, OpenContextMenu);
        let keys = cx.update(|cx| ws.read(cx).menu_keys(label));
        send(cx, window, CancelPrompt);
        keys
    };
    assert_eq!(menu_keys(cx, COPY).as_deref(), Some("F5"));
    assert_eq!(menu_keys(cx, "Duplicate").as_deref(), Some("Shift+F5"));
    assert_eq!(menu_keys(cx, "Compress to ZIP").as_deref(), Some(""));

    keyboard_page(cx, window);
    click(cx, window, "keys-bind-Copy to Other Pane");
    press(cx, window, "alt-shift-k");
    click(cx, window, "keys-bind-Move to Other Pane");
    press(cx, window, "alt-j");
    set_search(cx, window, &ws, "compress");
    click(cx, window, "keys-bind-Compress to ZIP");
    press(cx, window, "alt-z");
    set_search(cx, window, &ws, "properties");
    click(cx, window, "keys-bind-Properties");
    press(cx, window, "alt-p");
    done(cx, window);
    assert_eq!(menu_keys(cx, COPY).as_deref(), Some("Alt+Shift+K"));
    assert_eq!(menu_keys(cx, MOVE).as_deref(), Some("Alt+J"));
    assert_eq!(menu_keys(cx, "Compress to ZIP").as_deref(), Some("Alt+Z"));
    assert_eq!(menu_keys(cx, "Properties").as_deref(), Some("Alt+P"));

    send(cx, window, OpenPalette);
    let input = cx.update(|cx| ws.read(cx).palette_input()).unwrap();
    cx.update_window(window, |_, w, cx| {
        input.update(cx, |s, cx| s.set_value("to other pane".to_string(), w, cx))
    })
    .unwrap();
    assert!(on_screen(cx, window, "palette-keys-Copy to Other Pane"));
    assert!(on_screen(cx, window, "palette-keys-Move to Other Pane"));
    let shown = cx.update(|cx| crate::actions::shortcut_now(COPY, cx));
    assert_eq!(shown, "Alt+Shift+K");
}

#[gpui_kit::test]
fn a_command_without_keys_shows_nothing_in_the_palette(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(
        data_dir().join("keymap.json"),
        r#"{"Copy to Other Pane": []}"#,
    )
    .unwrap();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, OpenPalette);
    let input = cx.update(|cx| ws.read(cx).palette_input()).unwrap();
    cx.update_window(window, |_, w, cx| {
        input.update(cx, |s, cx| s.set_value("to other pane".to_string(), w, cx))
    })
    .unwrap();
    assert!(!on_screen(cx, window, "palette-keys-Copy to Other Pane"));
    assert!(on_screen(cx, window, "palette-keys-Move to Other Pane"));
    send(cx, window, CancelPrompt);
    assert!(!runs(cx, window, &ws, "f5"));

    keyboard_page(cx, window);
    set_search(cx, window, &ws, "copy to other");
    assert!(on_screen(cx, window, "keys-reset-Copy to Other Pane"));
}

#[gpui_kit::test]
fn a_broken_keymap_file_falls_back_to_the_defaults_and_is_kept_as_bad(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(data_dir().join("keymap.json"), "{ not json").unwrap();
    let (window, ws) = open(cx, &a, &b);
    assert!(runs(cx, window, &ws, "f5"));
    assert!(!data_dir().join("keymap.json").exists());
    assert_eq!(
        std::fs::read_to_string(data_dir().join("keymap.json.bad")).unwrap(),
        "{ not json"
    );
}

#[gpui_kit::test]
fn unknown_commands_and_unreadable_keys_in_the_file_are_ignored(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(
        data_dir().join("keymap.json"),
        r#"{"No such command": ["f1"], "Rename": ["a-b"], "Copy to Other Pane": ["alt-k", "g g"]}"#,
    )
    .unwrap();
    let (window, ws) = open(cx, &a, &b);
    assert!(runs(cx, window, &ws, "alt-k"));
    assert!(!runs(cx, window, &ws, "f5"));
    assert!(!runs(cx, window, &ws, "f2"));
    assert!(runs(cx, window, &ws, "f6"));

    keyboard_page(cx, window);
    set_search(cx, window, &ws, "rename");
    assert!(on_screen(cx, window, "keys-bind-Rename"));
}

#[gpui_kit::test]
fn the_keyboard_page_lists_every_palette_command(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    keyboard_page(cx, window);
    for command in crate::workspace::palette::COMMANDS {
        let row = leak(format!("keys-row-{}", command.1));
        assert!(on_screen(cx, window, row), "no row for {}", command.1);
    }
}

#[gpui_kit::test]
fn a_clash_with_a_custom_binding_names_that_command_and_replace_moves_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    keyboard_page(cx, window);
    click(cx, window, "keys-bind-Copy to Other Pane");
    press(cx, window, "alt-k");
    click(cx, window, "keys-bind-Rename");
    press(cx, window, "alt-k");
    assert_eq!(
        cx.update(|cx| ws.read(cx).keys_clash()),
        Some(("Rename", COPY))
    );
    click(cx, window, "keys-clash-replace");
    assert_eq!(
        saved_keymap(),
        serde_json::json!({ COPY: [], "Rename": ["alt-k"] })
    );
    done(cx, window);
    assert!(runs(cx, window, &ws, "alt-k"));
    assert!(!runs(cx, window, &ws, "f5"));
    assert!(!runs(cx, window, &ws, "f2"));
}
