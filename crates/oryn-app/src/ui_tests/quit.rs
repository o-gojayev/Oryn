use super::*;
use crate::chrome::WindowChrome;
use gpui_kit::WindowControlArea;

fn quit_asked(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> bool {
    cx.update(|cx| ws.read(cx).quit_for_test())
}

fn quit_jobs(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Option<usize> {
    cx.update(|cx| ws.read(cx).quit_jobs_for_test())
}

fn running(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> usize {
    cx.update(|cx| ws.read(cx).running_for_test())
}

fn waiting(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> {
    cx.update(|cx| ws.read(cx).waiting_for_test())
}

fn press_close(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| {
        crate::chrome::NativeChrome::for_platform().press_caption(
            WindowControlArea::Close,
            window,
            cx,
        )
    })
    .unwrap();
    cx.run_until_parked();
}

fn system_close(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    let mut v = VisualTestContext::from_window(window, cx);
    let closed = v.simulate_close();
    v.run_until_parked();
    closed
}

#[gpui_kit::test]
fn quit_with_no_jobs_quits_at_once(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::Quit);
    assert!(quit_asked(cx, &ws));
    assert!(overlays(cx, &ws).is_empty());
    assert_eq!(quit_jobs(cx, &ws), None);
}

#[gpui_kit::test]
fn close_button_with_no_jobs_quits_at_once(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    press_close(cx, window);
    assert!(quit_asked(cx, &ws));
    assert!(overlays(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn system_close_with_no_jobs_lets_the_window_close(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    assert!(system_close(cx, window));
}

#[gpui_kit::test]
fn quit_with_running_and_waiting_jobs_opens_one_dialog_that_counts_them(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("second.txt"), "second").unwrap();
    let (window, ws) = open(cx, &a, &b);
    let gate = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "notes.txt");
    start_copy(cx, window, &ws, "second.txt");
    assert_eq!(running(cx, &ws), 1);
    assert_eq!(waiting(cx, &ws).len(), 1);

    send(cx, window, crate::actions::Quit);

    assert!(!quit_asked(cx, &ws));
    assert_eq!(overlays(cx, &ws), ["dialog"]);
    assert_eq!(quit_jobs(cx, &ws), Some(2));
    assert_eq!(cx.update(|cx| ws.read(cx).dialog_kind()), Some("quit"));
    gate.send(()).unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn close_button_with_a_running_job_opens_the_dialog(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let gate = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "notes.txt");

    press_close(cx, window);

    assert!(!quit_asked(cx, &ws));
    assert_eq!(overlays(cx, &ws), ["dialog"]);
    assert_eq!(quit_jobs(cx, &ws), Some(1));
    gate.send(()).unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn system_close_with_a_running_job_opens_the_dialog_and_keeps_the_window(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let gate = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "notes.txt");

    assert!(!system_close(cx, window));

    assert!(!quit_asked(cx, &ws));
    assert_eq!(quit_jobs(cx, &ws), Some(1));
    gate.send(()).unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn enter_keeps_working_and_the_copy_finishes(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let gate = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "notes.txt");
    send(cx, window, crate::actions::Quit);
    assert_eq!(overlays(cx, &ws), ["dialog"]);

    keys(cx, window, "enter");

    assert!(overlays(cx, &ws).is_empty());
    assert!(!quit_asked(cx, &ws));
    assert_eq!(running(cx, &ws), 1);
    gate.send(()).unwrap();
    cx.run_until_parked();
    assert!(b.join("notes.txt").exists());
    assert_eq!(running(cx, &ws), 0);
    assert!(!quit_asked(cx, &ws));
}

#[gpui_kit::test]
fn escape_keeps_working_and_the_copy_finishes(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let gate = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "notes.txt");
    send(cx, window, crate::actions::Quit);
    assert_eq!(overlays(cx, &ws), ["dialog"]);

    keys(cx, window, "escape");

    assert!(overlays(cx, &ws).is_empty());
    assert!(!quit_asked(cx, &ws));
    assert_eq!(running(cx, &ws), 1);
    gate.send(()).unwrap();
    cx.run_until_parked();
    assert!(b.join("notes.txt").exists());
    assert!(!quit_asked(cx, &ws));
}

#[gpui_kit::test]
fn quit_anyway_stops_the_running_job_drops_the_waiting_ones_and_quits_after_it_stops(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("second.txt"), "second").unwrap();
    let (window, ws) = open(cx, &a, &b);
    let gate = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "notes.txt");
    start_copy(cx, window, &ws, "second.txt");
    send(cx, window, crate::actions::Quit);

    click(cx, window, "quit-now");

    assert!(overlays(cx, &ws).is_empty());
    assert!(waiting(cx, &ws).is_empty());
    assert_eq!(running(cx, &ws), 1);
    assert!(job_progress(cx, &ws).is_cancelled());
    assert!(!quit_asked(cx, &ws));
    gate.send(()).unwrap();
    cx.run_until_parked();
    assert!(quit_asked(cx, &ws));
    assert!(!b.join("second.txt").exists());
}

#[gpui_kit::test]
fn a_second_quit_while_the_dialog_is_open_does_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let gate = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "notes.txt");
    send(cx, window, crate::actions::Quit);
    gate.send(()).unwrap();
    cx.run_until_parked();
    assert_eq!(running(cx, &ws), 0);

    send(cx, window, crate::actions::Quit);

    assert!(!quit_asked(cx, &ws));
    assert_eq!(overlays(cx, &ws), ["dialog"]);
}
