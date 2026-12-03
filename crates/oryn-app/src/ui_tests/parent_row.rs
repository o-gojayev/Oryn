use super::*;
use crate::actions::{MoveDown, MoveUp};

fn docs_folder() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    let docs = a.join("docs");
    std::fs::create_dir(&docs).unwrap();
    std::fs::write(docs.join("one.txt"), "1").unwrap();
    std::fs::write(docs.join("two.txt"), "2").unwrap();
    (tmp, a, b)
}

fn shown(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    frame(cx, window);
    VisualTestContext::from_window(window, cx)
        .debug_bounds(sel)
        .is_some()
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

fn current(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Option<String> {
    cx.update(|cx| {
        let pane = ws.read(cx).pane_at(0);
        let pane = pane.read(cx);
        pane.row_at_cursor().map(|r| r.name.to_string())
    })
}

#[gpui_kit::test]
fn the_list_and_the_grid_have_no_parent_row(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = docs_folder();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, a.join("docs"));
    assert_eq!(row_names(cx, &ws), ["one.txt", "two.txt"]);
    assert!(!shown(cx, window, "row-.."));
    send(cx, window, crate::actions::ViewGrid);
    assert!(!shown(cx, window, "row-.."));
    assert_eq!(row_names(cx, &ws), ["one.txt", "two.txt"]);
}

#[gpui_kit::test]
fn an_opened_folder_has_no_row_current(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = docs_folder();
    let (_window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, a.join("docs"));
    assert_eq!(current(cx, &ws), None);
}

#[gpui_kit::test]
fn the_first_down_makes_the_first_row_current(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = docs_folder();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, a.join("docs"));
    send(cx, window, MoveDown);
    assert_eq!(current(cx, &ws).as_deref(), Some("one.txt"));
}

#[gpui_kit::test]
fn the_first_up_makes_the_last_row_current(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = docs_folder();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, a.join("docs"));
    send(cx, window, MoveUp);
    assert_eq!(current(cx, &ws).as_deref(), Some("two.txt"));
}

#[gpui_kit::test]
fn the_parent_folder_button_backspace_and_alt_up_go_up_with_the_cursor_on_the_folder_left(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = docs_folder();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, a.join("docs"));
    click(cx, window, "tool-up");
    assert_eq!(pane_path(cx, &ws, 0), a);
    assert_eq!(current(cx, &ws).as_deref(), Some("docs"));

    navigate_pane(cx, &ws, 0, a.join("docs"));
    keys(cx, window, "backspace");
    assert_eq!(pane_path(cx, &ws, 0), a);
    assert_eq!(current(cx, &ws).as_deref(), Some("docs"));

    navigate_pane(cx, &ws, 0, a.join("docs"));
    keys(cx, window, "alt-up");
    assert_eq!(pane_path(cx, &ws, 0), a);
    assert_eq!(current(cx, &ws).as_deref(), Some("docs"));
}

#[gpui_kit::test]
fn a_refresh_keeps_the_cursor_on_the_same_name(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = docs_folder();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, a.join("docs"));
    cursor_to(cx, &ws, "two.txt");
    std::fs::write(a.join("docs").join("aaa.txt"), "3").unwrap();
    send(cx, window, crate::actions::RefreshPanes);
    cx.run_until_parked();
    assert_eq!(current(cx, &ws).as_deref(), Some("two.txt"));
}

#[gpui_kit::test]
fn keys_in_an_empty_folder_do_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let empty = a.join("empty");
    std::fs::create_dir(&empty).unwrap();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, empty.clone());
    assert!(row_names(cx, &ws).is_empty());
    assert!(shown(cx, window, "pane-message"));
    keys(cx, window, "enter space");
    send(cx, window, crate::actions::DeleteItems);
    send(cx, window, crate::actions::RenameItem);
    send(cx, window, crate::actions::SetDate);
    cx.run_until_parked();
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(pane_path(cx, &ws, 0), empty);
    assert!(a.join("notes.txt").exists());
}

#[gpui_kit::test]
fn with_nothing_picked_file_actions_do_nothing_to_the_files(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = docs_folder();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, a.join("docs"));
    assert_eq!(current(cx, &ws), None);

    send(cx, window, crate::actions::DeleteItems);
    assert_eq!(dialog_kind_of(cx, &ws), None);
    send(cx, window, crate::actions::RenameItem);
    assert_eq!(dialog_kind_of(cx, &ws), None);
    send(cx, window, crate::actions::SetDate);
    assert_eq!(dialog_kind_of(cx, &ws), None);
    send(cx, window, crate::actions::ToggleMark);
    send(cx, window, crate::actions::OpenEntry);
    send(cx, window, crate::actions::CopyToOther);
    cx.run_until_parked();
    send(cx, window, crate::actions::MoveToOther);
    cx.run_until_parked();

    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(names_in(&a.join("docs")), ["one.txt", "two.txt"]);
    assert!(names_in(&b).is_empty());
    assert_eq!(current(cx, &ws), None);
}

#[gpui_kit::test]
fn down_then_delete_asks_about_the_first_row(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = docs_folder();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, a.join("docs"));
    send(cx, window, MoveDown);
    send(cx, window, crate::actions::DeleteItems);
    assert!(dialog_kind_of(cx, &ws).is_some());
    send(cx, window, crate::actions::CancelPrompt);
    cx.run_until_parked();
    assert_eq!(names_in(&a.join("docs")), ["one.txt", "two.txt"]);
}

#[gpui_kit::test]
fn bookmark_and_favorite_with_nothing_picked_use_the_current_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = docs_folder();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, a.join("docs"));
    send(cx, window, crate::actions::AddBookmark);
    assert_eq!(dialog_text(cx, &ws), "docs");
    send(cx, window, crate::actions::CancelPrompt);
    send(cx, window, crate::actions::AddFavorite);
    cx.run_until_parked();
    assert!(favorites(cx, &ws).contains(&a.join("docs")));
}

#[gpui_kit::test]
fn a_filter_with_no_match_leaves_no_row_and_shows_the_empty_message(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = docs_folder();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, a.join("docs"));
    send(cx, window, crate::actions::FocusSearch);
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_input("zzz");
    v.run_until_parked();
    assert!(row_names(cx, &ws).is_empty());
    assert!(shown(cx, window, "pane-message"));
    assert_eq!(current(cx, &ws), None);
}

#[gpui_kit::test]
fn the_first_left_in_the_grid_makes_the_last_row_current(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("zz.txt"), "z").unwrap();
    let (window, ws) = open(cx, &a, &b);
    settle(cx, &ws, 0);
    send(cx, window, crate::actions::ViewGrid);
    frame(cx, window);
    keys(cx, window, "left");
    let current = cx.update(|cx| {
        let pane = ws.read(cx).pane_at(0).read(cx);
        pane.row_at_cursor().map(|r| r.name.to_string())
    });
    assert_eq!(current.as_deref(), Some("zz.txt"));
}
