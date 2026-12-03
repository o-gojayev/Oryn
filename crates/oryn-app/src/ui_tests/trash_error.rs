use std::fs;

use super::*;

#[gpui_kit::test]
fn a_move_to_trash_that_fails_lists_the_plain_reason_in_the_failed_items(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    fs::write(a.join("report.txt"), "x").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "report.txt");
    fs::remove_file(a.join("report.txt")).unwrap();
    send(cx, window, crate::actions::DeleteItems);
    send(cx, window, crate::actions::ConfirmPrompt);
    assert_eq!(
        failed_lines(cx, &ws),
        Some(vec![
            "report.txt: Could not move report.txt to the Trash: it is gone or you have no permission.".into()
        ])
    );
}
