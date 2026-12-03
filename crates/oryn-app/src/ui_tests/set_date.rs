use super::*;
use oryn_core::set_date::{FORMATS, modified, parse_local, show_local};

const OLD: u64 = 1_700_000_000;
const CHANGED: u64 = 1_650_000_000;

fn at(secs: u64) -> std::time::SystemTime {
    std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs)
}

fn age(path: &Path, secs: u64) {
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(at(secs))
        .unwrap();
}

fn date_of(path: &Path) -> std::time::SystemTime {
    modified(path).unwrap()
}

fn ms(time: std::time::SystemTime) -> i64 {
    time.duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn row_ms(cx: &mut TestAppContext, ws: &Entity<Workspace>, name: &str) -> Option<i64> {
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .read(cx)
            .rows
            .iter()
            .find(|r| r.name.as_ref() == name)
            .map(|r| r.mtime_ms)
    })
}

fn mark(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>, names: &[&str]) {
    for name in names {
        cursor_to(cx, ws, name);
        send(cx, window, crate::actions::ToggleMark);
    }
}

fn set_to(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>, text: &str) {
    type_into_dialog(cx, window, ws, text);
    click(cx, window, "dialog-Set");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_palette_sets_the_date_and_the_list_shows_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let file = a.join("notes.txt");
    std::fs::write(&file, "x").unwrap();
    age(&file, OLD);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    run_command(cx, window, "Set Modified Date");
    assert_eq!(dialog_kind_of(cx, &ws), Some("set-date"));
    assert_eq!(dialog_text(cx, &ws), show_local(at(OLD)));

    set_to(cx, window, &ws, "2026-12-02 14:05:09");

    let want = parse_local("2026-12-02 14:05:09").unwrap();
    assert_eq!(date_of(&file), want);
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(row_ms(cx, &ws, "notes.txt"), Some(ms(want)));
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Set the date of 1 item.")
    );
}

#[gpui_kit::test]
fn several_marked_items_get_the_date_and_the_notice_counts_them(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let file = a.join("notes.txt");
    std::fs::write(&file, "x").unwrap();
    std::fs::create_dir(a.join("folder")).unwrap();
    age(&file, OLD);
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["notes.txt", "folder"]);
    run_command(cx, window, "Set Modified Date");
    set_to(cx, window, &ws, "2026-12-02");

    let want = parse_local("2026-12-02").unwrap();
    assert_eq!(date_of(&file), want);
    assert_eq!(date_of(&a.join("folder")), want);
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Set the date of 2 items.")
    );
}

#[gpui_kit::test]
fn a_refused_text_keeps_the_dialog_open_and_changes_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let file = a.join("notes.txt");
    std::fs::write(&file, "x").unwrap();
    age(&file, OLD);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    run_command(cx, window, "Set Modified Date");

    set_to(cx, window, &ws, "2026-02-30");
    assert_eq!(dialog_kind_of(cx, &ws), Some("set-date"));
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("That day does not exist.")
    );

    set_to(cx, window, &ws, "2026-12-02T14:05");
    assert_eq!(dialog_kind_of(cx, &ws), Some("set-date"));
    assert_eq!(
        dialog_error(cx, &ws),
        Some(format!("Use the form {FORMATS}."))
    );
    assert_eq!(date_of(&file), at(OLD));
}

#[gpui_kit::test]
fn a_failing_item_does_not_stop_the_others(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let file = a.join("notes.txt");
    let gone = a.join("gone.txt");
    std::fs::write(&file, "x").unwrap();
    std::fs::write(&gone, "y").unwrap();
    std::fs::create_dir(a.join("folder")).unwrap();
    age(&file, OLD);
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["notes.txt", "gone.txt", "folder"]);
    run_command(cx, window, "Set Modified Date");
    std::fs::remove_file(&gone).unwrap();
    set_to(cx, window, &ws, "2026-12-02 14:05:09");

    let want = parse_local("2026-12-02 14:05:09").unwrap();
    assert_eq!(date_of(&file), want);
    assert_eq!(date_of(&a.join("folder")), want);
    let note = notice_of(cx, &ws, 0).unwrap();
    assert!(note.contains("gone.txt"), "{note}");
    assert!(note.ends_with("2 items got the date."), "{note}");
}

#[gpui_kit::test]
fn undo_and_redo_give_the_old_date_and_the_new_one_back(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let file = a.join("notes.txt");
    std::fs::write(&file, "x").unwrap();
    age(&file, OLD);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    run_command(cx, window, "Set Modified Date");
    let want = parse_local("2026-12-02 14:05:09").unwrap();
    set_to(cx, window, &ws, "2026-12-02 14:05:09");

    send(cx, window, crate::actions::Undo);
    cx.run_until_parked();
    assert_eq!(date_of(&file), at(OLD));
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Undid Set Modified Date of 1 item.")
    );

    send(cx, window, crate::actions::Redo);
    cx.run_until_parked();
    assert_eq!(date_of(&file), want);
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Redid Set Modified Date of 1 item.")
    );
}

#[gpui_kit::test]
fn undo_leaves_an_item_alone_that_changed_in_the_meantime(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let file = a.join("notes.txt");
    std::fs::write(&file, "x").unwrap();
    age(&file, OLD);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    run_command(cx, window, "Set Modified Date");
    set_to(cx, window, &ws, "2026-12-02 14:05:09");
    age(&file, CHANGED);

    send(cx, window, crate::actions::Undo);
    cx.run_until_parked();
    assert_eq!(date_of(&file), at(CHANGED));
    let note = notice_of(cx, &ws, 0).unwrap();
    assert!(note.contains("was changed after this operation"), "{note}");
}

#[gpui_kit::test]
fn inside_an_archive_the_date_does_not_change(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    make_zip(&a.join("bundle.zip"));
    let (window, ws) = open(cx, &a, &b);
    double_click(cx, window, "row-bundle.zip");
    cursor_to(cx, &ws, "top.txt");
    send(cx, window, crate::actions::SetDate);
    cx.run_until_parked();
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("This is inside an archive, so it can't be changed. Extract it first.")
    );
}

#[gpui_kit::test]
fn the_context_menu_has_set_modified_date(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("notes.txt"), "x").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::OpenContextMenu);
    assert!(cx.update(|cx| ws.read(cx).menu_has("Set Modified Date")));
}

#[gpui_kit::test]
fn an_item_that_cannot_be_changed_is_named_and_nothing_is_set(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let gone = a.join("gone.txt");
    std::fs::write(&gone, "y").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "gone.txt");
    run_command(cx, window, "Set Modified Date");
    std::fs::remove_file(&gone).unwrap();
    set_to(cx, window, &ws, "2026-12-02");

    assert_eq!(dialog_kind_of(cx, &ws), None);
    let note = notice_of(cx, &ws, 0).unwrap();
    assert!(note.contains("gone.txt"), "{note}");
    assert!(note.contains("could not be changed"), "{note}");
}

#[gpui_kit::test]
fn an_empty_folder_has_no_item_to_set(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::SetDate);
    cx.run_until_parked();
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Select a file or folder first.")
    );
}

#[gpui_kit::test]
fn undo_and_redo_of_a_date_on_two_names_of_one_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let file = a.join("notes.txt");
    let link = a.join("link.txt");
    std::fs::write(&file, "x").unwrap();
    std::fs::hard_link(&file, &link).unwrap();
    age(&file, OLD);
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["notes.txt", "link.txt"]);
    run_command(cx, window, "Set Modified Date");
    let want = parse_local("2026-12-02 14:05:09").unwrap();
    set_to(cx, window, &ws, "2026-12-02 14:05:09");
    assert_eq!(date_of(&link), want);
    let set = Some("Set the date of 2 items.");
    assert_eq!(notice_of(cx, &ws, 0).as_deref(), set);
    run_command(cx, window, "Set Modified Date");
    set_to(cx, window, &ws, "2026-12-02 14:05:09");
    assert_eq!(notice_of(cx, &ws, 0).as_deref(), set);

    send(cx, window, crate::actions::Undo);
    assert_eq!(date_of(&file), at(OLD));
    assert_eq!(date_of(&link), at(OLD));
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Undid Set Modified Date of 1 item.")
    );

    send(cx, window, crate::actions::Redo);
    assert_eq!(date_of(&file), want);
    assert_eq!(date_of(&link), want);
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Redid Set Modified Date of 1 item.")
    );
}
