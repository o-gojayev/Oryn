use super::*;
use crate::actions::*;

fn keys(cx: &mut TestAppContext, window: AnyWindowHandle, keystrokes: &str) {
    VisualTestContext::from_window(window, cx).simulate_keystrokes(keystrokes);
    cx.run_until_parked();
}

fn entry(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Option<(String, bool)> {
    cx.update(|cx| ws.read(cx).pane_at(0).read(cx).cursor_entry())
}

fn picked(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String {
    entry(cx, ws).map(|e| e.0).unwrap_or_default()
}

fn tree() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    std::fs::create_dir_all(a.join("alpha").join("sub")).unwrap();
    std::fs::write(a.join("alpha").join("a1.txt"), "one").unwrap();
    std::fs::write(a.join("alpha").join("sub").join("inner.txt"), "in").unwrap();
    std::fs::create_dir_all(a.join("beta")).unwrap();
    std::fs::write(a.join("zeta.txt"), "z").unwrap();
    (tmp, a, b)
}

fn in_columns(cx: &mut TestAppContext, a: &Path, b: &Path) -> (AnyWindowHandle, Entity<Workspace>) {
    let (window, ws) = open(cx, a, b);
    send(cx, window, ViewColumns);
    frame(cx, window);
    (window, ws)
}

#[gpui_kit::test]
fn columns_walk_with_arrows_home_end_and_page_keys(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = in_columns(cx, &a, &b);
    let names = row_names(cx, &ws);
    let last = names.last().unwrap().clone();
    keys(cx, window, "home");
    assert_eq!(picked(cx, &ws), names[0]);
    keys(cx, window, "down");
    assert_eq!(picked(cx, &ws), names[1]);
    keys(cx, window, "up");
    assert_eq!(picked(cx, &ws), names[0]);
    keys(cx, window, "end");
    assert_eq!(picked(cx, &ws), last);
    keys(cx, window, "pageup");
    assert_eq!(picked(cx, &ws), names[0]);
    keys(cx, window, "pagedown");
    assert_eq!(picked(cx, &ws), last);
}

#[gpui_kit::test]
fn columns_right_enters_the_child_and_left_comes_back(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = in_columns(cx, &a, &b);
    cursor_to(cx, &ws, "alpha");
    click(cx, window, "col-0-alpha");
    assert_eq!(picked(cx, &ws), "alpha");
    keys(cx, window, "right");
    let inside = picked(cx, &ws);
    assert!(["a1.txt", "sub"].contains(&inside.as_str()), "{inside}");
    keys(cx, window, "left");
    assert_eq!(picked(cx, &ws), "alpha");
    click(cx, window, "col-0-zeta.txt");
    keys(cx, window, "right");
    assert_eq!(picked(cx, &ws), "zeta.txt");
}

#[gpui_kit::test]
fn columns_left_at_the_first_column_goes_to_the_parent(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = in_columns(cx, &a, &b);
    keys(cx, window, "left");
    assert_eq!(
        pane_path(cx, &ws, 0),
        a.parent().unwrap().to_path_buf(),
        "left in the first column goes up"
    );
}

#[gpui_kit::test]
fn columns_enter_opens_a_folder_and_a_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = in_columns(cx, &a, &b);
    click(cx, window, "col-0-alpha");
    keys(cx, window, "enter");
    assert_eq!(pane_path(cx, &ws, 0), a.join("alpha"));
    send(cx, window, ViewColumns);
    frame(cx, window);
    click(cx, window, "col-0-a1.txt");
    keys(cx, window, "enter");
    assert!(
        crate::opener::OPENED
            .lock()
            .contains(&a.join("alpha").join("a1.txt"))
    );
    assert_eq!(pane_path(cx, &ws, 0), a.join("alpha"));
}

#[gpui_kit::test]
fn columns_double_click_opens_a_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = in_columns(cx, &a, &b);
    double_click(cx, window, "col-0-alpha");
    assert_eq!(pane_path(cx, &ws, 0), a.join("alpha"));
}

#[gpui_kit::test]
fn columns_right_click_selects_the_item_and_opens_its_menu(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = in_columns(cx, &a, &b);
    let at = bounds_of(cx, window, "col-0-beta").center();
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    v.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    v.run_until_parked();
    assert_eq!(picked(cx, &ws), "beta");
    assert!(cx.update(|cx| ws.read(cx).menu_has("Open in New Tab")));
}

#[gpui_kit::test]
fn columns_in_an_empty_folder_ignore_the_keys(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = in_columns(cx, &a, &b);
    navigate_pane(cx, &ws, 0, a.join("beta"));
    send(cx, window, ViewColumns);
    frame(cx, window);
    for key in [
        "home", "end", "down", "up", "pagedown", "pageup", "right", "enter",
    ] {
        keys(cx, window, key);
        assert_eq!(entry(cx, &ws), None, "{key}");
        assert_eq!(pane_path(cx, &ws, 0), a.join("beta"), "{key}");
    }
}

#[gpui_kit::test]
fn columns_open_the_computer_root(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = in_columns(cx, &a, &b);
    navigate_pane(cx, &ws, 0, PathBuf::from(std::path::MAIN_SEPARATOR_STR));
    send(cx, window, ViewColumns);
    frame(cx, window);
    assert!(!row_names(cx, &ws).is_empty());
    bounds_of(cx, window, "column-0");
}

#[gpui_kit::test]
fn quick_view_steps_through_columns_with_the_arrows(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = in_columns(cx, &a, &b);
    click(cx, window, "col-0-zeta.txt");
    send(cx, window, QuickLook);
    assert_eq!(overlays(cx, &ws), ["quick"]);
    keys(cx, window, "up");
    assert_ne!(picked(cx, &ws), "zeta.txt");
    keys(cx, window, "down");
    assert_eq!(picked(cx, &ws), "zeta.txt");
}

#[gpui_kit::test]
fn the_bench_walks_the_listing_on_each_frame(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    for i in 0..400 {
        std::fs::write(a.join(format!("f{i:03}.txt")), "x").unwrap();
    }
    let (window, ws) = open(cx, &a, &b);
    cx.update(|cx| ws.read(cx).pane_at(0).update(cx, |p, cx| p.start_bench(cx)));
    frame(cx, window);
    frame(cx, window);
    let cursor = cx.update(|cx| ws.read(cx).pane_at(0).read(cx).cursor);
    assert!(
        cursor >= 173,
        "the cursor moved by a step per frame: {cursor}"
    );
}

#[gpui_kit::test]
fn a_file_that_cannot_be_extracted_says_so(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    make_zip(&a.join("pack.zip"));
    let (_window, ws) = open(cx, &a, &b);
    let missing = a.join("pack.zip").join("missing.txt");
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.open_file(missing, cx))
    });
    cx.run_until_parked();
    assert_eq!(
        pane_notice(cx, &ws).as_deref(),
        Some("Couldn't open \u{201c}missing.txt\u{201d}.")
    );
}

fn git_of(
    cx: &mut TestAppContext,
    ws: &Entity<Workspace>,
) -> std::collections::BTreeMap<String, char> {
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .read(cx)
            .git
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect()
    })
}

fn repo_tree() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    for file in [
        "docs/readme.md",
        "docs/guide.md",
        "pkg/one.txt",
        "pkg/two.txt",
    ] {
        std::fs::create_dir_all(a.join(file).parent().unwrap()).unwrap();
        std::fs::write(a.join(file), "first\n").unwrap();
    }
    repo_with_first_commit(&a);
    std::fs::write(a.join("docs/readme.md"), "second\n").unwrap();
    std::fs::write(a.join("docs/new.txt"), "new\n").unwrap();
    std::fs::write(a.join("pkg/one.txt"), "second\n").unwrap();
    std::fs::create_dir_all(a.join("fresh")).unwrap();
    std::fs::write(a.join("fresh/x.txt"), "x\n").unwrap();
    std::fs::write(a.join("fresh/y.txt"), "y\n").unwrap();
    (tmp, a, b)
}

#[gpui_kit::test]
fn folders_show_one_git_mark_for_everything_changed_inside(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = repo_tree();
    let (_window, ws) = open(cx, &a, &b);
    let marks = git_of(cx, &ws);
    assert_eq!(
        marks.get("docs"),
        Some(&'M'),
        "a changed and a new file inside"
    );
    assert_eq!(marks.get("pkg"), Some(&'M'));
    assert_eq!(marks.get("fresh"), Some(&'?'), "only new files inside");
    assert_eq!(marks.get("notes.txt"), None);
}

#[gpui_kit::test]
fn a_subfolder_shows_only_its_own_git_marks(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = repo_tree();
    let (_window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, a.join("pkg"));
    assert_eq!(
        git_of(cx, &ws),
        [("one.txt".to_string(), 'M')].into_iter().collect()
    );
    navigate_pane(cx, &ws, 0, a.join("docs"));
    assert_eq!(
        git_of(cx, &ws),
        [("new.txt".to_string(), '?'), ("readme.md".to_string(), 'M')]
            .into_iter()
            .collect()
    );
}

#[gpui_kit::test]
fn a_folder_that_is_all_new_marks_each_file_inside(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = repo_tree();
    let (_window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, a.join("fresh"));
    assert_eq!(
        git_of(cx, &ws),
        [("x.txt".to_string(), '?'), ("y.txt".to_string(), '?')]
            .into_iter()
            .collect()
    );
}

#[gpui_kit::test]
fn a_broken_repository_shows_no_git_marks(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = repo_tree();
    std::fs::write(a.join(".git").join("index"), b"not an index").unwrap();
    let (_window, ws) = open(cx, &a, &b);
    assert!(git_of(cx, &ws).is_empty());
    assert!(row_names(cx, &ws).contains(&"docs".to_string()));
}

fn drag_onto_itself(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) {
    let from = bounds_of(cx, window, sel).center();
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_move(from, None, Modifiers::none());
    v.simulate_event(MouseDownEvent {
        position: from,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 1,
        first_mouse: false,
    });
    let to = from + Point::new(px(6.0), px(0.0));
    v.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    v.simulate_event(MouseUpEvent {
        position: to,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 1,
    });
    v.run_until_parked();
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[gpui_kit::test]
fn a_folder_dropped_on_itself_goes_nowhere(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    drag_onto_itself(cx, window, "row-beta");
    assert_eq!(names_in(&a), ["alpha", "beta", "notes.txt", "zeta.txt"]);
    assert!(names_in(&a.join("beta")).is_empty());
    assert_eq!(pane_path(cx, &ws, 0), a);
}

#[gpui_kit::test]
fn list_arrows_stop_at_the_first_row_and_enter_on_dots_goes_up(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    keys(cx, window, "home");
    keys(cx, window, "up");
    assert_eq!(cx.update(|cx| ws.read(cx).pane_at(0).read(cx).cursor), 0);
    keys(cx, window, "enter");
    assert_eq!(pane_path(cx, &ws, 0), a.parent().unwrap().to_path_buf());
}

#[gpui_kit::test]
fn a_pane_without_rows_ignores_the_keys_and_says_no_file_is_under_the_cursor(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, _| p.lose_rows_for_test())
    });
    keys(cx, window, "down");
    keys(cx, window, "end");
    keys(cx, window, "enter");
    assert_eq!(pane_path(cx, &ws, 0), a);
    send(cx, window, SelectByExtension);
    assert_eq!(
        pane_notice(cx, &ws).as_deref(),
        Some("Put the cursor on a file first.")
    );
    send(cx, window, ToggleMark);
    send(cx, window, MarkAll);
}

#[gpui_kit::test]
fn grid_arrows_move_by_a_row_of_tiles(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    for i in 0..60 {
        std::fs::write(a.join(format!("g{i:02}.txt")), "x").unwrap();
    }
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, ViewGrid);
    frame(cx, window);
    frame(cx, window);
    keys(cx, window, "home");
    keys(cx, window, "down");
    let cursor = cx.update(|cx| ws.read(cx).pane_at(0).read(cx).cursor);
    assert!(cursor > 1, "down moves a whole row of tiles: {cursor}");
    keys(cx, window, "up");
    assert_eq!(cx.update(|cx| ws.read(cx).pane_at(0).read(cx).cursor), 0);
}

#[gpui_kit::test]
fn the_inspector_calls_a_file_without_an_extension_a_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    std::fs::write(a.join("Makefile"), "all:").unwrap();
    let (window, ws) = in_columns(cx, &a, &b);
    click(cx, window, "col-0-Makefile");
    assert_eq!(picked(cx, &ws), "Makefile");
    bounds_of(cx, window, "inspector-kind");
}

#[gpui_kit::test]
fn revealing_the_root_does_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (_window, ws) = open(cx, &a, &b);
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.reveal(Path::new("/"), cx))
    });
    cx.run_until_parked();
    assert_eq!(pane_path(cx, &ws, 0), a);
}

#[gpui_kit::test]
fn a_click_on_a_column_that_is_gone_changes_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = in_columns(cx, &a, &b);
    click(cx, window, "col-0-beta");
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.click_column(9, 0, Modifiers::none(), cx))
    });
    assert_eq!(picked(cx, &ws), "beta");
}

#[gpui_kit::test]
fn quick_view_steps_over_folders_in_the_list(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, QuickLook);
    assert_eq!(overlays(cx, &ws), ["quick"]);
    let at = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let pane = ws.read(cx).pane_at(0).read(cx);
            pane.rows[pane.cursor].name.to_string()
        })
    };
    keys(cx, window, "down");
    assert_eq!(at(cx), "zeta.txt");
    keys(cx, window, "down");
    assert_eq!(at(cx), "zeta.txt", "the last file stays");
    keys(cx, window, "up");
    assert_eq!(at(cx), "notes.txt");
    keys(cx, window, "up");
    assert_eq!(
        at(cx),
        "notes.txt",
        "folders and the parent row are skipped"
    );
}

#[gpui_kit::test]
fn columns_without_a_column_ignore_every_key(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = in_columns(cx, &a, &b);
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, _| p.lose_rows_for_test())
    });
    for key in [
        "down",
        "shift-down",
        "home",
        "end",
        "pagedown",
        "right",
        "enter",
        "space",
    ] {
        keys(cx, window, key);
        assert_eq!(entry(cx, &ws), None, "{key}");
        assert_eq!(pane_path(cx, &ws, 0), a, "{key}");
    }
    send(cx, window, ToggleMark);
    send(cx, window, MarkAll);
    assert_eq!(entry(cx, &ws), None);
}

#[gpui_kit::test]
fn columns_left_from_a_file_column_goes_back_one_column(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = in_columns(cx, &a, &b);
    click(cx, window, "col-0-alpha");
    keys(cx, window, "right");
    click(cx, window, "col-1-a1.txt");
    assert_eq!(picked(cx, &ws), "a1.txt");
    keys(cx, window, "left");
    assert_eq!(picked(cx, &ws), "alpha");
    assert_eq!(pane_path(cx, &ws, 0), a);
}

#[gpui_kit::test]
fn the_root_folder_refreshes_without_a_parent_row(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (_window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, PathBuf::from(std::path::MAIN_SEPARATOR_STR));
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.refresh(None, cx))
    });
    cx.run_until_parked();
    let (parent_rows, rows) = cx.update(|cx| {
        let pane = ws.read(cx).pane_at(0).read(cx);
        (
            pane.rows.iter().filter(|r| r.is_parent).count(),
            pane.rows.len(),
        )
    });
    assert_eq!(parent_rows, 0);
    assert!(rows > 0);
}

#[gpui_kit::test]
fn columns_left_after_the_columns_vanish_leaves_nothing_selected(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = in_columns(cx, &a, &b);
    click(cx, window, "col-0-alpha");
    keys(cx, window, "right");
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, _| p.lose_rows_for_test())
    });
    keys(cx, window, "left");
    assert_eq!(entry(cx, &ws), None);
    assert_eq!(pane_path(cx, &ws, 0), a);
}
