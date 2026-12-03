use super::*;

fn clicked_beside(cx: &mut TestAppContext, button: MouseButton) {
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    frame(cx, window);
    click(cx, window, "tool-more");
    frame(cx, window);
    assert_eq!(overlays(cx, &ws), ["menu"]);
    let at = bounds_of(cx, window, "sidebar-toggle").center();
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, button, Modifiers::none());
    v.simulate_mouse_up(at, button, Modifiers::none());
    v.run_until_parked();
    frame(cx, window);
    assert!(overlays(cx, &ws).is_empty());
    let focused = cx
        .update_window(window, |_, w, cx| {
            let focus = ws.read(cx).pane_at(0).read(cx).focus.clone();
            focus.is_focused(w)
        })
        .unwrap();
    assert!(focused);
    send(cx, window, crate::actions::OpenPalette);
    assert_eq!(overlays(cx, &ws), ["palette"]);
}

#[gpui_kit::test]
fn shortcuts_work_after_a_click_beside_a_menu(cx: &mut TestAppContext) {
    let _serial = serial();
    clicked_beside(cx, MouseButton::Left);
}

#[gpui_kit::test]
fn shortcuts_work_after_a_right_click_beside_a_menu(cx: &mut TestAppContext) {
    let _serial = serial();
    clicked_beside(cx, MouseButton::Right);
}
