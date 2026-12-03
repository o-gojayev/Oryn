use super::*;
use gpui_kit::NavigationDirection;

fn nested() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    std::fs::create_dir_all(a.join("x")).unwrap();
    std::fs::write(a.join("x").join("f.txt"), "1").unwrap();
    (tmp, a, b)
}

fn side_button(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    at: Point<gpui_kit::Pixels>,
    button: NavigationDirection,
) {
    let button = MouseButton::Navigate(button);
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_event(MouseDownEvent {
        position: at,
        modifiers: Modifiers::none(),
        button,
        click_count: 1,
        first_mouse: false,
    });
    v.simulate_event(MouseUpEvent {
        position: at,
        modifiers: Modifiers::none(),
        button,
        click_count: 1,
    });
    v.run_until_parked();
}

fn back_on(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) {
    let at = bounds_of(cx, window, sel).center();
    side_button(cx, window, at, NavigationDirection::Back);
}

fn forward_on(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) {
    let at = bounds_of(cx, window, sel).center();
    side_button(cx, window, at, NavigationDirection::Forward);
}

fn set_view(cx: &mut TestAppContext, ws: &Entity<Workspace>, side: usize, view: ViewMode) {
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(side)
            .update(cx, |p, cx| p.set_view(view, cx))
    });
}

fn active(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> usize {
    cx.update(|cx| ws.read(cx).active_for_test())
}

#[gpui_kit::test]
fn back_and_forward_over_a_row_step_the_list_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, a.join("x"));
    back_on(cx, window, "row-f.txt");
    assert_eq!(pane_path(cx, &ws, 0), a);
    forward_on(cx, window, "row-x");
    assert_eq!(pane_path(cx, &ws, 0), a.join("x"));
}

#[gpui_kit::test]
fn side_buttons_over_the_column_header_step_the_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    navigate_pane(cx, &ws, 0, a.join("x"));
    back_on(cx, window, "head-name");
    assert_eq!(pane_path(cx, &ws, 0), a);
    forward_on(cx, window, "head-name");
    assert_eq!(pane_path(cx, &ws, 0), a.join("x"));
}

#[gpui_kit::test]
fn side_buttons_over_empty_space_step_the_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    navigate_pane(cx, &ws, 0, a.join("x"));
    let row = bounds_of(cx, window, "row-f.txt");
    let empty = Point::new(row.center().x, row.bottom() + px(80.0));
    side_button(cx, window, empty, NavigationDirection::Back);
    assert_eq!(pane_path(cx, &ws, 0), a);
    side_button(cx, window, empty, NavigationDirection::Forward);
    assert_eq!(pane_path(cx, &ws, 0), a.join("x"));
}

#[gpui_kit::test]
fn side_buttons_step_the_grid_and_the_columns_views(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    navigate_pane(cx, &ws, 0, a.join("x"));
    set_view(cx, &ws, 0, ViewMode::Grid);
    back_on(cx, window, "row-f.txt");
    assert_eq!(pane_path(cx, &ws, 0), a);
    forward_on(cx, window, "row-x");
    assert_eq!(pane_path(cx, &ws, 0), a.join("x"));
    set_view(cx, &ws, 0, ViewMode::Columns);
    back_on(cx, window, "col-0-f.txt");
    assert_eq!(pane_path(cx, &ws, 0), a);
}

#[gpui_kit::test]
fn a_side_button_over_a_pane_makes_it_the_active_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 1, a.clone());
    navigate_pane(cx, &ws, 1, a.join("x"));
    assert_eq!(active(cx, &ws), 0);
    back_on(cx, window, "row-f.txt");
    assert_eq!(active(cx, &ws), 1);
    assert_eq!(pane_path(cx, &ws, 1), a);
    assert_eq!(pane_path(cx, &ws, 0), a);
}

#[gpui_kit::test]
fn side_buttons_over_the_toolbar_sidebar_and_path_act_on_the_active_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, a.join("x"));
    navigate_pane(cx, &ws, 1, a.clone());
    navigate_pane(cx, &ws, 1, a.join("x"));
    send(cx, window, crate::actions::SwitchPane);
    assert_eq!(active(cx, &ws), 1);
    back_on(cx, window, "tool-back");
    assert_eq!(pane_path(cx, &ws, 1), a);
    assert_eq!(pane_path(cx, &ws, 0), a.join("x"));
    forward_on(cx, window, "crumb-0");
    assert_eq!(pane_path(cx, &ws, 1), a.join("x"));
    assert_eq!(pane_path(cx, &ws, 0), a.join("x"));
    back_on(cx, window, "sidebar-home");
    assert_eq!(pane_path(cx, &ws, 1), a);
    assert_eq!(pane_path(cx, &ws, 0), a.join("x"));
}

#[gpui_kit::test]
fn side_buttons_without_history_leave_the_folder_and_the_cursor(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "x");
    let cursor = cx.update(|cx| ws.read(cx).pane_at(0).read(cx).cursor);
    back_on(cx, window, "row-x");
    forward_on(cx, window, "row-x");
    assert_eq!(pane_path(cx, &ws, 0), a);
    assert_eq!(
        cx.update(|cx| ws.read(cx).pane_at(0).read(cx).cursor),
        cursor
    );
    cx.update(|cx| {
        let pane = ws.read(cx).pane_at(0);
        assert!(pane.read(cx).back_list().is_empty());
        assert!(pane.read(cx).forward_list().is_empty());
    });
}

fn layer_action(layer: &str) -> Box<dyn Action> {
    match layer {
        "settings" => Box::new(crate::actions::OpenSettings),
        "palette" => Box::new(crate::actions::OpenPalette),
        "tool" => Box::new(crate::actions::ShowSearch),
        _ => Box::new(crate::actions::OpenContextMenu),
    }
}

#[gpui_kit::test]
fn side_buttons_do_nothing_while_a_layer_is_open(cx: &mut TestAppContext) {
    let _serial = serial();
    for layer in ["settings", "palette", "tool", "menu"] {
        let (_tmp, a, b) = nested();
        let (window, ws) = open(cx, &a, &b);
        navigate_pane(cx, &ws, 0, a.join("x"));
        cx.update_window(window, |_, window, cx| {
            window.dispatch_action(layer_action(layer), cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(overlays(cx, &ws), [layer]);
        back_on(cx, window, "row-f.txt");
        assert_eq!(pane_path(cx, &ws, 0), a.join("x"));
    }
}
