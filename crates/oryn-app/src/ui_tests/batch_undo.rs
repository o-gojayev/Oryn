use super::*;
use oryn_core::tools::tags::Tags;

fn tag(paths: &[std::path::PathBuf], color: &str) {
    let mut tags = Tags::load();
    tags.toggle(paths, color);
    tags.save();
}

fn tags_of(path: &std::path::Path) -> Vec<String> {
    Tags::load().of(path).to_vec()
}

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

fn names_in(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n != "notes.txt")
        .collect();
    names.sort();
    names
}

fn label(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Option<String> {
    cx.update(|cx| ws.read(cx).undo_label().map(str::to_string))
}

#[gpui_kit::test]
fn a_batch_rename_is_undone_and_redone_in_one_step(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("a.txt"), "first").unwrap();
    std::fs::write(a.join("b.txt"), "second").unwrap();
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["a.txt", "b.txt"]);
    send(cx, window, crate::actions::MultiRename);
    set_batch_rule(cx, window, &ws, "^(.)", "n$1", true);
    click(cx, window, "batch-apply");
    cx.run_until_parked();
    assert_eq!(names_in(&a), ["na.txt", "nb.txt"]);
    assert_eq!(label(cx, &ws).as_deref(), Some("Batch Rename of 2 items"));

    send(cx, window, crate::actions::Undo);
    assert_eq!(names_in(&a), ["a.txt", "b.txt"]);
    assert_eq!(std::fs::read_to_string(a.join("a.txt")).unwrap(), "first");

    send(cx, window, crate::actions::Redo);
    assert_eq!(names_in(&a), ["na.txt", "nb.txt"]);
    assert_eq!(std::fs::read_to_string(a.join("na.txt")).unwrap(), "first");
}

#[gpui_kit::test]
fn a_batch_rename_with_a_swap_brings_back_the_tags_on_undo_and_redo(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("xy.txt"), "xy").unwrap();
    std::fs::write(a.join("yx.txt"), "yx").unwrap();
    tag(&[a.join("xy.txt")], "Red");
    tag(&[a.join("yx.txt")], "Blue");
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["xy.txt", "yx.txt"]);
    send(cx, window, crate::actions::MultiRename);
    set_batch_rule(cx, window, &ws, "(x)(y)|(y)(x)", "$2$1$4$3", true);
    click(cx, window, "batch-apply");
    cx.run_until_parked();
    assert_eq!(tags_of(&a.join("yx.txt")), ["Red"]);

    send(cx, window, crate::actions::Undo);
    assert_eq!(std::fs::read_to_string(a.join("xy.txt")).unwrap(), "xy");
    assert_eq!(tags_of(&a.join("xy.txt")), ["Red"]);
    assert_eq!(tags_of(&a.join("yx.txt")), ["Blue"]);

    send(cx, window, crate::actions::Redo);
    assert_eq!(std::fs::read_to_string(a.join("yx.txt")).unwrap(), "xy");
    assert_eq!(tags_of(&a.join("yx.txt")), ["Red"]);
    assert_eq!(tags_of(&a.join("xy.txt")), ["Blue"]);
}

#[gpui_kit::test]
fn undo_of_a_batch_rename_names_a_taken_old_name_and_changes_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("a.txt"), "first").unwrap();
    std::fs::write(a.join("b.txt"), "second").unwrap();
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["a.txt", "b.txt"]);
    send(cx, window, crate::actions::MultiRename);
    set_batch_rule(cx, window, &ws, "a", "c", false);
    click(cx, window, "batch-apply");
    cx.run_until_parked();
    std::fs::write(a.join("a.txt"), "taken").unwrap();

    send(cx, window, crate::actions::Undo);
    let notice = notice_of(cx, &ws, 0).unwrap();
    assert!(
        notice.contains("a.txt") && notice.contains("in the way"),
        "{notice}"
    );
    assert_eq!(names_in(&a), ["a.txt", "b.txt", "c.txt"]);
    assert_eq!(std::fs::read_to_string(a.join("a.txt")).unwrap(), "taken");
    assert_eq!(std::fs::read_to_string(a.join("c.txt")).unwrap(), "first");
    assert_eq!(label(cx, &ws).as_deref(), Some("Batch Rename of 1 item"));
}

#[gpui_kit::test]
fn redo_of_a_batch_rename_names_a_taken_new_name_and_changes_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("a.txt"), "first").unwrap();
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["a.txt"]);
    send(cx, window, crate::actions::MultiRename);
    set_batch_rule(cx, window, &ws, "a", "c", false);
    click(cx, window, "batch-apply");
    cx.run_until_parked();
    send(cx, window, crate::actions::Undo);
    std::fs::write(a.join("c.txt"), "taken").unwrap();

    send(cx, window, crate::actions::Redo);
    let notice = notice_of(cx, &ws, 0).unwrap();
    assert!(
        notice.contains("c.txt") && notice.contains("in the way"),
        "{notice}"
    );
    assert_eq!(names_in(&a), ["a.txt", "c.txt"]);
    assert_eq!(std::fs::read_to_string(a.join("c.txt")).unwrap(), "taken");
    assert_eq!(
        cx.update(|cx| ws.read(cx).redo_label().map(str::to_string))
            .as_deref(),
        Some("Batch Rename of 1 item")
    );
}

#[gpui_kit::test]
fn a_batch_rename_of_three_items_is_named_for_three(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(a.join(name), name).unwrap();
    }
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["a.txt", "b.txt", "c.txt"]);
    send(cx, window, crate::actions::MultiRename);
    set_batch_rule(cx, window, &ws, "^(.)", "n$1", true);
    click(cx, window, "batch-apply");
    cx.run_until_parked();

    assert_eq!(names_in(&a), ["na.txt", "nb.txt", "nc.txt"]);
    assert_eq!(label(cx, &ws).as_deref(), Some("Batch Rename of 3 items"));
}

#[gpui_kit::test]
fn a_batch_rename_of_one_name_out_of_three_is_a_step_of_one_item(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(a.join(name), name).unwrap();
    }
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["a.txt", "b.txt", "c.txt"]);
    send(cx, window, crate::actions::MultiRename);
    set_batch_rule(cx, window, &ws, "^a", "z", true);
    click(cx, window, "batch-apply");
    cx.run_until_parked();

    assert_eq!(names_in(&a), ["b.txt", "c.txt", "z.txt"]);
    assert_eq!(label(cx, &ws).as_deref(), Some("Batch Rename of 1 item"));
}

#[gpui_kit::test]
fn a_batch_rename_that_changes_no_name_is_no_step(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("a.txt"), "first").unwrap();
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["a.txt"]);
    send(cx, window, crate::actions::MultiRename);
    set_batch_rule(cx, window, &ws, "zzz", "y", false);
    click(cx, window, "batch-apply");
    cx.run_until_parked();

    assert_eq!(names_in(&a), ["a.txt"]);
    assert_eq!(label(cx, &ws), None);
}

#[gpui_kit::test]
fn a_batch_rename_to_a_composed_letter_is_undone_and_redone(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("e\u{301}.txt"), "accent").unwrap();
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["e\u{301}.txt"]);
    send(cx, window, crate::actions::MultiRename);
    set_batch_rule(cx, window, &ws, "e\u{301}", "\u{e9}", false);
    click(cx, window, "batch-apply");
    cx.run_until_parked();
    assert_eq!(names_in(&a), ["\u{e9}.txt"]);

    send(cx, window, crate::actions::Undo);
    assert_eq!(names_in(&a), ["e\u{301}.txt"]);
    assert_eq!(
        std::fs::read_to_string(a.join("e\u{301}.txt")).unwrap(),
        "accent"
    );

    send(cx, window, crate::actions::Redo);
    assert_eq!(names_in(&a), ["\u{e9}.txt"]);
    assert_eq!(
        std::fs::read_to_string(a.join("\u{e9}.txt")).unwrap(),
        "accent"
    );
}

#[gpui_kit::test]
fn undo_of_a_large_batch_rename_runs_while_the_window_takes_other_work(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let olds: Vec<String> = (0..300).map(|i| format!("f{i:03}.txt")).collect();
    for name in &olds {
        std::fs::write(a.join(name), name).unwrap();
    }
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::MarkAll);
    send(cx, window, crate::actions::MultiRename);
    set_batch_rule(cx, window, &ws, "^f", "g", true);
    click(cx, window, "batch-apply");
    cx.run_until_parked();
    assert!(a.join("g000.txt").is_file() && !a.join("f000.txt").exists());

    let gate = crate::workspace::hold_next_job();
    send(cx, window, crate::actions::Undo);
    send(cx, window, crate::actions::Undo);
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Wait for the current operation to finish.")
    );
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::RenameItem);
    type_into_dialog(cx, window, &ws, "kept.txt");
    click(cx, window, "dialog-Rename");
    cx.run_until_parked();
    assert!(a.join("kept.txt").is_file());
    assert!(a.join("g000.txt").is_file());

    gate.send(()).unwrap();
    cx.run_until_parked();
    let mut want = olds.clone();
    want.push("kept.txt".into());
    want.sort();
    assert_eq!(names_in(&a), want);
    assert_eq!(
        std::fs::read_to_string(a.join("f123.txt")).unwrap(),
        "f123.txt"
    );
    assert_eq!(label(cx, &ws).as_deref(), Some("Rename \"notes.txt\""));
}

#[gpui_kit::test]
fn batch_rename_of_a_thousand_files_flags_a_clash_and_renames_them_in_order(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::remove_file(a.join("notes.txt")).unwrap();
    let olds: Vec<String> = (0..1000).map(|i| format!("f{i:04}.txt")).collect();
    for name in &olds {
        std::fs::write(a.join(name), name).unwrap();
    }
    std::fs::write(a.join("G0500.TXT"), "other").unwrap();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::MarkAll);
    cursor_to(cx, &ws, "G0500.TXT");
    send(cx, window, crate::actions::ToggleMark);
    send(cx, window, crate::actions::MultiRename);

    set_batch_rule(cx, window, &ws, r"^f(\d+)", "g$1", true);
    let news = cx.update(|cx| ws.read(cx).batch_new_names_for_test(cx));
    let want: Vec<String> = (0..1000).map(|i| format!("g{i:04}.txt")).collect();
    assert_eq!(news, want);
    assert_eq!(
        cx.update(|cx| ws.read(cx).batch_problems_for_test(cx)),
        ["already exists"]
    );

    set_batch_rule(cx, window, &ws, r"^f(\d+)", "h$1", true);
    click(cx, window, "batch-apply");
    cx.run_until_parked();
    let mut want: Vec<String> = (0..1000).map(|i| format!("h{i:04}.txt")).collect();
    want.push("G0500.TXT".into());
    want.sort();
    assert_eq!(names_in(&a), want);
    assert_eq!(
        std::fs::read_to_string(a.join("h0123.txt")).unwrap(),
        "f0123.txt"
    );
}
