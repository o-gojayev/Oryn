use super::*;

fn can_link(dir: &Path) -> bool {
    let target = dir.join("probe-target");
    std::fs::write(&target, "x").unwrap();
    let probe = dir.join("probe-link");
    let ok = oryn_core::links::make_link(&target, &probe).is_ok();
    let _ = std::fs::remove_file(&probe);
    let _ = std::fs::remove_file(&target);
    ok
}

fn shown(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    frame(cx, window);
    let mut v = VisualTestContext::from_window(window, cx);
    v.debug_bounds(sel).is_some()
}

fn pair() -> Option<(tempfile::TempDir, PathBuf, PathBuf)> {
    let (tmp, a, b) = dirs();
    can_link(tmp.path()).then(|| {
        std::fs::create_dir(a.join("folder")).unwrap();
        std::fs::write(a.join("folder").join("inner.txt"), "in").unwrap();
        (tmp, a, b)
    })
}

fn make_link_of(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    name: &str,
) {
    cursor_to(cx, ws, name);
    run_command(cx, window, "Make Link");
}

fn other_pane_has(cx: &mut TestAppContext, ws: &Entity<Workspace>, name: &str) -> bool {
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(1)
            .read(cx)
            .rows
            .iter()
            .any(|r| r.name.as_ref() == name)
    })
}

#[gpui_kit::test]
fn make_link_puts_links_to_a_file_and_a_folder_in_the_other_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let Some((_t, a, b)) = pair() else { return };
    let (window, ws) = open(cx, &a, &b);

    make_link_of(cx, window, &ws, "notes.txt");
    assert_eq!(notice_of(cx, &ws, 0).as_deref(), Some("Made 1 link"));
    make_link_of(cx, window, &ws, "folder");

    assert_eq!(
        std::fs::read_link(b.join("notes link.txt")).unwrap(),
        a.join("notes.txt")
    );
    assert_eq!(
        std::fs::read_link(b.join("folder link")).unwrap(),
        a.join("folder")
    );
    assert_eq!(
        std::fs::read_to_string(b.join("notes link.txt")).unwrap(),
        "hello"
    );
    assert!(b.join("folder link").join("inner.txt").is_file());
    assert!(other_pane_has(cx, &ws, "notes link.txt"));
    assert!(other_pane_has(cx, &ws, "folder link"));
}

#[gpui_kit::test]
fn a_second_link_to_the_same_item_gets_a_number(cx: &mut TestAppContext) {
    let _serial = serial();
    let Some((_t, a, b)) = pair() else { return };
    let (window, ws) = open(cx, &a, &b);

    make_link_of(cx, window, &ws, "notes.txt");
    make_link_of(cx, window, &ws, "notes.txt");
    make_link_of(cx, window, &ws, "folder");
    make_link_of(cx, window, &ws, "folder");

    for name in ["notes link (2).txt", "folder link (2)"] {
        assert!(b.join(name).symlink_metadata().is_ok(), "{name}");
    }
}

#[gpui_kit::test]
fn several_marked_items_get_one_link_each(cx: &mut TestAppContext) {
    let _serial = serial();
    let Some((_t, a, b)) = pair() else { return };
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::MarkAll);
    run_command(cx, window, "Make Link");

    assert_eq!(notice_of(cx, &ws, 0).as_deref(), Some("Made 2 links"));
    assert!(b.join("folder link").symlink_metadata().is_ok());
    assert!(b.join("notes link.txt").symlink_metadata().is_ok());
}

#[gpui_kit::test]
fn when_both_panes_show_one_folder_the_link_lands_next_to_the_item(cx: &mut TestAppContext) {
    let _serial = serial();
    let Some((_t, a, _b)) = pair() else { return };
    let (window, ws) = open(cx, &a, &a);
    make_link_of(cx, window, &ws, "notes.txt");
    assert_eq!(
        std::fs::read_link(a.join("notes link.txt")).unwrap(),
        a.join("notes.txt")
    );
    assert!(other_pane_has(cx, &ws, "notes link.txt"));
}

#[gpui_kit::test]
fn links_show_a_badge_in_the_list_the_grid_and_columns(cx: &mut TestAppContext) {
    let _serial = serial();
    let Some((_t, a, b)) = pair() else { return };
    let (window, ws) = open(cx, &a, &b);
    make_link_of(cx, window, &ws, "notes.txt");
    send(cx, window, crate::actions::SwitchPane);

    let check = |cx: &mut TestAppContext| {
        assert!(shown(cx, window, "link-badge-notes link.txt"));
        assert!(!shown(cx, window, "link-broken-notes link.txt"));
        assert!(!shown(cx, window, "link-badge-notes.txt"));
    };
    check(cx);
    send(cx, window, crate::actions::ViewGrid);
    check(cx);
    send(cx, window, crate::actions::ViewColumns);
    check(cx);
}

#[gpui_kit::test]
fn show_link_target_lands_on_the_original(cx: &mut TestAppContext) {
    let _serial = serial();
    let Some((_t, a, b)) = pair() else { return };
    let (window, ws) = open(cx, &a, &b);
    make_link_of(cx, window, &ws, "notes.txt");
    send(cx, window, crate::actions::SwitchPane);
    cursor_in(cx, &ws, 1, "notes link.txt");
    run_command(cx, window, "Show Link Target");

    assert_eq!(pane_path(cx, &ws, 1), a);
    let at = cx.update(|cx| ws.read(cx).pane_at(1).read(cx).cursor_entry());
    assert_eq!(at, Some(("notes.txt".to_string(), false)));
}

#[gpui_kit::test]
fn a_link_whose_target_was_deleted_shows_broken_and_says_so(cx: &mut TestAppContext) {
    let _serial = serial();
    let Some((_t, a, b)) = pair() else { return };
    let (window, ws) = open(cx, &a, &b);
    make_link_of(cx, window, &ws, "notes.txt");
    std::fs::remove_file(a.join("notes.txt")).unwrap();
    send(cx, window, crate::actions::RefreshPanes);
    send(cx, window, crate::actions::SwitchPane);

    assert!(shown(cx, window, "link-broken-notes link.txt"));
    assert!(!shown(cx, window, "link-badge-notes link.txt"));
    cursor_in(cx, &ws, 1, "notes link.txt");
    run_command(cx, window, "Show Link Target");
    assert_eq!(
        notice_of(cx, &ws, 1),
        Some(format!(
            "The link target \u{201c}{}\u{201d} is gone.",
            a.join("notes.txt").display()
        ))
    );
    assert_eq!(pane_path(cx, &ws, 1), b);
}

#[gpui_kit::test]
fn show_link_target_on_a_plain_file_says_it_is_not_a_link(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    run_command(cx, window, "Show Link Target");
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("This item is not a link.")
    );
}

#[gpui_kit::test]
fn properties_lists_where_a_link_points(cx: &mut TestAppContext) {
    let _serial = serial();
    let Some((_t, a, b)) = pair() else { return };
    let (window, ws) = open(cx, &a, &b);
    make_link_of(cx, window, &ws, "notes.txt");
    send(cx, window, crate::actions::SwitchPane);
    cursor_in(cx, &ws, 1, "notes link.txt");
    send(cx, window, crate::actions::ShowProperties);
    let row = |cx: &mut TestAppContext| {
        cx.update(|cx| ws.read(cx).dialog_rows())
            .into_iter()
            .find(|(k, _)| k == "Link to")
            .map(|(_, v)| v)
    };
    assert_eq!(row(cx), Some(a.join("notes.txt").display().to_string()));
    click(cx, window, "dialog-Close");

    std::fs::remove_file(a.join("notes.txt")).unwrap();
    send(cx, window, crate::actions::ShowProperties);
    assert_eq!(
        row(cx),
        Some(format!("{} (missing)", a.join("notes.txt").display()))
    );
}

#[gpui_kit::test]
fn undo_removes_the_link_and_keeps_the_target(cx: &mut TestAppContext) {
    let _serial = serial();
    let Some((_t, a, b)) = pair() else { return };
    let (window, ws) = open(cx, &a, &b);
    make_link_of(cx, window, &ws, "folder");
    make_link_of(cx, window, &ws, "notes.txt");
    send(cx, window, crate::actions::Undo);
    send(cx, window, crate::actions::Undo);

    assert!(b.join("notes link.txt").symlink_metadata().is_err());
    assert!(b.join("folder link").symlink_metadata().is_err());
    assert!(a.join("folder").join("inner.txt").is_file());
    assert!(a.join("notes.txt").is_file());

    send(cx, window, crate::actions::Redo);
    assert_eq!(
        std::fs::read_link(b.join("folder link")).unwrap(),
        a.join("folder")
    );
}

#[gpui_kit::test]
fn a_link_that_cannot_be_made_is_reported(cx: &mut TestAppContext) {
    let _serial = serial();
    let Some((_t, a, b)) = pair() else { return };
    let (window, ws) = open(cx, &a, &b);
    std::fs::remove_dir(&b).unwrap();
    make_link_of(cx, window, &ws, "notes.txt");
    let notice = notice_of(cx, &ws, 0).unwrap();
    assert!(notice.starts_with("Could not make the link"), "{notice}");
    assert_eq!(
        cx.update(|cx| ws.read(cx).undo_label().map(str::to_string)),
        None
    );
}

#[gpui_kit::test]
fn a_link_cannot_be_made_inside_an_archive(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let zip = b.join("bundle.zip");
    make_zip(&zip);
    let (window, ws) = open(cx, &a, &zip);
    make_link_of(cx, window, &ws, "notes.txt");
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("The other pane is inside an archive or on a server, so a link can't be made there.")
    );
}

#[gpui_kit::test]
fn the_context_menu_offers_make_link_and_show_link_target_only_on_links(cx: &mut TestAppContext) {
    let _serial = serial();
    let Some((_t, a, b)) = pair() else { return };
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::OpenContextMenu);
    assert!(cx.update(|cx| ws.read(cx).menu_has("Make Link")));
    assert!(!cx.update(|cx| ws.read(cx).menu_has("Show Link Target")));
    click(cx, window, "menu-Make Link");
    assert!(b.join("notes link.txt").symlink_metadata().is_ok());

    send(cx, window, crate::actions::SwitchPane);
    cursor_in(cx, &ws, 1, "notes link.txt");
    send(cx, window, crate::actions::OpenContextMenu);
    click(cx, window, "menu-Show Link Target");
    assert_eq!(pane_path(cx, &ws, 1), a);
}

#[gpui_kit::test]
fn columns_view_offers_show_link_target_on_a_link(cx: &mut TestAppContext) {
    let _serial = serial();
    let Some((_t, a, b)) = pair() else { return };
    let (window, ws) = open(cx, &a, &b);
    make_link_of(cx, window, &ws, "notes.txt");
    send(cx, window, crate::actions::SwitchPane);
    send(cx, window, crate::actions::ViewColumns);
    click(cx, window, "col-0-notes link.txt");
    send(cx, window, crate::actions::OpenContextMenu);
    assert!(cx.update(|cx| ws.read(cx).menu_has("Show Link Target")));
}

#[gpui_kit::test]
fn nothing_happens_without_an_item_and_an_archive_refuses_a_link(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let zip = b.join("bundle.zip");
    make_zip(&zip);
    let (window, ws) = open(cx, &zip, &a);
    run_command(cx, window, "Make Link");
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("This is inside an archive, so it can't be changed. Extract it first.")
    );

    let empty = a.join("empty");
    std::fs::create_dir(&empty).unwrap();
    let (window, ws) = open(cx, &empty, &a);
    for label in ["Make Link", "Show Link Target"] {
        run_command(cx, window, label);
        assert_eq!(
            notice_of(cx, &ws, 0).as_deref(),
            Some("Select a file or folder first.")
        );
    }
}
