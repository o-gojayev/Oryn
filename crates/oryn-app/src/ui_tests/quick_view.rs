use super::*;

#[gpui_kit::test]
fn a_second_edit_request_keeps_the_unsaved_text(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, window, _ws, view) = quick_text(cx, b"hello\n");
    send(cx, window, crate::actions::EditText);
    VisualTestContext::from_window(window, cx).simulate_input("x");
    cx.run_until_parked();
    send(cx, window, crate::actions::EditText);
    assert!(cx.update(|cx| view.read(cx).editing()));
    click(cx, window, "qv-save");
    let file = tmp.path().join("a").join("notes.txt");
    assert_eq!(std::fs::read_to_string(file).unwrap(), "xhello\n");
}

#[gpui_kit::test]
fn discard_leaves_edit_mode_without_saving(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, window, ws, view) = quick_text(cx, b"hello\n");
    send(cx, window, crate::actions::EditText);
    VisualTestContext::from_window(window, cx).simulate_input("x");
    cx.run_until_parked();
    click(cx, window, "qv-discard");
    assert!(!cx.update(|cx| view.read(cx).editing()));
    assert!(!cx.update(|cx| view.read(cx).prompting()));
    assert_eq!(overlays(cx, &ws), ["quick"]);
    frame(cx, window);
    assert!(
        VisualTestContext::from_window(window, cx)
            .debug_bounds("qv-edit")
            .is_some()
    );
    let file = tmp.path().join("a").join("notes.txt");
    assert_eq!(std::fs::read_to_string(file).unwrap(), "hello\n");
}

#[gpui_kit::test]
fn stop_editing_without_changes_leaves_at_once(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window, ws, view) = quick_text(cx, b"hello\n");
    send(cx, window, crate::actions::EditText);
    assert!(cx.update(|cx| view.read(cx).editing()));
    send(cx, window, crate::actions::StopEditing);
    assert!(!cx.update(|cx| view.read(cx).editing()));
    assert!(!cx.update(|cx| view.read(cx).prompting()));
    assert_eq!(overlays(cx, &ws), ["quick"]);
}

#[gpui_kit::test]
fn save_shortcut_outside_edit_mode_changes_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, window, ws, view) = quick_text(cx, b"hello\n");
    send(cx, window, crate::actions::SaveText);
    assert_eq!(
        cx.update(|cx| view.read(cx).edit_error().map(str::to_string)),
        None
    );
    assert!(!cx.update(|cx| view.read(cx).editing()));
    assert_eq!(overlays(cx, &ws), ["quick"]);
    let file = tmp.path().join("a").join("notes.txt");
    assert_eq!(std::fs::read_to_string(file).unwrap(), "hello\n");
}

#[gpui_kit::test]
fn save_shortcut_writes_the_edit_and_leaves_edit_mode(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, window, ws, view) = quick_text(cx, b"hello\n");
    send(cx, window, crate::actions::EditText);
    VisualTestContext::from_window(window, cx).simulate_input("Hi ");
    cx.run_until_parked();
    send(cx, window, crate::actions::SaveText);
    let file = tmp.path().join("a").join("notes.txt");
    assert_eq!(std::fs::read_to_string(file).unwrap(), "Hi hello\n");
    assert!(!cx.update(|cx| view.read(cx).editing()));
    assert_eq!(overlays(cx, &ws), ["quick"]);
}

#[gpui_kit::test]
fn a_save_that_cannot_write_says_so_and_keeps_the_edit(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, window, _ws, view) = quick_text(cx, b"hello\n");
    send(cx, window, crate::actions::EditText);
    VisualTestContext::from_window(window, cx).simulate_input("x");
    cx.run_until_parked();
    std::fs::remove_dir_all(tmp.path().join("a")).unwrap();
    send(cx, window, crate::actions::SaveText);
    assert!(cx.update(|cx| view.read(cx).editing()));
    assert_eq!(
        cx.update(|cx| view.read(cx).edit_error().map(str::to_string)),
        Some("Could not save notes.txt. The file was not changed.".to_string())
    );
}

#[gpui_kit::test]
fn saving_from_the_prompt_writes_and_then_closes(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, window, ws, view) = quick_text(cx, b"hello\n");
    send(cx, window, crate::actions::EditText);
    VisualTestContext::from_window(window, cx).simulate_input("Hi ");
    cx.run_until_parked();
    click(cx, window, "qv-close");
    assert!(cx.update(|cx| view.read(cx).prompting()));
    click(cx, window, "qv-unsaved-save");
    let file = tmp.path().join("a").join("notes.txt");
    assert_eq!(std::fs::read_to_string(file).unwrap(), "Hi hello\n");
    assert_eq!(overlays(cx, &ws), Vec::<&str>::new());
}

#[gpui_kit::test]
fn a_failed_save_from_the_prompt_keeps_the_prompt(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, window, ws, view) = quick_text(cx, b"hello\n");
    send(cx, window, crate::actions::EditText);
    VisualTestContext::from_window(window, cx).simulate_input("x");
    cx.run_until_parked();
    click(cx, window, "qv-close");
    assert!(cx.update(|cx| view.read(cx).prompting()));
    std::fs::remove_dir_all(tmp.path().join("a")).unwrap();
    click(cx, window, "qv-unsaved-save");
    assert!(cx.update(|cx| view.read(cx).prompting()));
    assert!(cx.update(|cx| view.read(cx).editing()));
    assert_eq!(overlays(cx, &ws), ["quick"]);
    assert_eq!(
        cx.update(|cx| view.read(cx).edit_error().map(str::to_string)),
        Some("Could not save notes.txt. The file was not changed.".to_string())
    );
}

#[gpui_kit::test]
fn the_edit_footer_names_the_save_key(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window, _ws, view) = quick_text(cx, b"hello\n");
    send(cx, window, crate::actions::EditText);
    let text = cx.update(|cx| view.read(cx).footer_text());
    let key = text
        .strip_suffix(" saves \u{00b7} Esc stops editing")
        .expect("the footer ends with the stop-editing hint");
    assert_eq!(key, SAVE_KEY);
}

#[cfg(target_os = "macos")]
const SAVE_KEY: &str = "\u{2318}S";
#[cfg(not(target_os = "macos"))]
const SAVE_KEY: &str = "Ctrl+S";

#[gpui_kit::test]
fn a_late_preview_waits_for_unsaved_edits(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, window, ws, view) = quick_text(cx, b"hello\n");
    let other = tmp.path().join("other.txt");
    std::fs::write(&other, "other").unwrap();
    send(cx, window, crate::actions::EditText);
    VisualTestContext::from_window(window, cx).simulate_input("x");
    cx.run_until_parked();
    cx.update(|cx| view.update(cx, |v, cx| v.offer(other.clone(), cx)));
    assert!(cx.update(|cx| view.read(cx).prompting()));
    assert!(cx.update(|cx| view.read(cx).editing()));
    click(cx, window, "qv-unsaved-discard");
    assert_eq!(cx.update(|cx| ws.read(cx).quick_path(cx)), Some(other));
}
