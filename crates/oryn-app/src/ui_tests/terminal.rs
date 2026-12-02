use super::*;
use std::ffi::{OsStr, OsString};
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

fn panel_text(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String {
    cx.update(|cx| ws.read(cx).terminal_text(cx))
}

fn set_shell(value: Option<&OsStr>) -> Option<OsString> {
    let previous = std::env::var_os("SHELL");
    unsafe {
        match value {
            Some(value) => std::env::set_var("SHELL", value),
            None => std::env::remove_var("SHELL"),
        }
    }
    previous
}

fn type_line(cx: &mut TestAppContext, window: AnyWindowHandle, line: &str) {
    VisualTestContext::from_window(window, cx).simulate_input(line);
    VisualTestContext::from_window(window, cx).simulate_keystrokes("enter");
}

#[gpui_kit::test]
fn a_command_typed_in_the_terminal_panel_shows_its_output(cx: &mut TestAppContext) {
    let _serial = serial();
    cx.executor().allow_parking();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ToggleTerminal);
    type_line(cx, window, r#"echo ory"n-ter"minal"#);
    wait_until(
        cx,
        "the typed command's output never reached the panel",
        |cx| panel_text(cx, &ws).contains("oryn-terminal"),
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_bell_does_not_stop_later_output_from_showing(cx: &mut TestAppContext) {
    let _serial = serial();
    cx.executor().allow_parking();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ToggleTerminal);
    type_line(cx, window, r"printf '\a'");
    type_line(cx, window, r#"echo ory"n-ter"minal"#);
    wait_until(
        cx,
        "output typed after a bell never reached the panel",
        |cx| panel_text(cx, &ws).contains("oryn-terminal"),
    );
}

#[gpui_kit::test]
fn the_panel_says_when_no_shell_can_start(cx: &mut TestAppContext) {
    let _serial = serial();
    let previous = set_shell(None);
    set_shell(Some(OsStr::new("/nonexistent/oryn-shell")));
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ToggleTerminal);
    let text = panel_text(cx, &ws);
    set_shell(previous.as_deref());
    assert!(text.contains("Couldn't start a shell"), "{text}");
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
    type_line(cx, window, &command);
    wait_until(
        cx,
        "the terminal did not answer the cursor position query",
        |_| std::fs::read(&answer).is_ok_and(|b| b.starts_with(b"\x1b[") && b.ends_with(b"R")),
    );
}
