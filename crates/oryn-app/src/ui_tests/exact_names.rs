use std::fs;

use super::*;

#[cfg(unix)]
#[gpui_kit::test]
fn deleting_a_name_with_a_trailing_space_keeps_its_neighbour(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    fs::write(a.join("report"), "plain").unwrap();
    fs::write(a.join("report "), "spaced").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "report ");
    send(cx, window, crate::actions::DeletePermanently);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    assert_eq!(fs::read_to_string(a.join("report")).unwrap(), "plain");
    assert!(!a.join("report ").exists());
}

#[cfg(unix)]
#[gpui_kit::test]
fn deleting_a_name_ending_in_a_backslash_keeps_the_name_without_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    fs::write(a.join("foo"), "plain").unwrap();
    fs::write(a.join("foo\\"), "slashed").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "foo\\");
    send(cx, window, crate::actions::DeletePermanently);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    assert_eq!(fs::read_to_string(a.join("foo")).unwrap(), "plain");
    assert!(!a.join("foo\\").exists());
}
