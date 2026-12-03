use super::drag_out::system_loop;
use super::*;
use oryn_core::drag_out::Outcome;

const NORMAL: Duration = Duration::from_millis(700);

fn nested() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    std::fs::create_dir_all(b.join("x/y")).unwrap();
    (tmp, a, b)
}

fn visual(cx: &mut TestAppContext, window: AnyWindowHandle) -> VisualTestContext {
    VisualTestContext::from_window(window, cx)
}

fn move_to(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<gpui_kit::Pixels>) {
    let mut v = visual(cx, window);
    v.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
    v.run_until_parked();
}

fn grab(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) {
    let at = bounds_of(cx, window, sel).center();
    let mut v = visual(cx, window);
    v.simulate_mouse_move(at, None, Modifiers::none());
    v.simulate_event(MouseDownEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 1,
        first_mouse: false,
    });
    v.simulate_mouse_move(
        at + Point::new(px(6.0), px(0.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    v.run_until_parked();
}

fn hover(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) {
    let at = bounds_of(cx, window, sel).center();
    move_to(cx, window, at);
}

fn wait(cx: &mut TestAppContext, by: Duration) {
    cx.executor().advance_clock(by);
    cx.run_until_parked();
}

fn release(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<gpui_kit::Pixels>) {
    let mut v = visual(cx, window);
    v.simulate_event(MouseUpEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 1,
    });
    v.run_until_parked();
}

fn below(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    sel: &'static str,
) -> Point<gpui_kit::Pixels> {
    bounds_of(cx, window, sel).center() + Point::new(px(0.0), px(300.0))
}

fn dragging(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| cx.has_active_drag())
}

fn pulsing(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    frame(cx, window);
    visual(cx, window).debug_bounds(sel).is_some()
}

fn open_after(cx: &mut TestAppContext, ws: &Entity<Workspace>) {
    wait(cx, NORMAL);
    settle(cx, ws, 1);
}

fn history_is_empty(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> bool {
    cx.update(|cx| !ws.read(cx).pane_at(1).read(cx).can_go_back())
}

fn finish(cx: &mut TestAppContext, ws: &Entity<Workspace>) {
    let idle = (0..1000).any(|_| {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
        cx.update(|cx| ws.read(cx).running_for_test()) == 0
    });
    assert!(idle, "the copy never finished");
}

fn set_spring_in_settings(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    choose: &[&'static str],
) {
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-files");
    for sel in choose {
        click(cx, window, sel);
    }
    click(cx, window, "btn-settings-done");
}

fn saved_settings() -> oryn_core::settings::Settings {
    oryn_core::settings::Settings::load_from(&data_dir().join("settings.json"))
}

#[gpui_kit::test]
fn holding_a_drag_over_folders_opens_them_one_inside_the_other_and_the_drop_lands_there(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    let (window, ws) = open(cx, &a, &b);

    grab(cx, window, "row-notes.txt");
    hover(cx, window, "row-x");
    assert!(pulsing(cx, window, "spring-pulse-x"));
    open_after(cx, &ws);
    assert_eq!(pane_path(cx, &ws, 1), b.join("x"));
    assert!(dragging(cx));

    hover(cx, window, "row-y");
    assert!(pulsing(cx, window, "spring-pulse-y"));
    open_after(cx, &ws);
    assert_eq!(pane_path(cx, &ws, 1), b.join("x/y"));

    let empty = below(cx, window, "pane-message");
    move_to(cx, window, empty);
    release(cx, window, empty);
    finish(cx, &ws);

    assert_eq!(pane_path(cx, &ws, 1), b.join("x/y"));
    assert_eq!(std::fs::read(b.join("x/y/notes.txt")).unwrap(), b"hello");
    assert!(a.join("notes.txt").exists());
    assert!(!dragging(cx));
}

#[gpui_kit::test]
fn dropping_on_a_folder_that_just_opened_puts_the_files_in_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    let (window, ws) = open(cx, &a, &b);

    grab(cx, window, "row-notes.txt");
    hover(cx, window, "row-x");
    open_after(cx, &ws);
    let y = bounds_of(cx, window, "row-y").center();
    move_to(cx, window, y);
    release(cx, window, y);
    finish(cx, &ws);

    assert_eq!(pane_path(cx, &ws, 1), b.join("x"));
    assert_eq!(std::fs::read(b.join("x/y/notes.txt")).unwrap(), b"hello");
}

#[gpui_kit::test]
fn a_hover_shorter_than_the_delay_or_one_that_moves_away_opens_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    let (window, ws) = open(cx, &a, &b);

    grab(cx, window, "row-notes.txt");
    hover(cx, window, "row-x");
    wait(cx, Duration::from_millis(699));
    assert_eq!(pane_path(cx, &ws, 1), b);
    assert!(pulsing(cx, window, "spring-pulse-x"));

    let away = below(cx, window, "row-x");
    move_to(cx, window, away);
    assert!(!pulsing(cx, window, "spring-pulse-x"));
    wait(cx, Duration::from_secs(5));
    assert_eq!(pane_path(cx, &ws, 1), b);
    assert!(history_is_empty(cx, &ws));
}

#[gpui_kit::test]
fn moving_inside_the_same_folder_keeps_its_timer_and_another_folder_restarts_it(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    std::fs::create_dir_all(b.join("z")).unwrap();
    let (window, ws) = open(cx, &a, &b);

    grab(cx, window, "row-notes.txt");
    hover(cx, window, "row-x");
    wait(cx, Duration::from_millis(500));
    let inside = bounds_of(cx, window, "row-x").center() + Point::new(px(5.0), px(0.0));
    move_to(cx, window, inside);
    hover(cx, window, "row-z");
    wait(cx, Duration::from_millis(500));
    assert_eq!(pane_path(cx, &ws, 1), b);
    open_after(cx, &ws);
    assert_eq!(pane_path(cx, &ws, 1), b.join("z"));
}

#[gpui_kit::test]
fn escape_cancels_the_drag_and_returns_the_pane_to_where_it_started(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    let (window, ws) = open(cx, &a, &b);

    grab(cx, window, "row-notes.txt");
    hover(cx, window, "row-x");
    open_after(cx, &ws);
    hover(cx, window, "row-y");
    open_after(cx, &ws);
    assert_eq!(pane_path(cx, &ws, 1), b.join("x/y"));

    visual(cx, window).simulate_keystrokes("escape");
    settle(cx, &ws, 1);

    assert_eq!(pane_path(cx, &ws, 1), b);
    assert!(history_is_empty(cx, &ws));
    assert!(!dragging(cx));
    let at = bounds_of(cx, window, "row-x").center();
    release(cx, window, at);
    assert!(!b.join("x/notes.txt").exists());
    assert!(!b.join("x/y/notes.txt").exists());
    assert_eq!(pane_path(cx, &ws, 1), b);
}

#[gpui_kit::test]
fn escape_during_a_drag_that_opened_nothing_only_ends_the_drag(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    let (window, ws) = open(cx, &a, &b);

    grab(cx, window, "row-notes.txt");
    hover(cx, window, "row-x");
    visual(cx, window).simulate_keystrokes("escape");

    assert!(!dragging(cx));
    assert_eq!(pane_path(cx, &ws, 1), b);
    wait(cx, Duration::from_secs(5));
    assert_eq!(pane_path(cx, &ws, 1), b);
}

fn leave_over_an_opened_folder(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    b: &Path,
    outcome: Outcome,
) {
    system_loop(cx, ws, outcome, |_| {});
    grab(cx, window, "row-notes.txt");
    hover(cx, window, "row-x");
    open_after(cx, ws);
    assert_eq!(pane_path(cx, ws, 1), b.join("x"));
    move_to(cx, window, Point::new(px(-1.0), px(20.0)));
}

#[gpui_kit::test]
fn a_system_drag_cancelled_after_leaving_returns_the_pane_to_where_the_drag_began(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    let (window, ws) = open(cx, &a, &b);

    leave_over_an_opened_folder(cx, window, &ws, &b, Outcome::Cancelled);

    assert_eq!(pane_path(cx, &ws, 1), b);
    assert!(history_is_empty(cx, &ws));
    assert!(!dragging(cx));
}

#[gpui_kit::test]
fn a_system_drag_dropped_after_leaving_keeps_the_folder_it_opened(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    let (window, ws) = open(cx, &a, &b);

    leave_over_an_opened_folder(cx, window, &ws, &b, Outcome::Dropped);

    assert_eq!(pane_path(cx, &ws, 1), b.join("x"));
    assert!(!history_is_empty(cx, &ws));
    assert!(!dragging(cx));
}

#[gpui_kit::test]
fn a_system_drag_that_cannot_start_returns_the_pane_and_says_so(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    let (window, ws) = open(cx, &a, &b);

    leave_over_an_opened_folder(cx, window, &ws, &b, Outcome::Refused);

    assert_eq!(pane_path(cx, &ws, 1), b);
    assert!(history_is_empty(cx, &ws));
    assert_eq!(
        pane_notice(cx, &ws).as_deref(),
        Some("Can't hand these files to another program.")
    );
}

#[gpui_kit::test]
fn a_drag_the_system_ended_opens_nothing_when_the_timer_fires(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    let (window, ws) = open(cx, &a, &b);

    grab(cx, window, "row-notes.txt");
    hover(cx, window, "row-x");
    cx.update_window(window, |_, w, cx| cx.stop_active_drag(w))
        .unwrap();
    wait(cx, NORMAL);
    assert_eq!(pane_path(cx, &ws, 1), b);
}

#[gpui_kit::test]
fn letting_go_in_another_place_forgets_the_pending_hover_and_the_start_folder(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    let (window, ws) = open(cx, &a, &b);

    grab(cx, window, "row-notes.txt");
    hover(cx, window, "row-x");
    open_after(cx, &ws);
    let empty = below(cx, window, "row-y");
    release(cx, window, empty);
    finish(cx, &ws);
    assert_eq!(pane_path(cx, &ws, 1), b.join("x"));

    grab(cx, window, "row-notes.txt");
    visual(cx, window).simulate_keystrokes("escape");
    settle(cx, &ws, 1);
    assert_eq!(pane_path(cx, &ws, 1), b.join("x"));

    grab(cx, window, "row-notes.txt");
    hover(cx, window, "row-y");
    let away = below(cx, window, "row-y");
    release(cx, window, away);
    wait(cx, Duration::from_secs(5));
    assert_eq!(pane_path(cx, &ws, 1), b.join("x"));
}

#[gpui_kit::test]
fn grid_tiles_open_while_dragging_too(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    let (window, ws) = open(cx, &a, &b);
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(1)
            .update(cx, |p, cx| p.set_view(ViewMode::Grid, cx))
    });
    cx.run_until_parked();

    grab(cx, window, "row-notes.txt");
    hover(cx, window, "row-x");
    assert!(pulsing(cx, window, "spring-pulse-x"));
    open_after(cx, &ws);
    assert_eq!(pane_path(cx, &ws, 1), b.join("x"));
}

#[gpui_kit::test]
fn hovering_a_path_segment_opens_that_folder_in_the_active_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let deep = a.join("sub/deep");
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::write(deep.join("f.txt"), "f").unwrap();
    let (window, ws) = open(cx, &deep, &b);

    let last = (0..64)
        .take_while(|i| {
            frame(cx, window);
            visual(cx, window)
                .debug_bounds(leak(format!("crumb-{i}")))
                .is_some()
        })
        .count()
        - 1;
    let parent: &'static str = leak(format!("crumb-{}", last - 1));
    let current: &'static str = leak(format!("crumb-{last}"));
    let pulse: &'static str = leak(format!("spring-pulse-crumb-{}", last - 1));

    grab(cx, window, "row-f.txt");
    hover(cx, window, current);
    wait(cx, Duration::from_secs(5));
    assert_eq!(pane_path(cx, &ws, 0), deep);

    hover(cx, window, parent);
    assert!(pulsing(cx, window, pulse));
    wait(cx, NORMAL);
    settle(cx, &ws, 0);
    assert_eq!(pane_path(cx, &ws, 0), a.join("sub"));
    assert!(dragging(cx));

    visual(cx, window).simulate_keystrokes("escape");
    settle(cx, &ws, 0);
    assert_eq!(pane_path(cx, &ws, 0), deep);
}

#[gpui_kit::test]
fn the_setting_turns_it_off_and_the_delay_can_be_short_or_long(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    let (window, ws) = open(cx, &a, &b);
    visual(cx, window).simulate_resize(size(px(1440.0), px(1800.0)));
    assert!(saved_settings().spring_loading);

    set_spring_in_settings(cx, window, &["settings-spring"]);
    assert!(!saved_settings().spring_loading);
    grab(cx, window, "row-notes.txt");
    hover(cx, window, "row-x");
    assert!(!pulsing(cx, window, "spring-pulse-x"));
    wait(cx, Duration::from_secs(5));
    assert_eq!(pane_path(cx, &ws, 1), b);
    let at = below(cx, window, "row-x");
    release(cx, window, at);

    set_spring_in_settings(cx, window, &["settings-spring", "spring-delay-Short"]);
    let saved = saved_settings();
    assert!(saved.spring_loading);
    assert_eq!(saved.spring_delay, oryn_core::spring::Delay::Short);
    grab(cx, window, "row-notes.txt");
    hover(cx, window, "row-x");
    wait(cx, Duration::from_millis(399));
    assert_eq!(pane_path(cx, &ws, 1), b);
    wait(cx, Duration::from_millis(1));
    settle(cx, &ws, 1);
    assert_eq!(pane_path(cx, &ws, 1), b.join("x"));
    let at = below(cx, window, "row-y");
    release(cx, window, at);
    finish(cx, &ws);

    navigate_pane(cx, &ws, 1, b.clone());
    set_spring_in_settings(cx, window, &["spring-delay-Long"]);
    assert_eq!(
        saved_settings().spring_delay,
        oryn_core::spring::Delay::Long
    );
    grab(cx, window, "row-notes.txt");
    hover(cx, window, "row-x");
    wait(cx, Duration::from_millis(1199));
    assert_eq!(pane_path(cx, &ws, 1), b);
    wait(cx, Duration::from_millis(1));
    settle(cx, &ws, 1);
    assert_eq!(pane_path(cx, &ws, 1), b.join("x"));
}

#[gpui_kit::test]
fn a_drag_inside_one_pane_drops_on_a_folder_row_and_can_open_folders_first(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    std::fs::create_dir_all(a.join("sub/inner")).unwrap();
    let (window, ws) = open(cx, &a, &b);

    grab(cx, window, "row-notes.txt");
    let at = bounds_of(cx, window, "row-sub").center();
    move_to(cx, window, at);
    release(cx, window, at);
    finish(cx, &ws);
    assert_eq!(std::fs::read(a.join("sub/notes.txt")).unwrap(), b"hello");
    assert_eq!(pane_path(cx, &ws, 0), a);

    grab(cx, window, "row-notes.txt");
    hover(cx, window, "row-sub");
    wait(cx, NORMAL);
    settle(cx, &ws, 0);
    assert_eq!(pane_path(cx, &ws, 0), a.join("sub"));
    hover(cx, window, "row-inner");
    wait(cx, NORMAL);
    settle(cx, &ws, 0);
    assert_eq!(pane_path(cx, &ws, 0), a.join("sub/inner"));
    let empty = Point::new(px(450.0), px(600.0));
    release(cx, window, empty);
    finish(cx, &ws);
    assert_eq!(pane_path(cx, &ws, 0), a.join("sub/inner"));
    assert_eq!(
        std::fs::read(a.join("sub/inner/notes.txt")).unwrap(),
        b"hello"
    );
}

#[gpui_kit::test]
fn every_marked_item_is_dropped_into_the_folder_that_opened(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    std::fs::write(a.join("second.txt"), "two").unwrap();
    let (window, ws) = open(cx, &a, &b);
    click_with(cx, window, "row-notes.txt", Modifiers::none());
    click_with(cx, window, "row-second.txt", toggle_key());

    grab(cx, window, "row-second.txt");
    hover(cx, window, "row-x");
    open_after(cx, &ws);
    let empty = below(cx, window, "row-y");
    release(cx, window, empty);
    finish(cx, &ws);

    assert_eq!(std::fs::read(b.join("x/notes.txt")).unwrap(), b"hello");
    assert_eq!(std::fs::read(b.join("x/second.txt")).unwrap(), b"two");
}

#[gpui_kit::test]
fn marked_files_dragged_inside_one_pane_all_land_in_the_folder_that_opened(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = nested();
    std::fs::write(a.join("second.txt"), "two").unwrap();
    std::fs::create_dir_all(a.join("sub")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    click_with(cx, window, "row-notes.txt", Modifiers::none());
    click_with(cx, window, "row-second.txt", toggle_key());

    grab(cx, window, "row-second.txt");
    hover(cx, window, "row-sub");
    wait(cx, NORMAL);
    settle(cx, &ws, 0);
    assert_eq!(pane_path(cx, &ws, 0), a.join("sub"));
    release(cx, window, Point::new(px(450.0), px(600.0)));
    finish(cx, &ws);

    assert_eq!(std::fs::read(a.join("sub/notes.txt")).unwrap(), b"hello");
    assert_eq!(std::fs::read(a.join("sub/second.txt")).unwrap(), b"two");
}
