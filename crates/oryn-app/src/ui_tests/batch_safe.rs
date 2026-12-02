use super::*;

fn mark(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>, names: &[&str]) {
    for name in names {
        cursor_to(cx, ws, name);
        send(cx, window, crate::actions::ToggleMark);
    }
}

fn set_batch_rule(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    find: &str,
    replace: &str,
    regex: bool,
) {
    cx.update_window(window, |_, w, cx| {
        ws.update(cx, |ws, cx| {
            ws.set_batch_rule_for_test(find, replace, regex, w, cx)
        })
    })
    .unwrap();
}

fn batch_error(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Option<String> {
    cx.update(|cx| ws.read(cx).batch_error_for_test())
}

fn names_in(dir: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

fn temp_files(dir: &std::path::Path) -> Vec<String> {
    names_in(dir)
        .into_iter()
        .filter(|n| n.starts_with(".oryn-rename-"))
        .collect()
}

#[gpui_kit::test]
fn a_failed_rename_gives_every_file_its_old_name_back(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("a.txt"), "first").unwrap();
    std::fs::write(a.join("b.txt"), "second").unwrap();
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["a.txt", "b.txt"]);
    send(cx, window, crate::actions::MultiRename);
    set_batch_rule(
        cx,
        window,
        &ws,
        "(a)|(b)",
        &format!("b{}", "$2".repeat(300)),
        true,
    );
    click(cx, window, "batch-apply");
    cx.run_until_parked();

    assert_eq!(std::fs::read_to_string(a.join("a.txt")).unwrap(), "first");
    assert_eq!(std::fs::read_to_string(a.join("b.txt")).unwrap(), "second");
    assert!(temp_files(&a).is_empty());
    assert!(on_screen(cx, window, "batch-dialog"));
    assert!(batch_error(cx, &ws).unwrap().contains("b.txt"));
}

#[gpui_kit::test]
fn a_name_taken_after_the_dialog_opened_renames_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("a.txt"), "first").unwrap();
    std::fs::write(a.join("b.txt"), "second").unwrap();
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["a.txt", "b.txt"]);
    send(cx, window, crate::actions::MultiRename);
    set_batch_rule(cx, window, &ws, "a", "c", false);
    std::fs::write(a.join("c.txt"), "taken").unwrap();
    click(cx, window, "batch-apply");
    cx.run_until_parked();

    assert_eq!(std::fs::read_to_string(a.join("a.txt")).unwrap(), "first");
    assert_eq!(std::fs::read_to_string(a.join("b.txt")).unwrap(), "second");
    assert_eq!(std::fs::read_to_string(a.join("c.txt")).unwrap(), "taken");
    assert!(temp_files(&a).is_empty());
    assert!(on_screen(cx, window, "batch-dialog"));
    assert!(batch_error(cx, &ws).unwrap().contains("c.txt"));
}

#[gpui_kit::test]
fn a_file_gone_after_the_dialog_opened_keeps_the_others_in_place(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("a.txt"), "first").unwrap();
    std::fs::write(a.join("b.txt"), "second").unwrap();
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["a.txt", "b.txt"]);
    send(cx, window, crate::actions::MultiRename);
    set_batch_rule(cx, window, &ws, ".+", "x[N]", true);
    std::fs::remove_file(a.join("b.txt")).unwrap();
    click(cx, window, "batch-apply");
    cx.run_until_parked();

    assert_eq!(std::fs::read_to_string(a.join("a.txt")).unwrap(), "first");
    assert!(temp_files(&a).is_empty());
    assert!(on_screen(cx, window, "batch-dialog"));
    assert!(batch_error(cx, &ws).unwrap().contains("b.txt"));
}

#[gpui_kit::test]
fn a_change_of_upper_and_lower_case_only_renames_the_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["notes.txt"]);
    send(cx, window, crate::actions::MultiRename);
    set_batch_rule(cx, window, &ws, "notes", "NOTES", false);
    click(cx, window, "batch-apply");
    cx.run_until_parked();

    assert_eq!(names_in(&a), ["NOTES.txt"]);
    assert_eq!(
        std::fs::read_to_string(a.join("NOTES.txt")).unwrap(),
        "hello"
    );
    assert!(!on_screen(cx, window, "batch-dialog"));
}
