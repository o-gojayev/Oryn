use super::*;

use gpui_kit::{Pixels, ScrollDelta, ScrollEvent, ScrollSource, Size, TouchPhase, point};

fn fit(cx: &mut TestAppContext, window: AnyWindowHandle, width: f32, height: f32) {
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(width), px(height)));
    frame(cx, window);
}

fn window_size(cx: &mut TestAppContext, window: AnyWindowHandle) -> Size<Pixels> {
    cx.update_window(window, |_, w, _| w.bounds().size).unwrap()
}

fn row(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) -> Bounds<Pixels> {
    bounds_of(cx, window, leak(format!("menu-{label}")))
}

fn inside(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> bool {
    inner.top() >= outer.top() && inner.bottom() <= outer.bottom()
}

fn open_file_menu(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
) -> Vec<String> {
    send(cx, window, crate::actions::MoveDown);
    send(cx, window, crate::actions::OpenContextMenu);
    cx.update(|cx| ws.read(cx).menu_item_keys(cx))
        .into_iter()
        .map(|(label, _)| label)
        .collect()
}

fn wheel(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>, dy: f32) {
    VisualTestContext::from_window(window, cx).simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.0), px(dy))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    frame(cx, window);
}

#[gpui_kit::test]
pub(crate) fn a_long_file_menu_fits_inside_a_short_window(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    fit(cx, window, 1300.0, 820.0);
    open_file_menu(cx, window, &ws);
    let screen = window_size(cx, window);
    let menu = bounds_of(cx, window, "menu-box");
    assert!(menu.left() >= px(0.0) && menu.top() >= px(0.0));
    assert!(menu.right() <= screen.width && menu.bottom() <= screen.height);
}

#[gpui_kit::test]
pub(crate) fn the_wheel_reaches_the_last_entry_of_a_long_menu(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    fit(cx, window, 1300.0, 820.0);
    let labels = open_file_menu(cx, window, &ws);
    let menu = bounds_of(cx, window, "menu-box");
    assert!(!inside(row(cx, window, labels.last().unwrap()), menu));
    wheel(cx, window, menu.center(), -2000.0);
    let menu = bounds_of(cx, window, "menu-box");
    assert!(inside(row(cx, window, labels.last().unwrap()), menu));
    wheel(cx, window, menu.center(), 2000.0);
    let menu = bounds_of(cx, window, "menu-box");
    assert!(inside(row(cx, window, &labels[0]), menu));
}

#[gpui_kit::test]
pub(crate) fn arrow_keys_keep_the_highlighted_entry_in_view(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    fit(cx, window, 1300.0, 820.0);
    let labels = open_file_menu(cx, window, &ws);
    let screen = Bounds {
        origin: point(px(0.0), px(0.0)),
        size: window_size(cx, window),
    };
    for label in &labels[1..] {
        send(cx, window, crate::actions::MoveDown);
        let menu = bounds_of(cx, window, "menu-box");
        let shown = row(cx, window, label);
        assert!(inside(shown, menu), "{label} is cut off by the menu");
        assert!(inside(shown, screen), "{label} is below the window");
    }
    send(cx, window, crate::actions::MoveDown);
    let menu = bounds_of(cx, window, "menu-box");
    assert!(inside(row(cx, window, &labels[0]), menu));
    assert!(inside(row(cx, window, &labels[0]), screen));
    send(cx, window, crate::actions::MoveUp);
    let menu = bounds_of(cx, window, "menu-box");
    let last = row(cx, window, labels.last().unwrap());
    assert!(inside(last, menu));
    assert!(inside(last, screen));
}

#[gpui_kit::test]
pub(crate) fn a_menu_that_fits_stays_unscrolled_at_the_top(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    fit(cx, window, 1440.0, 1200.0);
    let labels = open_file_menu(cx, window, &ws);
    let screen = window_size(cx, window);
    let menu = bounds_of(cx, window, "menu-box");
    assert!(menu.bottom() <= screen.height);
    assert!(inside(row(cx, window, &labels[0]), menu));
    assert!(row(cx, window, &labels[0]).top() <= menu.top() + px(8.0));
    assert!(inside(row(cx, window, labels.last().unwrap()), menu));
}

#[gpui_kit::test]
pub(crate) fn a_menu_open_when_the_window_shrinks_still_fits(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    fit(cx, window, 1300.0, 820.0);
    open_file_menu(cx, window, &ws);
    fit(cx, window, 900.0, 560.0);
    let screen = window_size(cx, window);
    let menu = bounds_of(cx, window, "menu-box");
    assert!(menu.top() >= px(0.0) && menu.bottom() <= screen.height);
}
