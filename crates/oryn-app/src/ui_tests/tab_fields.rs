use super::*;

use crate::tools::replace::ReplaceTool;
use gpui_kit::Focusable;
use gpui_kit::component::input::InputState;

fn keys(cx: &mut TestAppContext, window: AnyWindowHandle, keystrokes: &str) {
    VisualTestContext::from_window(window, cx).simulate_keystrokes(keystrokes);
    cx.run_until_parked();
}

fn focus_field(cx: &mut TestAppContext, window: AnyWindowHandle, field: &Entity<InputState>) {
    cx.update_window(window, |_, w, cx| {
        field.update(cx, |s, cx| s.focus(w, cx));
    })
    .unwrap();
    frame(cx, window);
}

fn focused_is(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    field: &Entity<InputState>,
    name: &str,
) {
    frame(cx, window);
    let focused = cx
        .update_window(window, |_, w, cx| {
            field.read(cx).focus_handle(cx).is_focused(w)
        })
        .unwrap();
    assert!(focused, "focus is not on {name}");
}

#[gpui_kit::test]
fn batch_rename_tab_moves_through_its_fields_and_wraps(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::MultiRename);
    let [find, replace, prefix, suffix] = cx
        .update(|cx| ws.read(cx).batch_fields_for_test())
        .expect("batch rename is open");

    focused_is(cx, window, &find, "find");
    keys(cx, window, "tab");
    focused_is(cx, window, &replace, "replace");
    keys(cx, window, "tab");
    focused_is(cx, window, &prefix, "prefix");
    keys(cx, window, "tab");
    focused_is(cx, window, &suffix, "suffix");
    keys(cx, window, "tab");
    focused_is(cx, window, &find, "find after the last field");
}

#[gpui_kit::test]
fn batch_rename_shift_tab_goes_back_and_wraps(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::MultiRename);
    let [find, replace, prefix, suffix] = cx
        .update(|cx| ws.read(cx).batch_fields_for_test())
        .expect("batch rename is open");

    focused_is(cx, window, &find, "find");
    keys(cx, window, "shift-tab");
    focused_is(cx, window, &suffix, "suffix before the first field");
    keys(cx, window, "shift-tab");
    focused_is(cx, window, &prefix, "prefix");
    keys(cx, window, "shift-tab");
    focused_is(cx, window, &replace, "replace");
}

#[gpui_kit::test]
fn search_tab_cycles_its_four_fields(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ShowSearch);
    let tool = cx
        .update(|cx| ws.read(cx).search_tool())
        .expect("search is open");
    let [name, content, size, modified] = cx.update(|cx| {
        let t = tool.read(cx);
        [
            t.name_field(),
            t.content_field(),
            t.size_field(),
            t.modified_field(),
        ]
    });

    focus_field(cx, window, &name);
    keys(cx, window, "tab");
    focused_is(cx, window, &content, "content");
    keys(cx, window, "tab");
    focused_is(cx, window, &size, "size");
    keys(cx, window, "tab");
    focused_is(cx, window, &modified, "modified");
    keys(cx, window, "tab");
    focused_is(cx, window, &name, "name after the last field");
}

#[gpui_kit::test]
fn replace_tab_cycles_its_three_fields(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ShowReplace);
    let tool = cx
        .update(|cx| ws.read(cx).tool_view::<ReplaceTool>())
        .expect("replace is open");
    let [find, replace, glob] = cx.update(|cx| tool.read(cx).fields());

    focus_field(cx, window, &find);
    keys(cx, window, "tab");
    focused_is(cx, window, &replace, "replace");
    keys(cx, window, "tab");
    focused_is(cx, window, &glob, "glob");
    keys(cx, window, "tab");
    focused_is(cx, window, &find, "find after the last field");
}

#[gpui_kit::test]
fn a_dialog_with_one_field_keeps_tab_in_that_field(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::OpenPalette);
    let field = cx
        .update(|cx| ws.read(cx).palette_input())
        .expect("the palette is open");

    focus_field(cx, window, &field);
    keys(cx, window, "tab");
    focused_is(cx, window, &field, "the only field after tab");
    keys(cx, window, "shift-tab");
    focused_is(cx, window, &field, "the only field after shift-tab");
}

#[gpui_kit::test]
fn a_new_folder_dialog_keeps_tab_in_its_one_field(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::NewFolder);
    let field = cx.update(|cx| ws.read(cx).dialog_input_for_test());

    focus_field(cx, window, &field);
    keys(cx, window, "tab");
    focused_is(cx, window, &field, "the only field after tab");
    keys(cx, window, "shift-tab");
    focused_is(cx, window, &field, "the only field after shift-tab");
}

#[gpui_kit::test]
fn tab_in_the_file_list_still_switches_the_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let start = cx.update(|cx| ws.read(cx).active_for_test());

    keys(cx, window, "tab");
    assert_ne!(cx.update(|cx| ws.read(cx).active_for_test()), start);
    keys(cx, window, "tab");
    assert_eq!(cx.update(|cx| ws.read(cx).active_for_test()), start);
}

#[gpui_kit::test]
fn tab_in_quick_view_still_switches_to_hex(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window, view) = quick_doc(cx, "notes.txt", b"hello");

    assert!(!cx.update(|cx| view.read(cx).is_hex()));
    keys(cx, window, "tab");
    assert!(cx.update(|cx| view.read(cx).is_hex()));
}

#[gpui_kit::test]
fn tab_in_a_confirm_dialog_keeps_escape_closing_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::DeletePermanently);
    assert!(overlays(cx, &ws).contains(&"dialog"));
    let start = cx.update(|cx| ws.read(cx).active_for_test());

    keys(cx, window, "tab");
    keys(cx, window, "tab");
    send(cx, window, crate::actions::CancelPrompt);

    assert!(!overlays(cx, &ws).contains(&"dialog"));
    assert!(a.join("notes.txt").is_file());
    assert_eq!(cx.update(|cx| ws.read(cx).active_for_test()), start);
}
