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

#[gpui_kit::test]
fn an_error_with_a_very_long_path_scrolls_and_the_buttons_stay_in_the_window(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let deep = (0..4).fold(a, |dir, _| dir.join("n".repeat(200)));
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::write(deep.join("notes.txt"), "x").unwrap();
    let (window, ws) = open(cx, &deep, &b);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(900.0), px(400.0)));
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, RenameItem);
    std::fs::remove_file(deep.join("notes.txt")).unwrap();
    type_into_dialog(cx, window, &ws, "other.txt");
    click(cx, window, "dialog-Rename");
    let panel = bounds_of(cx, window, "dialog-panel");
    let error = bounds_of(cx, window, "dialog-error");
    let text = bounds_of(cx, window, "dialog-error-text");
    let buttons = bounds_of(cx, window, "dialog-Rename");
    assert_eq!(error.size.height, px(108.0));
    assert!(text.size.height > px(216.0), "{text:?}");
    assert!(error.bottom() <= buttons.top());
    assert!(buttons.bottom() <= panel.bottom());
    assert!(
        panel.top() >= px(0.0) && panel.bottom() <= px(400.0),
        "{panel:?}"
    );

    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_event(gpui_kit::ScrollEvent {
        position: error.center(),
        delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0.0, -500.0)),
        modifiers: Modifiers::none(),
        ..Default::default()
    });
    v.run_until_parked();
    let end = bounds_of(cx, window, "dialog-error-text");
    assert_eq!(end.bottom(), error.bottom());
    assert_eq!(bounds_of(cx, window, "dialog-Rename"), buttons);
}
