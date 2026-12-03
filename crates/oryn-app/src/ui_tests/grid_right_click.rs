use super::*;
use crate::actions::ViewGrid;

fn right_click(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) {
    let at = bounds_of(cx, window, sel).center();
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    v.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    v.run_until_parked();
}

#[gpui_kit::test]
fn right_click_on_a_grid_folder_opens_the_folder_menu(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir_all(a.join("x")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, ViewGrid);
    right_click(cx, window, "row-x");
    assert!(cx.update(|cx| ws.read(cx).menu_has("Open in New Tab")));
}
