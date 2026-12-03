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
    assert_eq!(label(cx, &ws), None);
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

#[gpui_kit::test]
fn a_new_name_that_looks_like_a_temporary_name_is_used_as_asked(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::remove_file(a.join("notes.txt")).unwrap();
    std::fs::write(a.join("plain"), "hello").unwrap();
    let looks = format!(".oryn-rename-{}-0-0", std::process::id());
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["plain"]);
    send(cx, window, crate::actions::MultiRename);
    set_batch_rule(cx, window, &ws, "plain", &looks, false);
    click(cx, window, "batch-apply");
    cx.run_until_parked();

    assert_eq!(names_in(&a), std::slice::from_ref(&looks));
    assert_eq!(std::fs::read_to_string(a.join(&looks)).unwrap(), "hello");
    assert!(!on_screen(cx, window, "batch-dialog"));
}

fn long_pair(a: &std::path::Path) -> String {
    let long = format!("a{}.txt", "~".repeat(200));
    std::fs::write(a.join("a.txt"), "first").unwrap();
    std::fs::write(a.join(&long), "second").unwrap();
    long
}

fn inside(
    inner: gpui_kit::Bounds<gpui_kit::Pixels>,
    outer: gpui_kit::Bounds<gpui_kit::Pixels>,
) -> bool {
    inner.left() >= outer.left()
        && inner.right() <= outer.right()
        && inner.top() >= outer.top()
        && inner.bottom() <= outer.bottom()
}

#[gpui_kit::test]
fn the_rename_button_stays_on_screen_after_a_long_error(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let long = long_pair(&a);
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["a.txt", long.as_str()]);
    send(cx, window, crate::actions::MultiRename);
    set_batch_rule(
        cx,
        window,
        &ws,
        "a",
        &format!("a{}", "~".repeat(200)),
        false,
    );
    click(cx, window, "batch-apply");
    cx.run_until_parked();

    assert!(batch_error(cx, &ws).unwrap().contains(&long));
    let dialog = bounds_of(cx, window, "batch-dialog");
    assert!(inside(bounds_of(cx, window, "batch-apply"), dialog));
    assert!(inside(bounds_of(cx, window, "batch-cancel"), dialog));
    assert!(inside(bounds_of(cx, window, "batch-status"), dialog));
}

#[gpui_kit::test]
fn a_corrected_rule_applies_after_a_long_error(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    long_pair(&a);
    let (window, ws) = open(cx, &a, &b);
    mark(
        cx,
        window,
        &ws,
        &["a.txt", format!("a{}.txt", "~".repeat(200)).as_str()],
    );
    send(cx, window, crate::actions::MultiRename);
    set_batch_rule(
        cx,
        window,
        &ws,
        "a",
        &format!("a{}", "~".repeat(200)),
        false,
    );
    click(cx, window, "batch-apply");
    cx.run_until_parked();
    set_batch_rule(cx, window, &ws, "a", "z", false);
    click(cx, window, "batch-apply");
    cx.run_until_parked();

    assert_eq!(std::fs::read_to_string(a.join("z.txt")).unwrap(), "first");
    assert_eq!(
        std::fs::read_to_string(a.join(format!("z{}.txt", "~".repeat(200)))).unwrap(),
        "second"
    );
    assert!(!on_screen(cx, window, "batch-dialog"));
}

#[gpui_kit::test]
fn a_leftover_with_a_temporary_name_is_kept(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("a.txt"), "first").unwrap();
    std::fs::write(a.join("b.txt"), "second").unwrap();
    let leftover = format!(".oryn-rename-{}-0", std::process::id());
    std::fs::write(a.join(&leftover), "kept").unwrap();
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["a.txt", "b.txt"]);
    send(cx, window, crate::actions::MultiRename);
    set_batch_rule(cx, window, &ws, "(a|b)", "x$1", true);
    click(cx, window, "batch-apply");
    cx.run_until_parked();

    assert_eq!(std::fs::read_to_string(a.join(&leftover)).unwrap(), "kept");
    assert_eq!(std::fs::read_to_string(a.join("xa.txt")).unwrap(), "first");
    assert_eq!(std::fs::read_to_string(a.join("xb.txt")).unwrap(), "second");
    assert!(!on_screen(cx, window, "batch-dialog"));
}

fn label(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Option<String> {
    cx.update(|cx| ws.read(cx).undo_label().map(str::to_string))
}

#[gpui_kit::test]
fn a_file_left_behind_by_a_failed_rename_gets_its_name_back_with_undo(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("a.txt"), "first").unwrap();
    std::fs::write(a.join("b.txt"), "second").unwrap();
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["a.txt", "b.txt"]);
    send(cx, window, crate::actions::MultiRename);
    std::fs::rename(a.join("a.txt"), a.join(".oryn-rename-1-0")).unwrap();
    cx.update_window(window, |_, w, cx| {
        ws.update(cx, |ws, cx| {
            ws.fail_batch_for_test(&[("a.txt", ".oryn-rename-1-0")], "b.txt: busy.", w, cx)
        })
    })
    .unwrap();
    cx.run_until_parked();

    assert!(on_screen(cx, window, "batch-dialog"));
    assert_eq!(batch_error(cx, &ws).as_deref(), Some("b.txt: busy."));
    assert_eq!(label(cx, &ws).as_deref(), Some("Batch Rename of 1 item"));

    cx.simulate_keystrokes(window, "escape");
    send(cx, window, crate::actions::Undo);
    cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(a.join("a.txt")).unwrap(), "first");
    assert_eq!(std::fs::read_to_string(a.join("b.txt")).unwrap(), "second");
    assert!(temp_files(&a).is_empty());
    assert_eq!(label(cx, &ws), None);
}
