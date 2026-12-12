use super::*;
use gpui_kit::Pixels;

fn set_largest_size(cx: &mut TestAppContext, window: AnyWindowHandle) {
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "settings-size-16");
    click(cx, window, "btn-settings-done");
}

fn inside(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    sel: &'static str,
    panel: Bounds<Pixels>,
) {
    let b = bounds_of(cx, window, sel);
    assert!(b.bottom() <= panel.bottom(), "{sel} {b:?} below {panel:?}");
    assert!(b.right() <= panel.right(), "{sel} {b:?} past {panel:?}");
}

#[gpui_kit::test]
fn a_conflict_dialog_fits_a_small_window_at_the_largest_size_and_keeps_its_buttons(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(b.join("notes.txt"), "taken").unwrap();
    let (window, ws) = open(cx, &a, &b);
    set_largest_size(cx, window);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(900.0), px(560.0)));
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::CopyToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    assert_eq!(cx.update(|cx| ws.read(cx).dialog_kind()), Some("transfer"));
    frame(cx, window);

    let panel = bounds_of(cx, window, "dialog-panel");
    let window_size = cx
        .update_window(window, |_, w, _| w.viewport_size())
        .unwrap();
    assert!(panel.right() <= window_size.width, "{panel:?}");
    assert!(panel.bottom() <= window_size.height, "{panel:?}");
    assert!(panel.top() >= px(0.0), "{panel:?}");
    inside(cx, window, "dialog-Keep both", panel);
    inside(cx, window, "dialog-Keep existing", panel);
}

#[gpui_kit::test]
fn the_batch_rename_dialog_fits_a_small_window_at_the_largest_size_and_keeps_its_buttons(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("a.txt"), "first").unwrap();
    let (window, ws) = open(cx, &a, &b);
    set_largest_size(cx, window);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(900.0), px(560.0)));
    for name in ["a.txt", "notes.txt"] {
        cursor_to(cx, &ws, name);
        send(cx, window, crate::actions::ToggleMark);
    }
    send(cx, window, crate::actions::MultiRename);
    frame(cx, window);

    let panel = bounds_of(cx, window, "batch-dialog");
    let window_size = cx
        .update_window(window, |_, w, _| w.viewport_size())
        .unwrap();
    assert!(panel.right() <= window_size.width, "{panel:?}");
    assert!(panel.bottom() <= window_size.height, "{panel:?}");
    assert!(panel.top() >= px(0.0), "{panel:?}");
    inside(cx, window, "batch-apply", panel);
    inside(cx, window, "batch-cancel", panel);
}

#[gpui_kit::test]
fn a_plain_dialog_keeps_its_buttons_inside_a_small_window_at_the_largest_size(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    set_largest_size(cx, window);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(900.0), px(560.0)));
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::RenameItem);
    frame(cx, window);

    let panel = bounds_of(cx, window, "dialog-panel");
    inside(cx, window, "dialog-Rename", panel);
    inside(cx, window, "dialog-Cancel", panel);
    let window_size = cx
        .update_window(window, |_, w, _| w.viewport_size())
        .unwrap();
    assert!(panel.bottom() <= window_size.height, "{panel:?}");
    assert!(panel.right() <= window_size.width, "{panel:?}");
}
