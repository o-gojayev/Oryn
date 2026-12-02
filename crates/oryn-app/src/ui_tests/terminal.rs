use super::*;
use std::time::Instant;

const DEADLINE: Duration = Duration::from_secs(60);

fn wait_until(
    cx: &mut TestAppContext,
    failure: &str,
    mut done: impl FnMut(&mut TestAppContext) -> bool,
) {
    let deadline = Instant::now() + DEADLINE;
    while !done(cx) {
        assert!(Instant::now() < deadline, "{failure}");
        std::thread::sleep(Duration::from_millis(50));
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_command_typed_in_the_terminal_panel_runs_in_the_shell(cx: &mut TestAppContext) {
    let _serial = serial();
    cx.executor().allow_parking();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ToggleTerminal);
    let marker = a.join("terminal marker.txt");
    let command = format!("echo done > '{}'", marker.display());
    let mut typed_at: Option<Instant> = None;
    wait_until(cx, "the shell did not run the typed command", |cx| {
        if std::fs::read(&marker).is_ok_and(|b| !b.is_empty()) {
            return true;
        }
        if typed_at.is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
            VisualTestContext::from_window(window, cx).simulate_input(&command);
            VisualTestContext::from_window(window, cx).simulate_keystrokes("enter");
            typed_at = Some(Instant::now());
        }
        false
    });
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_program_that_asks_for_the_cursor_position_gets_an_answer(cx: &mut TestAppContext) {
    let _serial = serial();
    cx.executor().allow_parking();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ToggleTerminal);
    let answer = a.join("cursor answer.txt");
    let command = format!(
        "stty raw -echo; printf '\\033[6n'; while :; do c=$(dd bs=1 count=1 2>/dev/null); printf '%s' \"$c\"; [ \"$c\" = R ] && break; done > '{}'; stty sane",
        answer.display()
    );
    VisualTestContext::from_window(window, cx).simulate_input(&command);
    VisualTestContext::from_window(window, cx).simulate_keystrokes("enter");
    wait_until(
        cx,
        "the terminal did not answer the cursor position query",
        |_| std::fs::read(&answer).is_ok_and(|b| b.starts_with(b"\x1b[") && b.ends_with(b"R")),
    );
}
