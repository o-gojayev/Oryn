use super::*;
use crate::actions::{
    AddBookmark, AddFavorite, NewTab, OpenInNewTab, PinTab, ToggleMark, TogglePanes, ViewColumns,
    ViewGrid,
};
use oryn_core::bookmarks::{Bookmark, Bookmarks};

fn tree() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    for name in ["x", "y", "z"] {
        std::fs::create_dir_all(tmp.path().join(name)).unwrap();
    }
    std::fs::write(tmp.path().join("f.txt"), "hello").unwrap();
    let root = tmp.path().to_path_buf();
    (tmp, root)
}

fn tab_paths(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<PathBuf> {
    cx.update(|cx| ws.read(cx).tab_paths(0, cx))
}

fn tab_at(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> usize {
    cx.update(|cx| ws.read(cx).tab_index(0))
}

fn press(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str, button: MouseButton) {
    let at = bounds_of(cx, window, sel).center();
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, button, Modifiers::none());
    v.simulate_mouse_up(at, button, Modifiers::none());
    v.run_until_parked();
}

fn middle_click(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) {
    press(cx, window, sel, MouseButton::Middle);
}

fn right_click(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) {
    press(cx, window, sel, MouseButton::Right);
}

fn run_palette_command(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) {
    let make = crate::workspace::palette::COMMANDS
        .iter()
        .find(|c| c.1 == label)
        .unwrap()
        .3;
    cx.update_window(window, |_, window, cx| {
        window.dispatch_action(make(), cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
pub(crate) fn middle_click_on_a_folder_opens_a_tab_after_the_current_one(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    let (window, ws) = open(cx, &root, other.path());
    send(cx, window, NewTab);
    click(cx, window, "tab-0");
    middle_click(cx, window, "row-x");
    assert_eq!(
        tab_paths(cx, &ws),
        [root.clone(), root.join("x"), root.clone()]
    );
    assert_eq!(tab_at(cx, &ws), 0);
}

#[gpui_kit::test]
pub(crate) fn middle_click_works_in_the_grid_and_the_columns_views(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    let (window, ws) = open(cx, &root, other.path());
    send(cx, window, ViewGrid);
    middle_click(cx, window, "row-x");
    assert_eq!(tab_paths(cx, &ws), [root.clone(), root.join("x")]);
    let (window, ws) = open(cx, &root, other.path());
    send(cx, window, ViewColumns);
    middle_click(cx, window, "col-0-x");
    assert_eq!(tab_paths(cx, &ws), [root.clone(), root.join("x")]);
}

#[gpui_kit::test]
fn middle_click_on_a_row_that_is_gone_does_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    for (columns, row) in [(false, "row-z"), (true, "col-0-z")] {
        let (window, ws) = open(cx, &root, other.path());
        if columns {
            send(cx, window, ViewColumns);
        }
        let at = bounds_of(cx, window, row).center();
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(at, MouseButton::Middle, Modifiers::none());
        v.run_until_parked();
        cx.update(|cx| {
            let pane = ws.read(cx).pane_at(0);
            pane.update(cx, |p, _| p.lose_rows_for_test());
        });
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_up(at, MouseButton::Middle, Modifiers::none());
        assert_eq!(tab_paths(cx, &ws), std::slice::from_ref(&root));
    }
}

#[gpui_kit::test]
pub(crate) fn middle_click_on_the_parent_row_opens_the_parent(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    std::fs::write(root.join("x").join("inner.txt"), "hi").unwrap();
    let (window, ws) = open(cx, &root, other.path());
    send(cx, window, TogglePanes);
    navigate_pane(cx, &ws, 0, root.join("x"));
    middle_click(cx, window, "row-..");
    assert_eq!(tab_paths(cx, &ws), [root.join("x"), root.clone()]);
    assert_eq!(tab_at(cx, &ws), 0);
}

#[gpui_kit::test]
pub(crate) fn middle_click_on_a_file_opens_nothing_and_selects_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    let (window, ws) = open(cx, &root, other.path());
    middle_click(cx, window, "row-f.txt");
    assert_eq!(tab_paths(cx, &ws), vec![root.clone()]);
    assert!(cx.update(|cx| ws.read(cx).pane_at(0).read(cx).selection.is_empty()));
}

#[gpui_kit::test]
pub(crate) fn the_folder_menu_offers_open_in_new_tab_and_the_file_menu_does_not(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    let (window, ws) = open(cx, &root, other.path());
    right_click(cx, window, "row-x");
    assert!(cx.update(|cx| ws.read(cx).menu_has("Open in New Tab")));
    let (window, ws) = open(cx, &root, other.path());
    right_click(cx, window, "row-f.txt");
    assert!(!cx.update(|cx| ws.read(cx).menu_has("Open in New Tab")));
}

#[gpui_kit::test]
pub(crate) fn open_in_new_tab_switches_to_the_folder_under_the_cursor(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    let (window, ws) = open(cx, &root, other.path());
    cursor_to(cx, &ws, "x");
    send(cx, window, OpenInNewTab);
    assert_eq!(tab_paths(cx, &ws), [root.clone(), root.join("x")]);
    assert_eq!(tab_at(cx, &ws), 1);
}

#[gpui_kit::test]
pub(crate) fn open_in_new_tab_opens_each_marked_folder_in_list_order(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    let (window, ws) = open(cx, &root, other.path());
    for name in ["z", "f.txt", "x"] {
        cursor_to(cx, &ws, name);
        send(cx, window, ToggleMark);
    }
    send(cx, window, OpenInNewTab);
    assert_eq!(
        tab_paths(cx, &ws),
        [root.clone(), root.join("x"), root.join("z")]
    );
    assert_eq!(tab_at(cx, &ws), 1);
}

#[gpui_kit::test]
pub(crate) fn open_in_new_tab_does_nothing_without_a_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    let (window, ws) = open(cx, &root, other.path());
    cursor_to(cx, &ws, "f.txt");
    send(cx, window, OpenInNewTab);
    assert_eq!(tab_paths(cx, &ws), vec![root.clone()]);
}

#[gpui_kit::test]
pub(crate) fn the_palette_opens_the_folder_under_the_cursor_in_a_new_tab(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    let (window, ws) = open(cx, &root, other.path());
    cursor_to(cx, &ws, "y");
    run_palette_command(cx, window, "Open in New Tab");
    assert_eq!(tab_paths(cx, &ws), [root.clone(), root.join("y")]);
    assert_eq!(tab_at(cx, &ws), 1);
}

#[gpui_kit::test]
pub(crate) fn the_palette_opens_nothing_on_a_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    let (window, ws) = open(cx, &root, other.path());
    cursor_to(cx, &ws, "f.txt");
    run_palette_command(cx, window, "Open in New Tab");
    assert_eq!(tab_paths(cx, &ws), vec![root.clone()]);
}

#[gpui_kit::test]
pub(crate) fn middle_click_on_a_favourite_opens_a_background_tab(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    let (window, ws) = open(cx, &root, other.path());
    cursor_to(cx, &ws, "y");
    send(cx, window, AddFavorite);
    let ix = favorites(cx, &ws)
        .iter()
        .position(|p| p == &root.join("y"))
        .unwrap();
    middle_click(cx, window, leak(format!("fav-{ix}")));
    assert_eq!(tab_paths(cx, &ws), [root.clone(), root.join("y")]);
    assert_eq!(tab_at(cx, &ws), 0);
}

#[gpui_kit::test]
pub(crate) fn middle_click_on_a_folder_bookmark_opens_a_background_tab(cx: &mut TestAppContext) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    Bookmarks {
        list: vec![Bookmark {
            name: "Why".into(),
            dir: root.join("y"),
            item: None,
        }],
    }
    .save();
    let (window, ws) = open(cx, &root, other.path());
    middle_click(cx, window, "bookmark-0");
    assert_eq!(tab_paths(cx, &ws), [root.clone(), root.join("y")]);
    assert_eq!(tab_at(cx, &ws), 0);
}

#[gpui_kit::test]
pub(crate) fn middle_click_on_a_drive_opens_a_background_tab(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    let (window, ws) = open(cx, &root, other.path());
    let volume = oryn_core::stats::Volume {
        name: "Two".into(),
        mount: other.path().to_path_buf(),
        total: 100,
        free: 40,
        removable: false,
        network: false,
    };
    cx.update(|cx| ws.update(cx, |w, cx| w.set_volumes_for_test(vec![volume], cx)));
    middle_click(cx, window, "drive-0");
    assert_eq!(
        tab_paths(cx, &ws),
        [root.clone(), other.path().to_path_buf()]
    );
    assert_eq!(tab_at(cx, &ws), 0);
}

#[gpui_kit::test]
pub(crate) fn middle_click_on_a_tab_closes_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    let (window, ws) = open(cx, &root, other.path());
    send(cx, window, NewTab);
    middle_click(cx, window, "tab-1");
    assert_eq!(tab_paths(cx, &ws), vec![root.clone()]);
}

#[gpui_kit::test]
pub(crate) fn middle_click_leaves_a_pinned_tab_and_the_last_tab(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    let (window, ws) = open(cx, &root, other.path());
    send(cx, window, PinTab);
    send(cx, window, NewTab);
    middle_click(cx, window, "tab-pinned-0");
    assert_eq!(tab_paths(cx, &ws).len(), 2);
    middle_click(cx, window, "tab-1");
    assert_eq!(tab_paths(cx, &ws).len(), 1);
}

#[gpui_kit::test]
pub(crate) fn a_new_tab_from_the_middle_click_goes_after_the_pinned_tabs(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    let (window, ws) = open(cx, &root, other.path());
    send(cx, window, PinTab);
    send(cx, window, NewTab);
    navigate_pane(cx, &ws, 0, root.join("y"));
    send(cx, window, PinTab);
    click(cx, window, "tab-pinned-0");
    middle_click(cx, window, "row-x");
    assert_eq!(
        tab_paths(cx, &ws),
        [root.clone(), root.join("y"), root.join("x")]
    );
    assert_eq!(tab_at(cx, &ws), 0);
}

#[gpui_kit::test]
pub(crate) fn a_tab_opened_by_middle_click_gets_the_same_view_as_a_new_tab(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    let (window, ws) = open(cx, &root, other.path());
    send(cx, window, NewTab);
    navigate_pane(cx, &ws, 0, root.join("x"));
    let new_tab = cx.update(|cx| ws.read(cx).tab_pane(0).read(cx).view);
    let (window, ws) = open(cx, &root, other.path());
    middle_click(cx, window, "row-x");
    click(cx, window, "tab-1");
    let middle = cx.update(|cx| ws.read(cx).tab_pane(0).read(cx).view);
    assert_eq!(middle, new_tab);
}

#[gpui_kit::test]
pub(crate) fn open_in_new_tab_in_the_columns_view_uses_the_focused_column(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, root) = tree();
    std::fs::create_dir_all(root.join("x").join("deep")).unwrap();
    std::fs::create_dir_all(root.join("x").join("sub")).unwrap();
    let other = tempfile::tempdir().unwrap();
    let (window, ws) = open(cx, &root, other.path());
    send(cx, window, ViewColumns);
    click(cx, window, "col-0-x");
    click(cx, window, "col-1-deep");
    click_with(cx, window, "col-1-sub", toggle_key());
    send(cx, window, OpenInNewTab);
    assert_eq!(
        tab_paths(cx, &ws),
        [
            root.clone(),
            root.join("x").join("deep"),
            root.join("x").join("sub")
        ]
    );
}

#[gpui_kit::test]
pub(crate) fn middle_click_on_a_bookmark_made_from_a_folder_row_opens_a_background_tab(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    let (window, ws) = open(cx, &root, other.path());
    cursor_to(cx, &ws, "x");
    send(cx, window, AddBookmark);
    type_into_dialog(cx, window, &ws, "Alpha");
    click(cx, window, "dialog-Add");
    middle_click(cx, window, "bookmark-0");
    assert_eq!(tab_paths(cx, &ws), [root.clone(), root.join("x")]);
    assert_eq!(tab_at(cx, &ws), 0);
}

#[gpui_kit::test]
pub(crate) fn middle_click_on_a_bookmark_of_a_file_or_a_gone_folder_opens_nothing(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    Bookmarks {
        list: vec![
            Bookmark {
                name: "Notes".into(),
                dir: root.clone(),
                item: Some("f.txt".into()),
            },
            Bookmark {
                name: "Gone".into(),
                dir: root.join("nope"),
                item: None,
            },
        ],
    }
    .save();
    let (window, ws) = open(cx, &root, other.path());
    middle_click(cx, window, "bookmark-0");
    middle_click(cx, window, "bookmark-1");
    assert_eq!(tab_paths(cx, &ws), vec![root.clone()]);
}

#[gpui_kit::test]
pub(crate) fn a_side_button_opens_and_closes_no_tab(cx: &mut TestAppContext) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    Bookmarks {
        list: vec![Bookmark {
            name: "Why".into(),
            dir: root.join("y"),
            item: None,
        }],
    }
    .save();
    let (window, ws) = open(cx, &root, other.path());
    send(cx, window, NewTab);
    let side = MouseButton::Navigate(gpui_kit::NavigationDirection::Forward);
    for sel in ["row-x", "fav-0", "bookmark-0", "tab-0"] {
        press(cx, window, sel, side);
    }
    send(cx, window, ViewGrid);
    press(cx, window, "row-x", side);
    send(cx, window, ViewColumns);
    press(cx, window, "col-0-x", side);
    assert_eq!(tab_paths(cx, &ws), [root.clone(), root.clone()]);
    assert_eq!(tab_at(cx, &ws), 1);
}

#[gpui_kit::test]
pub(crate) fn the_menu_of_a_marked_folder_offers_open_in_new_tab_while_the_cursor_is_on_a_file(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    let (window, ws) = open(cx, &root, other.path());
    for name in ["x", "z", "f.txt"] {
        cursor_to(cx, &ws, name);
        send(cx, window, ToggleMark);
    }
    cursor_to(cx, &ws, "f.txt");
    right_click(cx, window, "row-x");
    assert!(cx.update(|cx| ws.read(cx).menu_has("Open in New Tab")));
    click(cx, window, "menu-Open in New Tab");
    assert_eq!(
        tab_paths(cx, &ws),
        [root.clone(), root.join("x"), root.join("z")]
    );
}

#[gpui_kit::test]
pub(crate) fn the_menu_has_no_open_in_new_tab_when_only_files_are_marked(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, root) = tree();
    let other = tempfile::tempdir().unwrap();
    let (window, ws) = open(cx, &root, other.path());
    cursor_to(cx, &ws, "f.txt");
    send(cx, window, ToggleMark);
    right_click(cx, window, "row-f.txt");
    assert!(!cx.update(|cx| ws.read(cx).menu_has("Open in New Tab")));
}
