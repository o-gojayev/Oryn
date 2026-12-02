use super::*;

const NOTHING_SELECTED: &str = "Select a file or folder first.";
const LABEL: &str = "New Folder with Selection";

fn write_all(dir: &Path, names: &[&str]) {
    for name in names {
        std::fs::write(dir.join(name), name).unwrap();
    }
}

fn mark(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>, names: &[&str]) {
    for name in names {
        cursor_to(cx, ws, name);
        send(cx, window, crate::actions::ToggleMark);
    }
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

const PHOTOS: [&str; 3] = ["IMG_2024_01.jpg", "IMG_2024_02.jpg", "IMG_2024_03.jpg"];

#[gpui_kit::test]
fn three_files_move_into_a_folder_named_from_their_shared_start(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    write_all(&a, &PHOTOS);
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &PHOTOS);
    run_command(cx, window, LABEL);

    assert_eq!(names_in(&a), ["IMG_2024", "notes.txt"]);
    assert_eq!(names_in(&a.join("IMG_2024")), PHOTOS);
    assert_eq!(
        std::fs::read_to_string(a.join("IMG_2024").join(PHOTOS[1])).unwrap(),
        PHOTOS[1]
    );
    assert_eq!(cursor_name(cx, &ws), "IMG_2024");
    assert_eq!(dialog_kind_of(cx, &ws), Some("rename"));
    assert_eq!(dialog_text(cx, &ws), "IMG_2024");
}

#[gpui_kit::test]
fn the_folder_is_named_new_folder_when_nothing_is_shared(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    write_all(&a, &["alpha.txt", "beta.txt"]);
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &["alpha.txt", "beta.txt"]);
    run_command(cx, window, LABEL);

    assert_eq!(names_in(&a), ["New Folder", "notes.txt"]);
    assert_eq!(names_in(&a.join("New Folder")), ["alpha.txt", "beta.txt"]);
    assert_eq!(dialog_text(cx, &ws), "New Folder");
}

#[gpui_kit::test]
fn a_taken_name_gets_a_number(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir(a.join("IMG_2024")).unwrap();
    write_all(&a, &PHOTOS);
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &PHOTOS);
    run_command(cx, window, LABEL);

    assert_eq!(names_in(&a.join("IMG_2024 (2)")), PHOTOS);
    assert!(names_in(&a.join("IMG_2024")).is_empty());
    assert_eq!(cursor_name(cx, &ws), "IMG_2024 (2)");
    assert_eq!(dialog_text(cx, &ws), "IMG_2024 (2)");
}

#[gpui_kit::test]
fn the_cursor_item_is_grouped_when_nothing_is_marked(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::NewFolderWithSelection);

    assert_eq!(names_in(&a), ["notes"]);
    assert_eq!(names_in(&a.join("notes")), ["notes.txt"]);
    assert_eq!(dialog_text(cx, &ws), "notes");
}

#[gpui_kit::test]
fn the_rename_dialog_renames_the_new_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    write_all(&a, &PHOTOS);
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &PHOTOS);
    run_command(cx, window, LABEL);
    type_into_dialog(cx, window, &ws, "Holiday");
    click(cx, window, "dialog-Rename");

    assert_eq!(names_in(&a), ["Holiday", "notes.txt"]);
    assert_eq!(names_in(&a.join("Holiday")), PHOTOS);
}

#[gpui_kit::test]
fn one_undo_restores_the_layout_and_redo_groups_again(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    write_all(&a, &PHOTOS);
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &PHOTOS);
    run_command(cx, window, LABEL);
    send(cx, window, crate::actions::CancelPrompt);

    send(cx, window, crate::actions::Undo);
    assert_eq!(
        names_in(&a),
        [
            "IMG_2024_01.jpg",
            "IMG_2024_02.jpg",
            "IMG_2024_03.jpg",
            "notes.txt"
        ]
    );
    assert_eq!(
        undo_notice(cx, &ws).as_deref(),
        Some("Undid New Folder with Selection \u{201c}IMG_2024\u{201d} (3 items).")
    );

    send(cx, window, crate::actions::Redo);
    assert_eq!(names_in(&a), ["IMG_2024", "notes.txt"]);
    assert_eq!(names_in(&a.join("IMG_2024")), PHOTOS);

    send(cx, window, crate::actions::Undo);
    assert_eq!(names_in(&a).len(), 4);
    assert!(!a.join("IMG_2024").exists());
}

#[gpui_kit::test]
fn a_failed_move_leaves_the_folder_unchanged_and_reports_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    write_all(&a, &PHOTOS);
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &PHOTOS);
    std::fs::remove_file(a.join(PHOTOS[2])).unwrap();
    run_command(cx, window, LABEL);

    assert_eq!(names_in(&a), [PHOTOS[0], PHOTOS[1], "notes.txt"]);
    assert!(
        pane_notice(cx, &ws)
            .unwrap()
            .starts_with("Could not move \u{201c}IMG_2024_03.jpg\u{201d}: ")
    );
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(
        cx.update(|cx| ws.read(cx).undo_label().map(str::to_string)),
        None
    );
}

#[gpui_kit::test]
fn nothing_selected_shows_the_usual_message(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::remove_file(a.join("notes.txt")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, LABEL);

    assert_eq!(pane_notice(cx, &ws).as_deref(), Some(NOTHING_SELECTED));
    assert!(names_in(&a).is_empty());
    assert_eq!(dialog_kind_of(cx, &ws), None);
}

#[gpui_kit::test]
fn it_is_refused_inside_an_archive(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    make_zip(&a.join("bundle.zip"));
    let (window, ws) = open(cx, &a, &b);
    double_click(cx, window, "row-bundle.zip");
    cursor_to(cx, &ws, "top.txt");
    run_command(cx, window, LABEL);

    assert_eq!(pane_notice(cx, &ws).as_deref(), Some(ARCHIVE_REFUSED));
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(names_in(&a), ["bundle.zip", "notes.txt"]);
}

#[gpui_kit::test]
fn the_context_menu_offers_it_on_an_item_but_not_inside_an_archive(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    make_zip(&a.join("bundle.zip"));
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::OpenContextMenu);
    assert!(cx.update(|cx| ws.read(cx).menu_has(LABEL)));
    send(cx, window, crate::actions::CancelPrompt);

    double_click(cx, window, "row-bundle.zip");
    cursor_to(cx, &ws, "top.txt");
    send(cx, window, crate::actions::OpenContextMenu);
    assert!(!cx.update(|cx| ws.read(cx).menu_has(LABEL)));
}

#[gpui_kit::test]
fn the_shortcut_runs_the_command(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    VisualTestContext::from_window(window, cx).simulate_keystrokes(crate::actions::GROUP_KEY);
    cx.run_until_parked();
    assert_eq!(names_in(&a), ["notes"]);
}

#[gpui_kit::test]
fn a_text_filter_is_cleared_so_the_folder_is_under_the_cursor(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    write_all(&a, &PHOTOS);
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &PHOTOS);
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.set_filter(".jpg", cx))
    });
    run_command(cx, window, LABEL);

    assert_eq!(cursor_name(cx, &ws), "IMG_2024");
    assert_eq!(dialog_text(cx, &ws), "IMG_2024");
}

#[gpui_kit::test]
fn a_type_chip_is_cleared_so_the_folder_is_under_the_cursor(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    write_all(&a, &PHOTOS);
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &PHOTOS);
    cx.update(|cx| {
        ws.read(cx).pane_at(0).update(cx, |p, cx| {
            p.toggle_type(oryn_core::file_types::FileType::Images, cx)
        })
    });
    run_command(cx, window, LABEL);

    assert_eq!(cursor_name(cx, &ws), "IMG_2024");
}

#[gpui_kit::test]
fn the_grouping_runs_in_the_background_while_the_workspace_is_busy(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    write_all(&a, &PHOTOS);
    let (window, ws) = open(cx, &a, &b);
    mark(cx, window, &ws, &PHOTOS);
    let release = crate::workspace::hold_next_job();
    run_command(cx, window, LABEL);
    assert!(a.join(PHOTOS[0]).exists());
    assert_eq!(dialog_kind_of(cx, &ws), None);

    send(cx, window, crate::actions::Undo);
    assert_eq!(
        undo_notice(cx, &ws).as_deref(),
        Some("Wait for the current operation to finish.")
    );
    run_command(cx, window, LABEL);
    assert!(a.join(PHOTOS[0]).exists());

    release.send(()).unwrap();
    cx.run_until_parked();
    assert_eq!(names_in(&a.join("IMG_2024")), PHOTOS);
    assert_eq!(dialog_text(cx, &ws), "IMG_2024");
    assert_eq!(cursor_name(cx, &ws), "IMG_2024");
}
