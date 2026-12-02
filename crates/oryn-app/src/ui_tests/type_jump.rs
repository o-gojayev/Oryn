use super::*;
use std::time::Duration;

fn folder() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    for name in [
        "alpha.txt",
        "readme.md",
        "report.pdf",
        "rotor.rs",
        "élan.txt",
        "zed.txt",
    ] {
        std::fs::write(a.join(name), "x").unwrap();
    }
    (tmp, a, b)
}

fn type_keys(cx: &mut TestAppContext, window: AnyWindowHandle, keystrokes: &str) {
    VisualTestContext::from_window(window, cx).simulate_keystrokes(keystrokes);
    cx.run_until_parked();
}

fn pause(cx: &mut TestAppContext) {
    cx.executor().advance_clock(Duration::from_millis(1100));
    cx.run_until_parked();
}

fn badge(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    frame(cx, window);
    VisualTestContext::from_window(window, cx)
        .debug_bounds(sel)
        .is_some()
}

#[gpui_kit::test]
fn typing_re_lands_on_the_first_name_that_starts_with_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder();
    let (window, ws) = open(cx, &a, &b);
    type_keys(cx, window, "r e");
    assert_eq!(cursor_name(cx, &ws), "readme.md");
    assert!(badge(cx, window, "type-jump-badge"));
    assert!(!badge(cx, window, "type-jump-miss"));
}

#[gpui_kit::test]
fn after_the_pause_a_new_letter_starts_over(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder();
    let (window, ws) = open(cx, &a, &b);
    type_keys(cx, window, "r e p");
    assert_eq!(cursor_name(cx, &ws), "report.pdf");
    pause(cx);
    assert!(!badge(cx, window, "type-jump-badge"));
    type_keys(cx, window, "r");
    assert_eq!(cursor_name(cx, &ws), "readme.md");
}

#[gpui_kit::test]
fn the_same_letter_twice_moves_to_the_next_name(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder();
    let (window, ws) = open(cx, &a, &b);
    type_keys(cx, window, "r");
    assert_eq!(cursor_name(cx, &ws), "readme.md");
    type_keys(cx, window, "r");
    assert_eq!(cursor_name(cx, &ws), "report.pdf");
    type_keys(cx, window, "r");
    assert_eq!(cursor_name(cx, &ws), "rotor.rs");
}

#[gpui_kit::test]
fn an_accented_name_is_found_by_the_plain_letter(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder();
    let (window, ws) = open(cx, &a, &b);
    type_keys(cx, window, "e");
    assert_eq!(cursor_name(cx, &ws), "élan.txt");
}

#[gpui_kit::test]
fn a_name_that_contains_the_text_is_the_next_best_match(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder();
    let (window, ws) = open(cx, &a, &b);
    type_keys(cx, window, "d m");
    assert_eq!(cursor_name(cx, &ws), "readme.md");
}

#[gpui_kit::test]
fn no_match_keeps_the_cursor_and_shows_a_red_badge(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder();
    let (window, ws) = open(cx, &a, &b);
    type_keys(cx, window, "z");
    assert_eq!(cursor_name(cx, &ws), "zed.txt");
    type_keys(cx, window, "q");
    assert_eq!(cursor_name(cx, &ws), "zed.txt");
    assert!(badge(cx, window, "type-jump-miss"));
    assert!(!badge(cx, window, "type-jump-badge"));
    pause(cx);
    assert!(!badge(cx, window, "type-jump-miss"));
}

#[gpui_kit::test]
fn space_types_only_while_a_name_is_being_typed(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder();
    let (window, ws) = open(cx, &a, &b);
    type_keys(cx, window, "down space");
    assert_eq!(overlays(cx, &ws), ["quick"]);
    send(cx, window, crate::actions::QuickLook);
    assert!(overlays(cx, &ws).is_empty());
    type_keys(cx, window, "r space");
    assert!(overlays(cx, &ws).is_empty());
    assert_eq!(cursor_name(cx, &ws), "readme.md");
    assert!(badge(cx, window, "type-jump-miss"));
}

#[gpui_kit::test]
fn a_space_inside_a_name_is_matched(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("my notes.txt"), "x").unwrap();
    std::fs::write(a.join("myth.txt"), "x").unwrap();
    let (window, ws) = open(cx, &a, &b);
    type_keys(cx, window, "m y space");
    assert_eq!(cursor_name(cx, &ws), "my notes.txt");
    assert!(overlays(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn shortcuts_with_a_modifier_are_not_typed(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder();
    let (window, ws) = open(cx, &a, &b);
    let before = cursor_name(cx, &ws);
    for keys in ["ctrl-r", "cmd-r", "alt-r", "ctrl-z", "cmd-z"] {
        type_keys(cx, window, keys);
    }
    assert_eq!(cursor_name(cx, &ws), before);
    assert!(!badge(cx, window, "type-jump-badge"));
    assert!(!badge(cx, window, "type-jump-miss"));
}

#[gpui_kit::test]
fn arrows_and_escape_end_the_typed_text(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder();
    let (window, ws) = open(cx, &a, &b);
    type_keys(cx, window, "r");
    assert!(badge(cx, window, "type-jump-badge"));
    type_keys(cx, window, "down");
    assert_eq!(cursor_name(cx, &ws), "report.pdf");
    assert!(!badge(cx, window, "type-jump-badge"));
    type_keys(cx, window, "r");
    assert!(badge(cx, window, "type-jump-badge"));
    type_keys(cx, window, "escape");
    assert!(!badge(cx, window, "type-jump-badge"));
}

#[gpui_kit::test]
fn the_parent_row_is_skipped(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder();
    let sub = a.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("dotfile"), "x").unwrap();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, sub);
    type_keys(cx, window, "d o");
    assert_eq!(cursor_name(cx, &ws), "dotfile");
    type_keys(cx, window, "x");
    assert_eq!(cursor_name(cx, &ws), "dotfile");
    assert!(badge(cx, window, "type-jump-miss"));
}

#[gpui_kit::test]
fn keys_without_a_character_are_not_typed(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder();
    let (window, ws) = open(cx, &a, &b);
    let before = cursor_name(cx, &ws);
    type_keys(cx, window, "f12");
    assert_eq!(cursor_name(cx, &ws), before);
    assert!(!badge(cx, window, "type-jump-badge"));
    assert!(!badge(cx, window, "type-jump-miss"));
}
