use super::*;
use crate::pane::hold_next_walk;
use std::sync::atomic::Ordering;

fn rel(parts: &[&str]) -> String {
    parts
        .iter()
        .collect::<PathBuf>()
        .to_string_lossy()
        .into_owned()
}

fn tree() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    for (parts, bytes) in [
        (vec!["photos", "2024", "05", "a.jpg"], 300),
        (vec!["photos", "2024", "06", "b.jpg"], 100),
        (vec!["docs", "c.txt"], 20),
        (vec![".hidden", "h.txt"], 40),
    ] {
        let file = parts.iter().fold(a.clone(), |p, part| p.join(part));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, vec![0u8; bytes]).unwrap();
    }
    (tmp, a, b)
}

fn flat(cx: &mut TestAppContext, window: AnyWindowHandle) {
    run_command(cx, window, "Flat View");
}

fn names(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> {
    row_names(cx, ws)
}

fn sorted(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> {
    let mut all = names(cx, ws);
    all.sort();
    all
}

fn is_flat(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> bool {
    cx.update(|cx| ws.read(cx).pane_at(0).read(cx).is_flat())
}

fn status(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String {
    cx.update(|cx| ws.read(cx).status_text(cx))
}

fn pane_cx<R>(
    cx: &mut TestAppContext,
    ws: &Entity<Workspace>,
    f: impl FnOnce(&mut crate::pane::FilePane, &mut gpui_kit::Context<crate::pane::FilePane>) -> R,
) -> R {
    cx.update(|cx| ws.read(cx).pane_at(0).update(cx, f))
}

fn mark(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>, name: &str) {
    cursor_to(cx, ws, name);
    send(cx, window, crate::actions::ToggleMark);
}

#[gpui_kit::test]
fn every_file_below_the_folder_is_listed_with_the_folder_it_lives_in(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    flat(cx, window);
    assert!(is_flat(cx, &ws));
    let expected = [
        rel(&[".hidden", "h.txt"]),
        rel(&["docs", "c.txt"]),
        "notes.txt".to_string(),
        rel(&["photos", "2024", "05", "a.jpg"]),
        rel(&["photos", "2024", "06", "b.jpg"]),
    ];
    assert_eq!(sorted(cx, &ws), expected);
    bounds_of(cx, window, "flat-folder-head");
    let count = names(cx, &ws).len();
    for ix in 0..count {
        bounds_of(cx, window, leak(format!("flat-folder-{ix}")));
    }
    let folders: Vec<String> = (0..count)
        .map(|ix| cx.update(|cx| ws.read(cx).pane_at(0).read(cx).folder_text(ix)))
        .collect();
    let mut by_name: Vec<(String, String)> = names(cx, &ws).into_iter().zip(folders).collect();
    by_name.sort();
    assert_eq!(
        by_name.iter().map(|(_, f)| f.as_str()).collect::<Vec<_>>(),
        [
            ".hidden".to_string(),
            "docs".to_string(),
            String::new(),
            rel(&["photos", "2024", "05"]),
            rel(&["photos", "2024", "06"]),
        ]
    );
}

#[gpui_kit::test]
fn the_flat_list_has_no_folder_rows(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    flat(cx, window);
    let all_files = cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .read(cx)
            .rows
            .iter()
            .all(|r| !r.is_dir)
    });
    assert!(all_files);
}

#[gpui_kit::test]
fn hidden_folders_are_skipped_while_hidden_files_are_off(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ToggleHidden);
    flat(cx, window);
    assert_eq!(
        sorted(cx, &ws),
        [
            rel(&["docs", "c.txt"]),
            "notes.txt".to_string(),
            rel(&["photos", "2024", "05", "a.jpg"]),
            rel(&["photos", "2024", "06", "b.jpg"]),
        ]
    );
    send(cx, window, crate::actions::ToggleHidden);
    assert!(is_flat(cx, &ws));
    assert!(names(cx, &ws).contains(&rel(&[".hidden", "h.txt"])));
}

#[gpui_kit::test]
fn sorting_by_size_orders_files_across_folders(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ToggleHidden);
    flat(cx, window);
    send(cx, window, crate::actions::SortBySize);
    assert_eq!(
        names(cx, &ws),
        [
            "notes.txt".to_string(),
            rel(&["docs", "c.txt"]),
            rel(&["photos", "2024", "06", "b.jpg"]),
            rel(&["photos", "2024", "05", "a.jpg"]),
        ]
    );
    send(cx, window, crate::actions::SortBySize);
    assert_eq!(names(cx, &ws)[0], rel(&["photos", "2024", "05", "a.jpg"]));
}

#[gpui_kit::test]
fn sorting_by_name_goes_by_the_file_name_not_the_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ToggleHidden);
    flat(cx, window);
    assert_eq!(
        names(cx, &ws),
        [
            rel(&["photos", "2024", "05", "a.jpg"]),
            rel(&["photos", "2024", "06", "b.jpg"]),
            rel(&["docs", "c.txt"]),
            "notes.txt".to_string(),
        ]
    );
}

#[gpui_kit::test]
fn copying_rows_from_different_folders_copies_those_files(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    flat(cx, window);
    mark(cx, window, &ws, &rel(&["photos", "2024", "05", "a.jpg"]));
    mark(cx, window, &ws, &rel(&["docs", "c.txt"]));
    send(cx, window, crate::actions::CopyToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    let mut copied: Vec<String> = std::fs::read_dir(&b)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    copied.sort();
    assert_eq!(copied, ["a.jpg", "c.txt"]);
    assert_eq!(std::fs::metadata(b.join("a.jpg")).unwrap().len(), 300);
    assert!(a.join("docs").join("c.txt").is_file());
    assert!(is_flat(cx, &ws));
}

#[gpui_kit::test]
fn moving_a_row_takes_the_file_out_of_its_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    flat(cx, window);
    cursor_to(cx, &ws, &rel(&["docs", "c.txt"]));
    send(cx, window, crate::actions::MoveToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    assert!(b.join("c.txt").is_file());
    assert!(!a.join("docs").join("c.txt").exists());
    assert!(!names(cx, &ws).contains(&rel(&["docs", "c.txt"])));
}

#[gpui_kit::test]
fn deleting_a_row_removes_that_file_and_keeps_the_rest(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    flat(cx, window);
    let victim = rel(&["docs", "c.txt"]);
    cursor_to(cx, &ws, &victim);
    send(cx, window, crate::actions::DeletePermanently);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    assert!(!a.join("docs").join("c.txt").exists());
    assert!(is_flat(cx, &ws));
    let left = names(cx, &ws);
    assert_eq!(left.len(), 4);
    assert!(!left.contains(&victim));
    assert!(a.join("notes.txt").is_file());
}

#[gpui_kit::test]
fn deleting_the_last_file_leaves_an_empty_flat_list(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    flat(cx, window);
    assert_eq!(names(cx, &ws), ["notes.txt"]);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::DeletePermanently);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    assert!(names(cx, &ws).is_empty());
    assert!(is_flat(cx, &ws));
}

#[gpui_kit::test]
fn renaming_a_row_renames_the_file_inside_its_own_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    flat(cx, window);
    cursor_to(cx, &ws, &rel(&["photos", "2024", "05", "a.jpg"]));
    send(cx, window, crate::actions::RenameItem);
    assert_eq!(dialog_text(cx, &ws), "a.jpg");
    type_into_dialog(cx, window, &ws, "z.jpg");
    click(cx, window, "dialog-Rename");
    cx.run_until_parked();
    let folder = a.join("photos").join("2024").join("05");
    assert!(folder.join("z.jpg").is_file());
    assert!(!folder.join("a.jpg").exists());
    assert!(names(cx, &ws).contains(&rel(&["photos", "2024", "05", "z.jpg"])));
    assert!(is_flat(cx, &ws));
}

#[gpui_kit::test]
fn quick_view_opens_on_a_file_from_a_subfolder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    flat(cx, window);
    cursor_to(cx, &ws, &rel(&["docs", "c.txt"]));
    send(cx, window, crate::actions::QuickLook);
    assert_eq!(overlays(cx, &ws), ["quick"]);
}

#[gpui_kit::test]
fn the_cap_stops_the_list_and_the_status_says_so(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    pane_cx(cx, &ws, |p, _| p.set_flat_cap_for_test(3));
    flat(cx, window);
    assert_eq!(names(cx, &ws).len(), 3);
    assert!(status(cx, &ws).ends_with("Showing the first 3 files."));
}

#[gpui_kit::test]
fn a_walk_in_progress_says_so_and_escape_stops_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    let release = hold_next_walk();
    flat(cx, window);
    assert!(status(cx, &ws).ends_with("Listing files\u{2026}"));
    assert!(names(cx, &ws).is_empty());
    let flag = pane_cx(cx, &ws, |p, _| p.flat_cancel_flag()).unwrap();
    assert!(!flag.load(Ordering::Relaxed));
    send(cx, window, crate::actions::StopListing);
    assert!(flag.load(Ordering::Relaxed));
    assert!(status(cx, &ws).ends_with("Listing stopped."));
    let _ = release.send(());
    cx.run_until_parked();
    assert!(names(cx, &ws).is_empty());
    assert!(is_flat(cx, &ws));
}

#[gpui_kit::test]
fn escape_does_nothing_when_no_walk_is_running(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::StopListing);
    assert!(!is_flat(cx, &ws));
    flat(cx, window);
    let before = names(cx, &ws);
    send(cx, window, crate::actions::StopListing);
    assert_eq!(names(cx, &ws), before);
    assert!(!status(cx, &ws).contains("stopped"));
}

#[gpui_kit::test]
fn rows_from_a_big_tree_arrive_in_batches(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    for dir in ["one", "two"] {
        std::fs::create_dir_all(a.join(dir)).unwrap();
        for i in 0..700 {
            std::fs::write(a.join(dir).join(format!("f{i:04}.bin")), "").unwrap();
        }
    }
    let (window, ws) = open(cx, &a, &b);
    flat(cx, window);
    assert_eq!(names(cx, &ws).len(), 1401);
    assert!(status(cx, &ws).starts_with("1401 items"));
}

#[gpui_kit::test]
fn leaving_the_folder_cancels_the_walk_and_returns_the_normal_list(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    let release = hold_next_walk();
    flat(cx, window);
    let flag = pane_cx(cx, &ws, |p, _| p.flat_cancel_flag()).unwrap();
    navigate_pane(cx, &ws, 0, b.clone());
    assert!(flag.load(Ordering::Relaxed));
    assert!(!is_flat(cx, &ws));
    let _ = release.send(());
    cx.run_until_parked();
    assert!(names(cx, &ws).is_empty());
    navigate_pane(cx, &ws, 0, a.clone());
    assert_eq!(
        names(cx, &ws),
        [".hidden", "docs", "photos", "notes.txt"].map(String::from)
    );
}

#[gpui_kit::test]
fn turning_the_view_off_returns_the_normal_list(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    let normal = names(cx, &ws);
    flat(cx, window);
    assert_ne!(names(cx, &ws), normal);
    flat(cx, window);
    assert!(!is_flat(cx, &ws));
    assert_eq!(names(cx, &ws), normal);
    assert_eq!(pane_path(cx, &ws, 0), a);
}

#[gpui_kit::test]
fn the_flag_belongs_to_one_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    flat(cx, window);
    assert!(cx.update(|cx| !ws.read(cx).pane_at(1).read(cx).is_flat()));
}

#[gpui_kit::test]
fn the_toolbar_button_and_the_view_menu_toggle_it(cx: &mut TestAppContext) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "btn-flat");
    assert!(is_flat(cx, &ws));
    click(cx, window, "btn-flat");
    assert!(!is_flat(cx, &ws));
    click(cx, window, "tool-more");
    click(cx, window, "menu-Flat View");
    assert!(is_flat(cx, &ws));
    click(cx, window, "tool-more");
    click(cx, window, "menu-Flat View");
    assert!(!is_flat(cx, &ws));
}

#[gpui_kit::test]
fn a_zip_cannot_be_flattened(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let zip = a.join("bundle.zip");
    make_zip(&zip);
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, zip);
    flat(cx, window);
    assert!(!is_flat(cx, &ws));
    assert_eq!(
        status(cx, &ws),
        "Flat View works on folders on this computer."
    );
}

#[gpui_kit::test]
fn column_view_gives_way_to_the_list_and_comes_back(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ViewColumns);
    let view = |cx: &mut TestAppContext| cx.update(|cx| ws.read(cx).pane_at(0).read(cx).view);
    assert_eq!(view(cx), ViewMode::Columns);
    flat(cx, window);
    assert_eq!(view(cx), ViewMode::List);
    flat(cx, window);
    assert_eq!(view(cx), ViewMode::Columns);
}

#[gpui_kit::test]
fn files_with_the_same_name_in_two_folders_are_marked_apart(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    for dir in ["x", "y"] {
        std::fs::create_dir_all(a.join(dir)).unwrap();
        std::fs::write(a.join(dir).join("same.txt"), dir).unwrap();
    }
    let (window, ws) = open(cx, &a, &b);
    flat(cx, window);
    mark(cx, window, &ws, &rel(&["y", "same.txt"]));
    let targets = cx.update(|cx| ws.read(cx).pane_at(0).read(cx).targets());
    assert_eq!(targets, [a.join("y").join("same.txt")]);
}

#[gpui_kit::test]
fn a_walk_of_many_batches_is_applied_in_a_few_rearranges(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir_all(a.join("many")).unwrap();
    for i in 0..2600 {
        std::fs::write(a.join("many").join(format!("f{i:04}.bin")), "").unwrap();
    }
    let (window, ws) = open(cx, &a, &b);
    pane_cx(cx, &ws, |p, _| {
        p.set_flat_throttle_for_test(Duration::from_millis(150))
    });
    flat(cx, window);
    let applies =
        |cx: &mut TestAppContext| cx.update(|cx| ws.read(cx).pane_at(0).read(cx).flat_applies());
    assert_eq!(applies(cx), 1);
    assert_eq!(names(cx, &ws).len(), 2601);
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    assert_eq!(applies(cx), 1);
    assert!(!status(cx, &ws).contains("Listing"));
}
