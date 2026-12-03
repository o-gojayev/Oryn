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

fn batch_new_names(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> {
    cx.update(|cx| ws.read(cx).batch_new_names_for_test(cx))
}

#[cfg(windows)]
#[gpui_kit::test]
fn batch_rename_refuses_windows_names_and_applies_a_valid_one(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("plain"), "body").unwrap();
    let (window, ws) = open(cx, &a, &b);

    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::MultiRename);
    for (replace, preview) in [("what?", "what?.txt"), ("CON", "CON.txt")] {
        set_batch_rule(cx, window, &ws, "notes", replace);
        assert_eq!(batch_new_names(cx, &ws), [preview]);
        assert_eq!(batch_problems(cx, &ws), vec!["invalid name"]);
        click(cx, window, "batch-apply");
        assert!(batch_open(cx, &ws));
        assert_eq!(listed(&a), ["notes.txt", "plain"]);
    }
    set_batch_rule(cx, window, &ws, "notes", "fine");
    assert_eq!(batch_new_names(cx, &ws), ["fine.txt"]);
    assert!(batch_problems(cx, &ws).is_empty());
    click(cx, window, "batch-apply");
    assert!(!batch_open(cx, &ws));
    assert_eq!(listed(&a), ["fine.txt", "plain"]);

    send(cx, window, crate::actions::CancelPrompt);
    cursor_to(cx, &ws, "plain");
    send(cx, window, crate::actions::MultiRename);
    for (replace, preview) in [("draft.", "draft."), ("CON", "CON")] {
        set_batch_rule(cx, window, &ws, "plain", replace);
        assert_eq!(batch_new_names(cx, &ws), [preview]);
        assert_eq!(batch_problems(cx, &ws), vec!["invalid name"]);
        click(cx, window, "batch-apply");
        assert!(batch_open(cx, &ws));
        assert_eq!(listed(&a), ["fine.txt", "plain"]);
        send(cx, window, crate::actions::CancelPrompt);
        cursor_to(cx, &ws, "plain");
        send(cx, window, crate::actions::MultiRename);
    }
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn batch_rename_applies_names_that_only_windows_refuses(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("plain"), "body").unwrap();
    std::fs::write(a.join("plain2"), "other").unwrap();
    let (window, ws) = open(cx, &a, &b);
    for (from, find, replace, to) in [
        ("notes.txt", "notes", "what?", "what?.txt"),
        ("plain", "plain", "draft.", "draft."),
        ("plain2", "plain2", "CON", "CON"),
    ] {
        cursor_to(cx, &ws, from);
        send(cx, window, crate::actions::MultiRename);
        set_batch_rule(cx, window, &ws, find, replace);
        assert_eq!(batch_new_names(cx, &ws), [to]);
        assert!(batch_problems(cx, &ws).is_empty());
        click(cx, window, "batch-apply");
        assert!(!batch_open(cx, &ws));
    }
    assert_eq!(listed(&a), ["CON", "draft.", "what?.txt"]);
    assert_eq!(
        std::fs::read_to_string(a.join("what?.txt")).unwrap(),
        "hello"
    );
    assert_eq!(std::fs::read_to_string(a.join("draft.")).unwrap(), "body");
}

#[gpui_kit::test]
fn batch_rename_refuses_a_nul_name_and_keeps_the_files(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::MultiRename);
    set_batch_rule(cx, window, &ws, "notes", "a\u{0}b");
    assert_eq!(batch_new_names(cx, &ws), ["a\u{0}b.txt"]);
    assert_eq!(batch_problems(cx, &ws), vec!["invalid name"]);
    click(cx, window, "batch-apply");
    assert!(batch_open(cx, &ws));
    assert_eq!(listed(&a), ["notes.txt"]);
    assert_eq!(
        std::fs::read_to_string(a.join("notes.txt")).unwrap(),
        "hello"
    );
}

#[cfg(windows)]
#[gpui_kit::test]
fn batch_rename_refuses_superscript_device_names_and_trailing_spaces(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("plain"), "body").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "plain");
    send(cx, window, crate::actions::MultiRename);
    for replace in ["COM\u{b9}", "draft "] {
        set_batch_rule(cx, window, &ws, "plain", replace);
        assert_eq!(batch_problems(cx, &ws), vec!["invalid name"]);
        click(cx, window, "batch-apply");
        assert!(batch_open(cx, &ws));
        assert_eq!(listed(&a), ["notes.txt", "plain"]);
    }
}
