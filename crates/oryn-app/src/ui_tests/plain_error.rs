use super::*;
use crate::actions::{CutItems, MarkAll, PasteItems, SwitchPane};

const LABEL: &str = "New Folder with Selection";

fn status(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String {
    cx.update(|cx| ws.read(cx).status_text(cx))
}

fn error_of_pane(cx: &mut TestAppContext, ws: &Entity<Workspace>, side: usize) -> Option<String> {
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(side)
            .read(cx)
            .error
            .as_deref()
            .map(str::to_string)
    })
}

#[gpui_kit::test]
fn a_failed_move_lists_its_reason_without_the_system_number(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("other.txt"), "other").unwrap();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, MarkAll);
    send(cx, window, CutItems);
    std::fs::remove_file(a.join("notes.txt")).unwrap();
    send(cx, window, SwitchPane);
    send(cx, window, PasteItems);
    settle(cx, &ws, 1);

    let lines = failed_lines(cx, &ws).expect("the failed list is shown");
    assert_eq!(lines.len(), 1, "{lines:?}");
    let reason = lines[0]
        .strip_prefix("notes.txt: ")
        .expect("the line names the file");
    assert!(!reason.is_empty(), "{lines:?}");
    assert!(!reason.contains("os error"), "{lines:?}");
}

#[gpui_kit::test]
fn a_failed_move_in_the_status_bar_has_no_system_number(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let photos = ["IMG_2024_01.jpg", "IMG_2024_02.jpg", "IMG_2024_03.jpg"];
    for name in photos {
        std::fs::write(a.join(name), name).unwrap();
    }
    let (window, ws) = open(cx, &a, &b);
    for name in photos {
        cursor_to(cx, &ws, name);
        send(cx, window, crate::actions::ToggleMark);
    }
    std::fs::remove_file(a.join(photos[2])).unwrap();
    run_command(cx, window, LABEL);

    let text = status(cx, &ws);
    assert!(
        text.starts_with("Could not move \u{201c}IMG_2024_03.jpg\u{201d}: "),
        "{text}"
    );
    assert!(!text.contains("os error"), "{text}");
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_new_folder_the_system_refuses_gives_its_reason_without_the_system_number(
    cx: &mut TestAppContext,
) {
    use std::os::unix::fs::PermissionsExt;

    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::NewFolder);
    std::fs::set_permissions(&a, std::fs::Permissions::from_mode(0o555)).unwrap();
    type_into_dialog(cx, window, &ws, "summary");
    click(cx, window, "dialog-Create");
    std::fs::set_permissions(&a, std::fs::Permissions::from_mode(0o755)).unwrap();

    let error = dialog_error(cx, &ws).expect("the new folder failure is shown");
    assert!(error.starts_with("Permission denied"), "{error}");
    assert!(!error.contains("os error"), "{error}");
}

#[gpui_kit::test]
fn a_folder_that_cannot_be_opened_gives_its_reason_without_the_system_number(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (_window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, a.join("missing"));

    let error = error_of_pane(cx, &ws, 0).expect("the folder error is shown");
    let reason = error
        .strip_prefix("Can't open this folder: ")
        .expect("the error says what failed");
    assert!(!reason.is_empty(), "{error}");
    assert!(!error.contains("os error"), "{error}");
}

#[gpui_kit::test]
fn a_seek_the_player_refuses_gives_its_reason_without_the_system_number(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window, view, _log) = quick_media(cx, "unseekable.mp3");
    let panel = cx
        .update(|cx| view.read(cx).audio().cloned())
        .expect("audio panel");
    click(cx, window, "media-play");
    let bar = bounds_of(cx, window, "media-seek");
    let at = gpui_kit::point(
        bar.origin.x + bar.size.width * 0.75,
        bar.origin.y + bar.size.height / 2.0,
    );
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    v.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    v.run_until_parked();

    let error = cx
        .update(|cx| panel.read(cx).error().map(str::to_string))
        .expect("the seek failure is shown");
    assert_eq!(error, "the seek failed", "{error}");
}

#[gpui_kit::test]
fn a_file_named_like_a_system_error_keeps_its_whole_name_in_messages(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let name = "a (os error 2)";
    std::fs::write(a.join(name), "x").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, name);
    send(cx, window, crate::actions::OpenEntry);
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Opened \u{201c}a (os error 2)\u{201d}.")
    );

    send(cx, window, crate::actions::RenameItem);
    type_into_dialog(cx, window, &ws, "b.txt");
    click(cx, window, "dialog-Rename");
    cx.run_until_parked();
    send(cx, window, crate::actions::Undo);
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Undid Rename \"a (os error 2)\".")
    );
    assert!(a.join(name).is_file());
}
