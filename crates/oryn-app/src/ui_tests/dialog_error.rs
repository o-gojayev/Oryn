use super::*;
use crate::actions::RenameItem;

fn rename_dialog(
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, AnyWindowHandle, Entity<Workspace>) {
    let (tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, RenameItem);
    (tmp, window, ws)
}

fn rename_onto(
    cx: &mut TestAppContext,
    taken: &str,
) -> (tempfile::TempDir, AnyWindowHandle, Entity<Workspace>) {
    let (tmp, a, b) = dirs();
    std::fs::write(a.join(taken), "taken").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, RenameItem);
    type_into_dialog(cx, window, &ws, taken);
    click(cx, window, "dialog-Rename");
    (tmp, window, ws)
}

#[gpui_kit::test]
fn a_dialog_without_an_error_keeps_its_size(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window, _ws) = rename_dialog(cx);
    let panel = bounds_of(cx, window, "dialog-panel");
    assert_eq!(panel.size, size(px(440.0), px(166.5)));
}

#[gpui_kit::test]
fn a_long_error_wraps_and_the_buttons_move_below_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let taken = ["lorem ipsum dolor sit amet"; 8].join(" ");
    let (_tmp, window, _ws) = rename_onto(cx, &taken);
    let error = bounds_of(cx, window, "dialog-error");
    let buttons = bounds_of(cx, window, "dialog-Rename");
    assert!(error.size.height > px(18.0));
    assert!(error.bottom() <= buttons.top());
}

#[gpui_kit::test]
fn a_long_path_without_spaces_wraps_inside_the_dialog(cx: &mut TestAppContext) {
    let _serial = serial();
    let taken = "a".repeat(200);
    let (_tmp, window, _ws) = rename_onto(cx, &taken);
    let panel = bounds_of(cx, window, "dialog-panel");
    let error = bounds_of(cx, window, "dialog-error");
    let buttons = bounds_of(cx, window, "dialog-Rename");
    assert!(error.size.height > px(18.0));
    assert!(error.bottom() <= buttons.top());
    assert!(error.left() >= panel.left());
    assert!(error.right() <= panel.right());
}

#[gpui_kit::test]
fn a_short_error_keeps_the_dialog_size(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window, _ws) = rename_onto(cx, "taken.txt");
    let panel = bounds_of(cx, window, "dialog-panel");
    let error = bounds_of(cx, window, "dialog-error");
    assert_eq!(panel.size, size(px(440.0), px(166.5)));
    assert_eq!(error.size.height, px(18.0));
}
