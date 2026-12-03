use super::*;

fn trees() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    for root in [&a, &b] {
        std::fs::create_dir_all(root.join("x/y")).unwrap();
    }
    std::fs::create_dir_all(a.join("only")).unwrap();
    (tmp, a, b)
}

fn notice(cx: &mut TestAppContext, ws: &Entity<Workspace>, side: usize) -> Option<String> {
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(side)
            .read(cx)
            .notice
            .as_deref()
            .map(str::to_string)
    })
}

fn drive(
    cx: &mut TestAppContext,
    ws: &Entity<Workspace>,
    side: usize,
    act: impl FnOnce(&mut crate::pane::FilePane, &mut gpui_kit::Context<crate::pane::FilePane>),
) {
    cx.update(|cx| ws.read(cx).pane_at(side).update(cx, act));
    settle(cx, ws, side);
    settle(cx, ws, 1 - side);
}

fn badge(cx: &mut TestAppContext, window: AnyWindowHandle, side: usize) -> bool {
    frame(cx, window);
    let sel = leak(format!("sync-badge-{side}"));
    VisualTestContext::from_window(window, cx)
        .debug_bounds(sel)
        .is_some()
}

#[gpui_kit::test]
fn the_right_pane_follows_enter_up_and_back_in_the_left_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = trees();
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, "Sync Browsing");

    navigate_pane(cx, &ws, 0, a.join("x"));
    settle(cx, &ws, 1);
    assert_eq!(pane_path(cx, &ws, 1), b.join("x"));

    drive(cx, &ws, 0, |p, cx| p.navigate(a.join("x/y"), cx));
    assert_eq!(pane_path(cx, &ws, 1), b.join("x/y"));

    drive(cx, &ws, 0, |p, cx| p.go_parent(cx));
    assert_eq!(pane_path(cx, &ws, 0), a.join("x"));
    assert_eq!(pane_path(cx, &ws, 1), b.join("x"));

    drive(cx, &ws, 0, |p, cx| p.go_back(cx));
    assert_eq!(pane_path(cx, &ws, 0), a.join("x/y"));
    assert_eq!(pane_path(cx, &ws, 1), b.join("x/y"));

    drive(cx, &ws, 0, |p, cx| p.go_forward(cx));
    assert_eq!(
        pane_path(cx, &ws, 1),
        pane_path(cx, &ws, 0)
            .strip_prefix(&a)
            .map(|r| b.join(r))
            .unwrap()
    );

    drive(cx, &ws, 0, |p, cx| p.navigate(a.clone(), cx));
    assert_eq!(pane_path(cx, &ws, 1), b);
}

#[gpui_kit::test]
fn driving_the_right_pane_moves_the_left_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = trees();
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, "Sync Browsing");

    drive(cx, &ws, 1, |p, cx| p.navigate(b.join("x/y"), cx));
    assert_eq!(pane_path(cx, &ws, 0), a.join("x/y"));

    drive(cx, &ws, 1, |p, cx| p.go_parent(cx));
    assert_eq!(pane_path(cx, &ws, 0), a.join("x"));
}

#[gpui_kit::test]
fn a_folder_missing_on_the_other_side_shows_a_notice_and_stays_put(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = trees();
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, "Sync Browsing");

    drive(cx, &ws, 0, |p, cx| p.navigate(a.join("only"), cx));
    assert_eq!(pane_path(cx, &ws, 0), a.join("only"));
    assert_eq!(pane_path(cx, &ws, 1), b);
    assert_eq!(
        notice(cx, &ws, 1).as_deref(),
        Some("No matching folder here")
    );

    drive(cx, &ws, 0, |p, cx| p.navigate(a.join("x"), cx));
    assert_eq!(pane_path(cx, &ws, 1), b.join("x"));
}

#[gpui_kit::test]
fn leaving_the_shared_root_turns_sync_off_on_both_sides(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = trees();
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, "Sync Browsing");
    assert!(badge(cx, window, 0) && badge(cx, window, 1));

    drive(cx, &ws, 0, |p, cx| p.navigate(tmp.path().to_path_buf(), cx));
    let message = "Sync browsing is off: this folder is outside the linked folders.";
    assert_eq!(notice(cx, &ws, 0).as_deref(), Some(message));
    assert_eq!(notice(cx, &ws, 1).as_deref(), Some(message));
    assert!(!badge(cx, window, 0) && !badge(cx, window, 1));

    drive(cx, &ws, 0, |p, cx| p.navigate(a.join("x"), cx));
    assert_eq!(pane_path(cx, &ws, 1), b);
}

#[gpui_kit::test]
fn the_badges_follow_the_toolbar_toggle_and_the_pane_mode(cx: &mut TestAppContext) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, a, b) = trees();
    let (window, ws) = open(cx, &a, &b);
    assert!(!badge(cx, window, 0) && !badge(cx, window, 1));

    click(cx, window, "btn-sync-toggle");
    assert!(badge(cx, window, 0) && badge(cx, window, 1));
    click(cx, window, "btn-sync-toggle");
    assert!(!badge(cx, window, 0) && !badge(cx, window, 1));

    send(cx, window, crate::actions::ToggleSyncBrowsing);
    assert!(badge(cx, window, 0));
    send(cx, window, crate::actions::TogglePanes);
    assert!(!badge(cx, window, 0));
    send(cx, window, crate::actions::TogglePanes);
    assert!(!badge(cx, window, 0) && !badge(cx, window, 1));

    send(cx, window, crate::actions::TogglePanes);
    send(cx, window, crate::actions::ToggleSyncBrowsing);
    assert!(!badge(cx, window, 0));
    assert_eq!(
        notice(cx, &ws, 0).as_deref(),
        Some("Sync browsing needs two panes, both on local folders or both on servers.")
    );
}

#[gpui_kit::test]
fn a_new_tab_while_synced_shows_the_badge(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = trees();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ToggleSyncBrowsing);
    let first = cx.update(|cx| ws.read(cx).pane_at(0));
    send(cx, window, crate::actions::NewTab);
    assert!(badge(cx, window, 0));

    cx.update(|cx| first.update(cx, |p, cx| p.navigate(a.join("x"), cx)));
    cx.run_until_parked();
    for _ in 0..200 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(pane_path(cx, &ws, 1), b);
}

fn status(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String {
    cx.update(|cx| ws.read(cx).status_text(cx))
}

#[gpui_kit::test]
fn the_missing_folder_notice_shows_in_the_status_bar_of_the_active_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = trees();
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, "Sync Browsing");

    drive(cx, &ws, 0, |p, cx| p.navigate(a.join("only"), cx));
    assert_eq!(status(cx, &ws), "No matching folder here");

    drive(cx, &ws, 1, |p, cx| p.navigate(b.join("x"), cx));
    drive(cx, &ws, 1, |p, cx| p.navigate(b.join("x/y"), cx));
    std::fs::create_dir_all(a.join("x/y/z")).unwrap();
    drive(cx, &ws, 0, |p, cx| p.navigate(a.join("x/y/z"), cx));
    assert_eq!(status(cx, &ws), "No matching folder here");
}

#[gpui_kit::test]
fn a_parent_component_in_the_path_counts_as_leaving_the_root(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = trees();
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, "Sync Browsing");
    assert!(badge(cx, window, 0));

    drive(cx, &ws, 0, |p, cx| p.navigate(a.join("x/../only"), cx));
    let message = "Sync browsing is off: this folder is outside the linked folders.";
    assert_eq!(notice(cx, &ws, 1).as_deref(), Some(message));
    assert_eq!(pane_path(cx, &ws, 1), b);
    assert!(!badge(cx, window, 0));
}

#[gpui_kit::test]
fn a_new_target_supersedes_a_follower_load_still_in_flight(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = trees();
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, "Sync Browsing");
    let release = crate::pane::hold_listing(&b.join("x"));

    navigate_pane(cx, &ws, 0, a.join("x"));
    cx.run_until_parked();
    assert!(cx.update(|cx| ws.read(cx).pane_at(1).read(cx).is_loading()));

    navigate_pane(cx, &ws, 0, a.join("x/y"));
    settle(cx, &ws, 1);
    assert_eq!(pane_path(cx, &ws, 1), b.join("x/y"));
    drop(release);
    cx.run_until_parked();
    assert_eq!(pane_path(cx, &ws, 1), b.join("x/y"));
    assert!(cx.update(|cx| ws.read(cx).mirrored.is_none()));
}
