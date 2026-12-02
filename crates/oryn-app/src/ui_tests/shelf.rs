use super::*;
use gpui_kit::{ExternalPaths, FileDropEvent};

fn three_folders() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    let c = tmp.path().join("c");
    std::fs::create_dir_all(&c).unwrap();
    std::fs::write(b.join("other.txt"), "other bytes").unwrap();
    (tmp, a, b, c)
}

fn shelf_items(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<PathBuf> {
    cx.update(|cx| ws.read(cx).shelf_items_for_test())
}

fn saved_shelf() -> Vec<PathBuf> {
    oryn_core::shelf::Shelf::load_from(&data_dir().join("shelf.json")).items
}

fn shelve(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    folder: &Path,
    name: &str,
) {
    navigate_pane(cx, ws, 0, folder.to_path_buf());
    cursor_to(cx, ws, name);
    run_command(cx, window, "Add to Shelf");
}

fn shelve_with_menu(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    folder: &Path,
    name: &str,
) {
    navigate_pane(cx, ws, 0, folder.to_path_buf());
    cursor_to(cx, ws, name);
    send(cx, window, crate::actions::OpenContextMenu);
    assert!(cx.update(|cx| ws.read(cx).menu_has("Add to Shelf")));
    click(cx, window, "menu-Add to Shelf");
}

fn show_shelf(cx: &mut TestAppContext, window: AnyWindowHandle) {
    run_command(cx, window, "Show or Hide Shelf");
    bounds_of(cx, window, "shelf-panel");
}

fn finish_jobs(cx: &mut TestAppContext, ws: &Entity<Workspace>) {
    let mut idle = false;
    for _ in 0..1000 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
        idle = running(cx, ws) == 0 && waiting(cx, ws).is_empty();
        if idle {
            break;
        }
    }
    assert!(idle, "the job never finished");
}

fn running(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> usize {
    cx.update(|cx| ws.read(cx).running_for_test())
}

fn waiting(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> {
    cx.update(|cx| ws.read(cx).waiting_for_test())
}

fn confirm_and_finish(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>) {
    dispatch_now(cx, window, crate::actions::ConfirmPrompt);
    finish_jobs(cx, ws);
}

fn drag_between(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    from: Point<gpui_kit::Pixels>,
    to: Point<gpui_kit::Pixels>,
    modifiers: Modifiers,
) {
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_move(from, None, modifiers);
    v.simulate_event(MouseDownEvent {
        position: from,
        modifiers,
        button: MouseButton::Left,
        click_count: 1,
        first_mouse: false,
    });
    v.simulate_mouse_move(
        from + Point::new(px(6.0), px(0.0)),
        MouseButton::Left,
        modifiers,
    );
    v.simulate_mouse_move(to, MouseButton::Left, modifiers);
    v.simulate_event(MouseUpEvent {
        position: to,
        modifiers,
        button: MouseButton::Left,
        click_count: 1,
    });
    v.run_until_parked();
}

#[gpui_kit::test]
fn files_from_two_folders_are_copied_to_a_third_with_one_command_and_stay_on_the_shelf(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b, c) = three_folders();
    std::fs::create_dir_all(a.join("docs")).unwrap();
    std::fs::write(a.join("docs/inner.txt"), "inner bytes").unwrap();
    let (window, ws) = open(cx, &a, &b);

    shelve(cx, window, &ws, &a, "notes.txt");
    shelve(cx, window, &ws, &a, "docs");
    shelve_with_menu(cx, window, &ws, &b, "other.txt");
    show_shelf(cx, window);
    assert_eq!(
        shelf_items(cx, &ws),
        [a.join("notes.txt"), a.join("docs"), b.join("other.txt")]
    );
    assert_eq!(saved_shelf(), shelf_items(cx, &ws));

    navigate_pane(cx, &ws, 0, c.clone());
    click(cx, window, "shelf-copy");
    confirm_and_finish(cx, window, &ws);

    assert_eq!(std::fs::read(c.join("notes.txt")).unwrap(), b"hello");
    assert_eq!(std::fs::read(c.join("other.txt")).unwrap(), b"other bytes");
    assert_eq!(
        std::fs::read(c.join("docs/inner.txt")).unwrap(),
        b"inner bytes"
    );
    assert!(a.join("notes.txt").exists());
    assert!(b.join("other.txt").exists());
    assert_eq!(shelf_items(cx, &ws).len(), 3);
}

#[gpui_kit::test]
fn the_palette_copy_command_copies_the_shelf_into_the_active_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, c) = three_folders();
    let (window, ws) = open(cx, &a, &b);
    shelve(cx, window, &ws, &b, "other.txt");
    navigate_pane(cx, &ws, 0, c.clone());
    run_command(cx, window, "Copy Shelf Here");
    confirm_and_finish(cx, window, &ws);
    assert!(c.join("other.txt").exists());
    assert!(b.join("other.txt").exists());
}

#[gpui_kit::test]
fn move_here_empties_the_sources_and_the_shelf_but_keeps_what_was_not_moved(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b, c) = three_folders();
    std::fs::write(a.join("ghost.txt"), "ghost").unwrap();
    let (window, ws) = open(cx, &a, &b);
    shelve(cx, window, &ws, &a, "ghost.txt");
    shelve(cx, window, &ws, &a, "notes.txt");
    shelve(cx, window, &ws, &b, "other.txt");
    std::fs::remove_file(a.join("ghost.txt")).unwrap();
    show_shelf(cx, window);

    navigate_pane(cx, &ws, 0, c.clone());
    click(cx, window, "shelf-move");
    confirm_and_finish(cx, window, &ws);

    assert!(!a.join("notes.txt").exists());
    assert!(!b.join("other.txt").exists());
    assert_eq!(std::fs::read(c.join("notes.txt")).unwrap(), b"hello");
    assert_eq!(std::fs::read(c.join("other.txt")).unwrap(), b"other bytes");
    assert_eq!(shelf_items(cx, &ws), [a.join("ghost.txt")]);
    assert_eq!(saved_shelf(), [a.join("ghost.txt")]);

    click(cx, window, "shelf-clear");
    assert!(shelf_items(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn a_removed_source_is_shown_as_missing_and_is_skipped_by_copy(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, c) = three_folders();
    let (window, ws) = open(cx, &a, &b);
    shelve(cx, window, &ws, &a, "notes.txt");
    shelve(cx, window, &ws, &b, "other.txt");
    show_shelf(cx, window);
    let mut v = VisualTestContext::from_window(window, cx);
    assert!(v.debug_bounds("shelf-missing-0").is_none());

    std::fs::remove_file(a.join("notes.txt")).unwrap();
    bounds_of(cx, window, "shelf-missing-0");
    let mut v = VisualTestContext::from_window(window, cx);
    assert!(v.debug_bounds("shelf-missing-1").is_none());

    navigate_pane(cx, &ws, 0, c.clone());
    click(cx, window, "shelf-copy");
    confirm_and_finish(cx, window, &ws);
    assert!(!c.join("notes.txt").exists());
    assert!(c.join("other.txt").exists());
    assert_eq!(shelf_items(cx, &ws).len(), 2);
}

#[gpui_kit::test]
fn an_empty_shelf_shows_a_hint_and_has_nothing_to_transfer(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _c) = three_folders();
    let (window, ws) = open(cx, &a, &b);
    show_shelf(cx, window);
    let nothing = Some("Nothing on the Shelf to transfer.");
    click(cx, window, "shelf-copy");
    assert_eq!(pane_notice(cx, &ws).as_deref(), nothing);
    assert!(!overlays(cx, &ws).contains(&"dialog"));
    run_command(cx, window, "Move Shelf Here");
    assert_eq!(pane_notice(cx, &ws).as_deref(), nothing);
    assert!(!overlays(cx, &ws).contains(&"dialog"));
    run_command(cx, window, "Show or Hide Shelf");
    let mut v = VisualTestContext::from_window(window, cx);
    assert!(v.debug_bounds("shelf-panel").is_none());
}

#[gpui_kit::test]
fn one_item_is_removed_and_reveal_opens_its_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, c) = three_folders();
    let (window, ws) = open(cx, &a, &b);
    shelve(cx, window, &ws, &a, "notes.txt");
    shelve(cx, window, &ws, &b, "other.txt");
    show_shelf(cx, window);
    navigate_pane(cx, &ws, 0, c);

    click(cx, window, "shelf-reveal-1");
    settle(cx, &ws, 0);
    assert_eq!(pane_path(cx, &ws, 0), b);
    assert_eq!(cursor_name(cx, &ws), "other.txt");

    click(cx, window, "shelf-remove-0");
    assert_eq!(shelf_items(cx, &ws), [b.join("other.txt")]);
    assert_eq!(saved_shelf(), [b.join("other.txt")]);
}

#[gpui_kit::test]
fn the_shelf_is_still_there_after_a_restart(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _c) = three_folders();
    let (window, ws) = open(cx, &a, &b);
    shelve(cx, window, &ws, &a, "notes.txt");
    shelve_with_menu(cx, window, &ws, &b, "other.txt");
    drop(ws);

    let (window, ws) = open(cx, &a, &b);
    assert_eq!(
        shelf_items(cx, &ws),
        [a.join("notes.txt"), b.join("other.txt")]
    );
    show_shelf(cx, window);
    bounds_of(cx, window, "shelf-row-1");
}

#[gpui_kit::test]
fn the_toolbar_button_and_the_shortcut_toggle_the_shelf(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _c) = three_folders();
    let (window, _ws) = open(cx, &a, &b);
    click(cx, window, "btn-shelf");
    bounds_of(cx, window, "shelf-panel");
    click(cx, window, "btn-shelf");
    let mut v = VisualTestContext::from_window(window, cx);
    assert!(v.debug_bounds("shelf-panel").is_none());
    v.simulate_keystrokes(crate::actions::sec("shift-e"));
    bounds_of(cx, window, "shelf-panel");
}

#[gpui_kit::test]
fn dropping_a_dragged_file_on_the_shelf_adds_it_once(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _c) = three_folders();
    let (window, ws) = open(cx, &a, &b);
    show_shelf(cx, window);
    let panel = bounds_of(cx, window, "shelf-panel").center();
    let row = bounds_of(cx, window, "row-notes.txt").center();

    drag_between(cx, window, row, panel, Modifiers::none());
    assert_eq!(shelf_items(cx, &ws), [a.join("notes.txt")]);
    assert_eq!(
        pane_notice(cx, &ws).as_deref(),
        Some("Added 1 item to the Shelf.")
    );

    drag_between(cx, window, row, panel, Modifiers::none());
    assert_eq!(shelf_items(cx, &ws), [a.join("notes.txt")]);
    assert_eq!(
        pane_notice(cx, &ws).as_deref(),
        Some("Already on the Shelf.")
    );
}

#[gpui_kit::test]
fn files_dropped_from_another_app_are_added(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _c) = three_folders();
    let (window, ws) = open(cx, &a, &b);
    show_shelf(cx, window);
    let at = bounds_of(cx, window, "shelf-panel").center();
    let outside = b.join("other.txt");
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_event(FileDropEvent::Entered {
        position: at,
        paths: ExternalPaths([outside.clone()].into_iter().collect()),
    });
    v.simulate_event(FileDropEvent::Submit { position: at });
    v.run_until_parked();
    assert_eq!(shelf_items(cx, &ws), [outside]);
}

#[gpui_kit::test]
fn dragging_a_shelf_row_onto_a_folder_in_a_pane_copies_it_there(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _c) = three_folders();
    std::fs::create_dir_all(a.join("dest")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    shelve(cx, window, &ws, &b, "other.txt");
    navigate_pane(cx, &ws, 0, a.clone());
    show_shelf(cx, window);
    let row = bounds_of(cx, window, "shelf-row-0").center();
    let target = bounds_of(cx, window, "row-dest").center();

    drag_between(cx, window, row, target, Modifiers::none());
    finish_jobs(cx, &ws);

    assert_eq!(
        std::fs::read(a.join("dest/other.txt")).unwrap(),
        b"other bytes"
    );
    assert!(b.join("other.txt").exists());
    assert_eq!(shelf_items(cx, &ws), [b.join("other.txt")]);
}

#[gpui_kit::test]
fn a_shelf_row_dragged_out_of_the_window_hands_its_real_path_to_the_system(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b, _c) = three_folders();
    std::fs::create_dir_all(a.join("docs")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    shelve(cx, window, &ws, &b, "other.txt");
    show_shelf(cx, window);
    let row = bounds_of(cx, window, "shelf-row-0").center();
    drag_between(
        cx,
        window,
        row,
        Point::new(px(-1.0), px(20.0)),
        Modifiers::none(),
    );
    assert_eq!(shelf_items(cx, &ws), [b.join("other.txt")]);

    let file = crate::workspace::offered_files(&b.join("other.txt"));
    let folder = crate::workspace::offered_files(&a.join("docs"));
    let gpui_kit::ExternalDragPayload::Files(file) = file;
    let gpui_kit::ExternalDragPayload::Files(folder) = folder;
    assert_eq!(file.entries(), [(b.join("other.txt"), false)]);
    assert_eq!(folder.entries(), [(a.join("docs"), true)]);
}

#[gpui_kit::test]
fn adding_needs_a_selection_and_refuses_archive_members(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, c) = three_folders();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, c);
    run_command(cx, window, "Add to Shelf");
    assert_eq!(
        pane_notice(cx, &ws).as_deref(),
        Some("Select a file or folder first.")
    );

    navigate_pane(cx, &ws, 0, a.clone());
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::CompressZip);
    finish_jobs(cx, &ws);
    let member = a.join("notes.zip").join("notes.txt");
    cx.update(|cx| ws.update(cx, |w, cx| w.shelf_add(vec![member], cx)));
    assert_eq!(
        pane_notice(cx, &ws).as_deref(),
        Some("Items inside archives and servers can't go on the Shelf.")
    );
    assert!(shelf_items(cx, &ws).is_empty());
}
