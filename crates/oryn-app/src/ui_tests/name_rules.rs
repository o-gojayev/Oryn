use super::rename_case::{listed, rename_to};
use super::*;

fn set_batch_rule(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    find: &str,
    replace: &str,
) {
    cx.update_window(window, |_, w, cx| {
        ws.update(cx, |ws, cx| {
            ws.set_batch_rule_for_test(find, replace, false, w, cx);
            cx.notify();
        })
    })
    .unwrap();
    cx.run_until_parked();
}

fn batch_problems(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<&'static str> {
    cx.update(|cx| ws.read(cx).batch_problems_for_test(cx))
}

fn batch_open(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> bool {
    cx.update(|cx| ws.read(cx).batch_is_open())
}

#[cfg(windows)]
#[gpui_kit::test]
fn a_windows_refused_rename_says_why_and_keeps_the_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    for (new, msg) in [
        ("what?.txt", "Names can't contain \u{201c}?\u{201d}."),
        ("CON.txt", "Windows reserves the name \u{201c}CON\u{201d}."),
        ("draft.", "Names can't end with a dot on Windows."),
    ] {
        rename_to(cx, window, &ws, "notes.txt", new);
        assert_eq!(dialog_kind_of(cx, &ws), Some("rename"));
        assert_eq!(dialog_error(cx, &ws).as_deref(), Some(msg));
        send(cx, window, crate::actions::CancelPrompt);
    }
    assert_eq!(listed(&a), ["notes.txt"]);
    assert_eq!(
        std::fs::read_to_string(a.join("notes.txt")).unwrap(),
        "hello"
    );
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn a_rename_accepts_names_that_only_windows_refuses(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let mut current = "notes.txt";
    for new in ["what?.txt", "a: b.txt", "CON", "draft.", "a\\b", "a\u{7}b"] {
        rename_to(cx, window, &ws, current, new);
        assert_eq!(listed(&a), [new]);
        current = new;
    }
    assert_eq!(std::fs::read_to_string(a.join("a\u{7}b")).unwrap(), "hello");
}

#[cfg(windows)]
#[gpui_kit::test]
fn a_windows_refused_new_file_or_folder_name_is_not_created(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);

    send(cx, window, crate::actions::NewFile);
    type_into_dialog(cx, window, &ws, "NUL");
    click(cx, window, "dialog-Create");
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("Windows reserves the name \u{201c}NUL\u{201d}.")
    );
    send(cx, window, crate::actions::CancelPrompt);

    send(cx, window, crate::actions::NewFolder);
    type_into_dialog(cx, window, &ws, "draft.");
    click(cx, window, "dialog-Create");
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("Names can't end with a dot on Windows.")
    );
    send(cx, window, crate::actions::CancelPrompt);

    send(cx, window, crate::actions::NewFile);
    type_into_dialog(cx, window, &ws, "what?.txt");
    click(cx, window, "dialog-Create");
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("Names can't contain \u{201c}?\u{201d}.")
    );
    send(cx, window, crate::actions::CancelPrompt);

    assert_eq!(listed(&a), ["notes.txt"]);
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn new_file_and_folder_accept_names_that_only_windows_refuses(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);

    send(cx, window, crate::actions::NewFile);
    type_into_dialog(cx, window, &ws, "what?.txt");
    click(cx, window, "dialog-Create");
    send(cx, window, crate::actions::NewFolder);
    type_into_dialog(cx, window, &ws, "draft.");
    click(cx, window, "dialog-Create");
    send(cx, window, crate::actions::NewFile);
    type_into_dialog(cx, window, &ws, "CON");
    click(cx, window, "dialog-Create");

    assert_eq!(listed(&a), ["CON", "draft.", "notes.txt", "what?.txt"]);
    assert!(a.join("draft.").is_dir());
}

#[cfg(windows)]
#[gpui_kit::test]
fn batch_rename_marks_windows_refused_names_and_keeps_apply_off(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::MultiRename);
    for new in ["what?.txt", "CON.txt", "draft."] {
        set_batch_rule(cx, window, &ws, "notes.txt", new);
        assert_eq!(batch_problems(cx, &ws), vec!["invalid name"]);
        click(cx, window, "batch-apply");
        assert!(batch_open(cx, &ws));
        assert_eq!(listed(&a), ["notes.txt"]);
    }
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn batch_rename_accepts_names_that_only_windows_refuses(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::MultiRename);
    assert!(batch_open(cx, &ws));
    for new in ["what?.txt", "a: b.txt", "CON", "draft.", "a\\b", "a\u{7}b"] {
        set_batch_rule(cx, window, &ws, "notes.txt", new);
        assert!(batch_problems(cx, &ws).is_empty());
    }
}
