use super::{dirs, serial};
use crate::window_place::{normal, window_options};
use crate::workspace::Workspace;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Pixels, TestAppContext, WindowBounds, point, px,
    size,
};
use oryn_core::settings::{Settings, WindowPlace};
use std::time::Duration;

fn place(x: i32, y: i32, width: u32, height: u32, display: Option<String>) -> WindowPlace {
    WindowPlace {
        x,
        y,
        width,
        height,
        maximized: false,
        display,
    }
}

fn save(window: WindowPlace) {
    Settings {
        window: Some(window),
        ..Default::default()
    }
    .save_to(&Settings::path().unwrap())
    .unwrap();
}

fn saved_place() -> Option<WindowPlace> {
    Settings::load().window
}

fn display_uuid(cx: &mut TestAppContext) -> String {
    cx.update(|cx| cx.displays()[0].uuid().unwrap().to_string())
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

fn open_from_settings(
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, AnyWindowHandle, Entity<Workspace>) {
    let (tmp, left, right) = dirs();
    unsafe {
        std::env::set_var("ORYN_NO_UPDATE_CHECK", "1");
        std::env::set_var("ORYN_NO_WATCH", "1");
    }
    cx.update(|cx| crate::install_globals(cx, 0, oryn_core::settings::ThemeChoice::Dark));
    let settings = Settings::load();
    let (handle, workspace) = cx.update(|cx| {
        let options = window_options(&settings, cx);
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| Workspace::new(left, right, window, cx))
        })
        .expect("open window")
    });
    cx.run_until_parked();
    (tmp, handle, workspace)
}

fn window_bounds(cx: &mut TestAppContext, handle: AnyWindowHandle) -> WindowBounds {
    cx.update_window(handle, |_, window, _| window.window_bounds())
        .unwrap()
}

#[gpui_kit::test]
fn the_window_reopens_with_the_size_and_place_it_had_when_closed(cx: &mut TestAppContext) {
    let _serial = serial();
    let uuid = display_uuid(cx);
    save(place(100, 80, 1200, 700, Some(uuid)));
    let (_tmp, handle, _workspace) = open_from_settings(cx);
    assert_eq!(
        window_bounds(cx, handle),
        WindowBounds::Windowed(rect(100.0, 80.0, 1200.0, 700.0))
    );
}

#[gpui_kit::test]
fn a_resized_window_is_saved_for_the_next_start(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, handle, _workspace) = open_from_settings(cx);
    cx.simulate_window_resize(handle, size(px(1200.0), px(700.0)));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
    let saved = saved_place().expect("the window place is saved");
    assert_eq!((saved.width, saved.height), (1200, 700));
    assert!(!saved.maximized);
    assert_eq!(saved.display, Some(display_uuid(cx)));
}

#[gpui_kit::test]
fn the_place_is_not_written_before_half_a_second(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, handle, _workspace) = open_from_settings(cx);
    cx.simulate_window_resize(handle, size(px(1200.0), px(700.0)));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    assert!(saved_place().is_none());
}

#[gpui_kit::test]
fn a_change_inside_the_delay_restarts_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, handle, _workspace) = open_from_settings(cx);
    cx.simulate_window_resize(handle, size(px(1000.0), px(650.0)));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.simulate_window_resize(handle, size(px(1200.0), px(700.0)));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.run_until_parked();
    assert!(saved_place().is_none());
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    let saved = saved_place().expect("the window place is saved");
    assert_eq!((saved.width, saved.height), (1200, 700));
}

#[gpui_kit::test]
fn a_quit_inside_the_delay_still_saves(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, handle, _workspace) = open_from_settings(cx);
    cx.simulate_window_resize(handle, size(px(1200.0), px(700.0)));
    cx.run_until_parked();
    assert!(saved_place().is_none());
    cx.quit();
    let saved = saved_place().expect("the window place is saved on quit");
    assert_eq!((saved.width, saved.height), (1200, 700));
}

#[gpui_kit::test]
fn a_maximized_window_opens_maximized_at_its_restore_size(cx: &mut TestAppContext) {
    let _serial = serial();
    let uuid = display_uuid(cx);
    save(WindowPlace {
        maximized: true,
        ..place(100, 80, 1200, 700, Some(uuid))
    });
    let options = cx.update(|cx| window_options(&Settings::load(), cx));
    assert_eq!(
        options.window_bounds,
        Some(WindowBounds::Maximized(rect(100.0, 80.0, 1200.0, 700.0)))
    );
}

#[test]
fn only_a_windowed_or_maximized_window_replaces_the_saved_place() {
    let bounds = rect(100.0, 80.0, 1200.0, 700.0);
    assert_eq!(
        normal(WindowBounds::Windowed(bounds)),
        Some((bounds, false))
    );
    assert_eq!(
        normal(WindowBounds::Maximized(bounds)),
        Some((bounds, true))
    );
    assert_eq!(normal(WindowBounds::Fullscreen(bounds)), None);
    let empty = rect(100.0, 80.0, 0.0, 0.0);
    assert_eq!(normal(WindowBounds::Windowed(empty)), None);
}

#[gpui_kit::test]
fn a_window_saved_on_a_display_that_is_gone_opens_centered_at_its_size(cx: &mut TestAppContext) {
    let _serial = serial();
    save(place(100, 80, 1200, 700, Some("gone".into())));
    let (_tmp, handle, _workspace) = open_from_settings(cx);
    let centered = cx.update(|cx| Bounds::centered(None, size(px(1200.0), px(700.0)), cx));
    assert_eq!(window_bounds(cx, handle), WindowBounds::Windowed(centered));
}

#[gpui_kit::test]
fn a_window_saved_below_its_display_opens_centered_on_that_display(cx: &mut TestAppContext) {
    let _serial = serial();
    let uuid = display_uuid(cx);
    save(place(5000, 5000, 1200, 700, Some(uuid)));
    let (_tmp, handle, _workspace) = open_from_settings(cx);
    let centered = cx.update(|cx| Bounds::centered(None, size(px(1200.0), px(700.0)), cx));
    assert_eq!(window_bounds(cx, handle), WindowBounds::Windowed(centered));
}

#[gpui_kit::test]
fn a_window_with_only_a_sliver_of_its_top_edge_on_screen_opens_centered(cx: &mut TestAppContext) {
    let _serial = serial();
    let uuid = display_uuid(cx);
    save(place(1850, 80, 1200, 700, Some(uuid)));
    let (_tmp, handle, _workspace) = open_from_settings(cx);
    let centered = cx.update(|cx| Bounds::centered(None, size(px(1200.0), px(700.0)), cx));
    assert_eq!(window_bounds(cx, handle), WindowBounds::Windowed(centered));
}

#[gpui_kit::test]
fn a_window_with_its_top_edge_a_few_pixels_above_the_display_opens_where_it_was(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let uuid = display_uuid(cx);
    save(place(100, -8, 1200, 700, Some(uuid)));
    let (_tmp, handle, _workspace) = open_from_settings(cx);
    assert_eq!(
        window_bounds(cx, handle),
        WindowBounds::Windowed(rect(100.0, -8.0, 1200.0, 700.0))
    );
}

#[gpui_kit::test]
fn a_window_with_only_ten_pixels_of_its_top_strip_above_the_bottom_opens_centered(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let uuid = display_uuid(cx);
    save(place(100, 1070, 1200, 700, Some(uuid)));
    let (_tmp, handle, _workspace) = open_from_settings(cx);
    let centered = cx.update(|cx| Bounds::centered(None, size(px(1200.0), px(700.0)), cx));
    assert_eq!(window_bounds(cx, handle), WindowBounds::Windowed(centered));
}

#[gpui_kit::test]
fn a_saved_size_is_kept_when_no_display_is_known(cx: &mut TestAppContext) {
    let _serial = serial();
    let uuid = display_uuid(cx);
    let id = cx.update(|cx| cx.displays()[0].id());
    save(place(100, 80, 1200, 700, Some(uuid)));
    cx.simulate_display_removed(id);
    cx.run_until_parked();
    let options = cx.update(|cx| window_options(&Settings::load(), cx));
    assert_eq!(
        options.window_bounds.map(|bounds| bounds.get_bounds().size),
        Some(size(px(1200.0), px(700.0)))
    );
}

#[gpui_kit::test]
fn a_window_larger_than_a_gone_display_opens_no_larger_than_the_primary_screen(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    save(place(100, 80, 3000, 2000, Some("gone".into())));
    let (_tmp, handle, _workspace) = open_from_settings(cx);
    let screen = cx.update(|cx| cx.displays()[0].bounds().size);
    let centered = cx.update(|cx| Bounds::centered(None, screen, cx));
    assert_eq!(window_bounds(cx, handle), WindowBounds::Windowed(centered));
}

#[gpui_kit::test]
fn a_window_smaller_than_the_minimum_opens_at_the_minimum_size(cx: &mut TestAppContext) {
    let _serial = serial();
    let uuid = display_uuid(cx);
    save(place(100, 80, 300, 200, Some(uuid)));
    let (_tmp, handle, _workspace) = open_from_settings(cx);
    assert_eq!(
        window_bounds(cx, handle),
        WindowBounds::Windowed(rect(100.0, 80.0, 900.0, 560.0))
    );
}

#[gpui_kit::test]
fn an_old_settings_file_opens_the_window_as_before(cx: &mut TestAppContext) {
    let _serial = serial();
    std::fs::write(Settings::path().unwrap(), r#"{"tray": 1}"#).unwrap();
    let (_tmp, handle, _workspace) = open_from_settings(cx);
    let centered = cx.update(|cx| Bounds::centered(None, size(px(1440.0), px(900.0)), cx));
    assert_eq!(window_bounds(cx, handle), WindowBounds::Windowed(centered));
}

#[gpui_kit::test]
fn a_window_closed_inside_the_delay_is_saved(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, handle, workspace) = open_from_settings(cx);
    cx.simulate_window_resize(handle, size(px(1200.0), px(700.0)));
    cx.run_until_parked();
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    drop(workspace);
    cx.update(|cx| cx.refresh_windows());
    cx.run_until_parked();
    let saved = saved_place().expect("the window place is saved when the window closes");
    assert_eq!((saved.width, saved.height), (1200, 700));
}

#[gpui_kit::test]
fn quitting_without_a_change_writes_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, _handle, _workspace) = open_from_settings(cx);
    cx.run_until_parked();
    cx.quit();
    assert!(saved_place().is_none());
}

#[gpui_kit::test]
fn an_empty_size_sent_on_close_does_not_replace_the_saved_place(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, handle, _workspace) = open_from_settings(cx);
    cx.simulate_window_resize(handle, size(px(1200.0), px(700.0)));
    cx.run_until_parked();
    cx.simulate_window_resize(handle, size(px(0.0), px(0.0)));
    cx.run_until_parked();
    cx.quit();
    let saved = saved_place().expect("the window place is saved on quit");
    assert_eq!((saved.width, saved.height), (1200, 700));
}
