use super::*;
use gpui_kit::{ScrollDelta, ScrollEvent, point};

const WINDOWS: [(f32, f32); 3] = [(900.0, 560.0), (900.0, 600.0), (1300.0, 820.0)];
const REST: f32 = 30.0;
const SCALES: [u16; 6] = [80, 90, 100, 110, 125, 150];

fn open_settings(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> (tempfile::TempDir, AnyWindowHandle) {
    let (tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(width), px(height)));
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-files");
    click(cx, window, "settings-title");
    (tmp, window)
}

fn scroll_body(cx: &mut TestAppContext, window: AnyWindowHandle, lines: f32) {
    let position = bounds_of(cx, window, "settings-body").center();
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0.0, lines)),
        modifiers: Modifiers::none(),
        ..Default::default()
    });
    v.run_until_parked();
}

fn scrolled(cx: &mut TestAppContext, window: AnyWindowHandle) -> f32 {
    let body = bounds_of(cx, window, "settings-body");
    let first = bounds_of(cx, window, "settings-folders");
    (body.top() + px(REST) - first.top()).as_f32()
}

fn thumbs(cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<(f32, f32)> {
    let dark = cx.update(|cx| crate::theme::is_dark(cx));
    let color = gpui_kit::Background::from(crate::scrollbar::thumb_color(dark));
    let mut found: Vec<(f32, f32)> = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let scale = window.scale_factor();
            window
                .painted_quads()
                .iter()
                .filter(|q| q.background == color)
                .map(|q| (q.bounds.origin.y.0 / scale, q.bounds.size.height.0 / scale))
                .collect()
        })
        .unwrap();
    found.dedup();
    found
}

fn keys(cx: &mut TestAppContext, window: AnyWindowHandle, keystrokes: &str) {
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_keystrokes(keystrokes);
    v.run_until_parked();
}

fn is_below(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    bounds_of(cx, window, sel).bottom() > bounds_of(cx, window, "settings-body").bottom()
}

fn scroll_to(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) {
    click(cx, window, "settings-title");
    keys(cx, window, "home");
    let mut left = 200;
    while is_below(cx, window, sel) && left > 0 {
        keys(cx, window, "down");
        left -= 1;
    }
    assert!(!is_below(cx, window, sel), "{sel} stays below the body");
}

#[gpui_kit::test]
fn the_whole_last_row_shows_above_the_footer_at_every_scale_and_window_size(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    for (width, height) in WINDOWS {
        let (_tmp, window) = open_settings(cx, width, height);
        for percent in SCALES {
            let choice: &'static str =
                Box::leak(format!("settings-scale-{percent}").into_boxed_str());
            click(cx, window, "section-look");
            scroll_to(cx, window, choice);
            click(cx, window, choice);
            assert_eq!(
                crate::scale::px(100.0),
                gpui_kit::px(f32::from(percent)),
                "{width}x{height}"
            );
            click(cx, window, "section-files");
            scroll_body(cx, window, -500.0);
            let body = bounds_of(cx, window, "settings-body");
            let row = bounds_of(cx, window, "spring-delay-group");
            let done = bounds_of(cx, window, "btn-settings-done");
            let at = format!("{width}x{height} at {percent}%");
            assert!(
                row.bottom() <= body.bottom(),
                "{at}: row {row:?} body {body:?}"
            );
            assert!(body.bottom() < done.top(), "{at}: footer overlaps the body");
        }
    }
}

fn only_thumb(cx: &mut TestAppContext, window: AnyWindowHandle) -> (f32, f32) {
    let found = thumbs(cx, window);
    assert_eq!(found.len(), 1, "{found:?}");
    found[0]
}

fn grip(cx: &mut TestAppContext, window: AnyWindowHandle) -> Point<gpui_kit::Pixels> {
    let track = bounds_of(cx, window, "settings-scrollbar");
    let (top, len) = only_thumb(cx, window);
    point(track.center().x, px(top + len / 2.0))
}

#[gpui_kit::test]
fn scrolled_rows_end_at_a_line_below_the_title_and_above_the_footer(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 900.0, 560.0);
    let title = bounds_of(cx, window, "settings-title");
    let top = bounds_of(cx, window, "settings-rule-top");
    let body = bounds_of(cx, window, "settings-body");
    let bottom = bounds_of(cx, window, "settings-rule-bottom");
    let done = bounds_of(cx, window, "btn-settings-done");
    let first = bounds_of(cx, window, "settings-folders");
    assert!(title.size.height > px(30.0), "{title:?}");
    assert!(top.top() >= title.bottom(), "{title:?} {top:?}");
    assert!(body.top() >= top.bottom(), "{top:?} {body:?}");
    assert_eq!(first.top(), body.top() + px(REST));
    assert!(bottom.top() >= body.bottom(), "{body:?} {bottom:?}");
    assert!(
        done.top() >= bottom.bottom() + px(8.0),
        "{bottom:?} {done:?}"
    );
    assert_eq!(top.size.height, px(1.0));
}

#[gpui_kit::test]
fn the_scroll_bar_shows_how_much_there_is_and_where_the_view_is(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 900.0, 420.0);
    let track = bounds_of(cx, window, "settings-scrollbar");
    let body = bounds_of(cx, window, "settings-body");
    assert_eq!(track.top(), body.top());
    assert_eq!(track.bottom(), body.bottom());
    assert!(track.left() >= body.right(), "{track:?} {body:?}");
    let dialog_right = body.right() + px(24.0);
    assert!(track.right() <= dialog_right, "{track:?}");

    let (top, len) = only_thumb(cx, window);
    assert_eq!(top, track.top().as_f32());
    assert!(len < track.size.height.as_f32() / 2.0, "{len}");

    scroll_body(cx, window, -500.0);
    let (top, len) = only_thumb(cx, window);
    assert!(
        (top + len - track.bottom().as_f32()).abs() < 1.0,
        "{top} {len}"
    );
}

#[gpui_kit::test]
fn the_scroll_bar_is_not_there_when_everything_fits(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 1440.0, 2600.0);
    assert_eq!(scrolled(cx, window), 0.0);
    assert!(thumbs(cx, window).is_empty());
    bounds_of(cx, window, "settings-scrollbar");
    click(cx, window, "settings-scrollbar");
    assert_eq!(scrolled(cx, window), 0.0);
}

#[gpui_kit::test]
fn dragging_the_thumb_scrolls_in_proportion_and_letting_go_stops_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 900.0, 560.0);
    let start = grip(cx, window);
    let (top0, _) = only_thumb(cx, window);
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    v.simulate_mouse_move(
        start + point(px(0.0), px(40.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    v.run_until_parked();
    let (top1, _) = only_thumb(cx, window);
    assert!((top1 - top0 - 40.0).abs() < 1.0, "{top0} {top1}");
    assert!(scrolled(cx, window) > 40.0);

    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_up(
        start + point(px(0.0), px(40.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    v.simulate_mouse_move(
        start + point(px(0.0), px(80.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    v.simulate_mouse_move(start + point(px(0.0), px(120.0)), None, Modifiers::none());
    v.run_until_parked();
    let (top2, _) = only_thumb(cx, window);
    assert_eq!(top2, top1);
}

#[gpui_kit::test]
fn dragging_past_either_end_stops_at_the_end(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 900.0, 560.0);
    let start = grip(cx, window);
    let track = bounds_of(cx, window, "settings-scrollbar");
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    v.simulate_mouse_move(
        point(start.x, track.bottom() + px(300.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    v.run_until_parked();
    let (top, len) = only_thumb(cx, window);
    assert!((top + len - track.bottom().as_f32()).abs() < 1.0);
    let end = scrolled(cx, window);
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_move(
        point(start.x, track.top() - px(300.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    v.simulate_mouse_up(start, MouseButton::Left, Modifiers::none());
    v.run_until_parked();
    assert!(end > 0.0);
    assert_eq!(scrolled(cx, window), 0.0);
}

#[gpui_kit::test]
fn clicking_the_track_centres_the_thumb_there_and_keeps_following_the_drag(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 900.0, 560.0);
    let track = bounds_of(cx, window, "settings-scrollbar");
    let at = point(track.center().x, track.top() + track.size.height * 0.6);
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    v.run_until_parked();
    let (top, len) = only_thumb(cx, window);
    assert!(
        (top + len / 2.0 - at.y.as_f32()).abs() < 1.0,
        "{top} {len} {at:?}"
    );
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    v.run_until_parked();
    assert!(scrolled(cx, window) > 0.0);
}

#[gpui_kit::test]
fn clicking_other_parts_of_settings_does_not_move_the_scroll_bar(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 900.0, 560.0);
    let before = only_thumb(cx, window);
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(
        bounds_of(cx, window, "settings-folders").center(),
        MouseButton::Right,
        Modifiers::none(),
    );
    v.run_until_parked();
    assert_eq!(only_thumb(cx, window), before);
}

#[gpui_kit::test]
fn page_keys_home_end_and_arrows_scroll_the_list(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 900.0, 560.0);
    let view = bounds_of(cx, window, "settings-body").size.height.as_f32();

    keys(cx, window, "down");
    assert_eq!(scrolled(cx, window), 40.0);
    keys(cx, window, "up");
    assert_eq!(scrolled(cx, window), 0.0);

    keys(cx, window, "pagedown");
    assert_eq!(scrolled(cx, window), view - 40.0);
    keys(cx, window, "pageup");
    assert_eq!(scrolled(cx, window), 0.0);

    keys(cx, window, "end");
    let body = bounds_of(cx, window, "settings-body");
    let row = bounds_of(cx, window, "spring-delay-group");
    assert!(
        (row.bottom() - body.bottom()).as_f32().abs() <= 4.0,
        "{row:?} {body:?}"
    );
    keys(cx, window, "home");
    assert_eq!(scrolled(cx, window), 0.0);
}

#[gpui_kit::test]
fn escape_still_closes_settings_after_scrolling_with_the_keys(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(900.0), px(560.0)));
    send(cx, window, crate::actions::OpenSettings);
    keys(cx, window, "pagedown");
    assert_eq!(overlays(cx, &ws), ["settings"]);
    keys(cx, window, "escape");
    assert!(overlays(cx, &ws).is_empty());
    drop(tmp);
}

#[gpui_kit::test]
fn settings_open_at_the_top_each_time(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 900.0, 560.0);
    keys(cx, window, "end");
    assert!(scrolled(cx, window) > 0.0);
    click(cx, window, "btn-settings-done");
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-files");
    assert_eq!(scrolled(cx, window), 0.0);
}

#[gpui_kit::test]
fn a_scroll_bar_that_went_away_during_a_drag_needs_a_new_press(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 900.0, 560.0);
    let start = grip(cx, window);
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    v.simulate_resize(size(px(1440.0), px(2600.0)));
    v.run_until_parked();
    assert!(thumbs(cx, window).is_empty());
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_up(start, MouseButton::Left, Modifiers::none());
    v.simulate_resize(size(px(900.0), px(560.0)));
    v.run_until_parked();
    only_thumb(cx, window);
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_move(
        start + point(px(-200.0), px(80.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    v.run_until_parked();
    assert_eq!(scrolled(cx, window), 0.0);
}
