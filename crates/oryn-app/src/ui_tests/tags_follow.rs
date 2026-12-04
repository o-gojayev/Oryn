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

#[gpui_kit::test]
fn a_rename_moves_the_tag_to_the_new_name(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let old = a.join("notes.txt");
    tag(std::slice::from_ref(&old), "Blue");
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::RenameItem);
    type_into_dialog(cx, window, &ws, "renamed.txt");
    click(cx, window, "dialog-Rename");
    cx.run_until_parked();

    assert_eq!(tags_of(&a.join("renamed.txt")), ["Blue"]);
    assert!(tags_of(&old).is_empty());
}

#[gpui_kit::test]
fn a_move_carries_the_tag_into_the_new_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let old = a.join("notes.txt");
    tag(std::slice::from_ref(&old), "Blue");
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::MoveToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();

    assert_eq!(tags_of(&b.join("notes.txt")), ["Blue"]);
    assert!(tags_of(&old).is_empty());
}

#[gpui_kit::test]
fn a_folder_rename_and_move_carry_the_tags_of_everything_inside(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir(a.join("photos")).unwrap();
    std::fs::write(a.join("photos/inner.txt"), "inner").unwrap();
    tag(&[a.join("photos/inner.txt")], "Red");
    let (window, ws) = open(cx, &a, &b);

    cursor_to(cx, &ws, "photos");
    send(cx, window, crate::actions::RenameItem);
    type_into_dialog(cx, window, &ws, "pics");
    click(cx, window, "dialog-Rename");
    cx.run_until_parked();
    assert_eq!(tags_of(&a.join("pics/inner.txt")), ["Red"]);

    cursor_to(cx, &ws, "pics");
    send(cx, window, crate::actions::MoveToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    assert_eq!(tags_of(&b.join("pics/inner.txt")), ["Red"]);
    assert!(tags_of(&a.join("pics/inner.txt")).is_empty());
}

#[gpui_kit::test]
fn batch_rename_keeps_each_tag_when_two_names_swap(cx: &mut TestAppContext) {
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

    assert_eq!(std::fs::read_to_string(a.join("yx.txt")).unwrap(), "xy");
    assert_eq!(std::fs::read_to_string(a.join("xy.txt")).unwrap(), "yx");
    assert_eq!(tags_of(&a.join("yx.txt")), ["Red"]);
    assert_eq!(tags_of(&a.join("xy.txt")), ["Blue"]);
}

#[gpui_kit::test]
fn a_copy_does_not_tag_the_copy_and_the_original_keeps_its_tags(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let original = a.join("notes.txt");
    tag(std::slice::from_ref(&original), "Blue");
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::CopyToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();

    assert_eq!(
        std::fs::read_to_string(b.join("notes.txt")).unwrap(),
        "hello"
    );
    assert!(tags_of(&b.join("notes.txt")).is_empty());
    assert_eq!(tags_of(&original), ["Blue"]);
}

#[gpui_kit::test]
fn undo_and_redo_bring_the_tags_of_a_rename_and_a_move(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    tag(&[a.join("notes.txt")], "Blue");
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::RenameItem);
    type_into_dialog(cx, window, &ws, "renamed.txt");
    click(cx, window, "dialog-Rename");
    cx.run_until_parked();

    send(cx, window, crate::actions::Undo);
    assert_eq!(tags_of(&a.join("notes.txt")), ["Blue"]);
    assert!(tags_of(&a.join("renamed.txt")).is_empty());
    send(cx, window, crate::actions::Redo);
    assert_eq!(tags_of(&a.join("renamed.txt")), ["Blue"]);
    assert!(tags_of(&a.join("notes.txt")).is_empty());

    cursor_to(cx, &ws, "renamed.txt");
    send(cx, window, crate::actions::MoveToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    send(cx, window, crate::actions::Undo);
    assert_eq!(tags_of(&a.join("renamed.txt")), ["Blue"]);
    send(cx, window, crate::actions::Redo);
    assert_eq!(tags_of(&b.join("renamed.txt")), ["Blue"]);
    assert!(tags_of(&a.join("renamed.txt")).is_empty());
}

#[gpui_kit::test]
fn an_open_tags_panel_does_not_bring_back_the_old_name(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("other.txt"), "other").unwrap();
    let (notes, renamed) = (a.join("notes.txt"), a.join("renamed.txt"));
    tag(std::slice::from_ref(&notes), "Red");
    let (window, ws) = open(cx, &a, &b);
    tags_tool_on(cx, window, &ws, "other.txt");

    let mut tags = Tags::load();
    tags.moved(&[(notes.clone(), renamed.clone())]);
    tags.save();
    click(cx, window, "tag-set-4");

    assert_eq!(tags_of(&a.join("other.txt")), ["Blue"]);
    assert_eq!(tags_of(&renamed), ["Red"]);
    assert!(tags_of(&notes).is_empty());
}

#[gpui_kit::test]
fn a_move_that_replaces_a_file_gives_it_the_tags_of_the_moved_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(b.join("notes.txt"), "old").unwrap();
    tag(&[a.join("notes.txt")], "Blue");
    tag(&[b.join("notes.txt")], "Red");
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::MoveToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    click(cx, window, "dialog-Replace");
    cx.run_until_parked();

    assert_eq!(
        std::fs::read_to_string(b.join("notes.txt")).unwrap(),
        "hello"
    );
    assert_eq!(tags_of(&b.join("notes.txt")), ["Blue"]);
    assert!(tags_of(&a.join("notes.txt")).is_empty());
}

#[gpui_kit::test]
fn a_move_that_replaces_a_file_drops_the_tags_of_the_file_it_replaced(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(b.join("notes.txt"), "old").unwrap();
    tag(&[b.join("notes.txt")], "Red");
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::MoveToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    click(cx, window, "dialog-Replace");
    cx.run_until_parked();

    assert_eq!(
        std::fs::read_to_string(b.join("notes.txt")).unwrap(),
        "hello"
    );
    assert!(tags_of(&b.join("notes.txt")).is_empty());
}

#[gpui_kit::test]
fn a_folder_merge_moves_the_tags_inside_and_keeps_the_target_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir_all(a.join("photos").join("trip")).unwrap();
    std::fs::write(a.join("photos").join("trip").join("day.txt"), "day").unwrap();
    std::fs::write(a.join("photos").join("inner.txt"), "moved").unwrap();
    std::fs::write(a.join("photos").join("new.txt"), "new").unwrap();
    std::fs::create_dir_all(b.join("photos")).unwrap();
    std::fs::write(b.join("photos").join("inner.txt"), "old").unwrap();
    std::fs::write(b.join("photos").join("keep.txt"), "keep").unwrap();
    tag(
        &[
            a.join("photos").join("inner.txt"),
            a.join("photos").join("new.txt"),
        ],
        "Red",
    );
    tag(&[a.join("photos").join("trip")], "Green");
    tag(&[a.join("photos").join("trip").join("day.txt")], "Purple");
    tag(&[b.join("photos").join("keep.txt")], "Yellow");
    tag(&[b.join("photos")], "Blue");
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "photos");
    send(cx, window, crate::actions::MoveToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    click(cx, window, "dialog-Replace");
    cx.run_until_parked();

    assert_eq!(tags_of(&b.join("photos").join("inner.txt")), ["Red"]);
    assert_eq!(tags_of(&b.join("photos").join("new.txt")), ["Red"]);
    assert_eq!(tags_of(&b.join("photos").join("trip")), ["Green"]);
    assert_eq!(
        tags_of(&b.join("photos").join("trip").join("day.txt")),
        ["Purple"]
    );
    assert_eq!(tags_of(&b.join("photos").join("keep.txt")), ["Yellow"]);
    assert_eq!(tags_of(&b.join("photos")), ["Blue"]);
    assert!(tags_of(&a.join("photos").join("inner.txt")).is_empty());
}

#[gpui_kit::test]
fn a_skipped_move_keeps_the_tags_on_both_sides(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(b.join("notes.txt"), "old").unwrap();
    tag(&[a.join("notes.txt")], "Blue");
    tag(&[b.join("notes.txt")], "Red");
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::MoveToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    click(cx, window, "dialog-Keep existing");
    cx.run_until_parked();

    assert_eq!(
        std::fs::read_to_string(a.join("notes.txt")).unwrap(),
        "hello"
    );
    assert_eq!(tags_of(&a.join("notes.txt")), ["Blue"]);
    assert_eq!(tags_of(&b.join("notes.txt")), ["Red"]);
}

#[gpui_kit::test]
fn a_copy_over_a_file_neither_takes_the_source_tags_nor_loses_its_own(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(b.join("notes.txt"), "old").unwrap();
    tag(&[a.join("notes.txt")], "Blue");
    tag(&[b.join("notes.txt")], "Red");
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::CopyToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    click(cx, window, "dialog-Replace");
    cx.run_until_parked();

    assert_eq!(
        std::fs::read_to_string(b.join("notes.txt")).unwrap(),
        "hello"
    );
    assert_eq!(tags_of(&b.join("notes.txt")), ["Red"]);
    assert_eq!(tags_of(&a.join("notes.txt")), ["Blue"]);
}

#[gpui_kit::test]
fn a_move_of_many_tagged_files_carries_each_tag_and_leaves_the_others(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::remove_file(a.join("notes.txt")).unwrap();
    let names: Vec<String> = (0..400).map(|i| format!("f{i:03}.txt")).collect();
    for name in &names {
        std::fs::write(a.join(name), name).unwrap();
    }
    let reds: Vec<PathBuf> = names.iter().step_by(2).map(|n| a.join(n)).collect();
    let blues: Vec<PathBuf> = names.iter().skip(1).step_by(2).map(|n| a.join(n)).collect();
    let elsewhere: Vec<PathBuf> = (0..2000)
        .map(|i| b.parent().unwrap().join(format!("other/f{i:03}.txt")))
        .collect();
    tag(&reds, "Red");
    tag(&blues, "Blue");
    tag(&elsewhere, "Green");
    tag(&[b.join("f001.txt")], "Stale");
    let (window, _ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::MarkAll);
    send(cx, window, crate::actions::MoveToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();

    assert_eq!(std::fs::read_dir(&b).unwrap().count(), 400);
    for (i, name) in names.iter().enumerate() {
        let want = if i % 2 == 0 { "Red" } else { "Blue" };
        assert_eq!(tags_of(&b.join(name)), [want], "{name}");
        assert!(tags_of(&a.join(name)).is_empty(), "{name}");
    }
    assert_eq!(tags_of(&elsewhere[1999]), ["Green"]);
}
