use super::*;
use oryn_core::ui::arrange::ViewMode;

fn look_view(cx: &mut TestAppContext, window: AnyWindowHandle, view: &'static str) {
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(1800.0)));
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-files");
    click(cx, window, view);
}

fn three_folders() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    let c = tmp.path().join("c");
    std::fs::create_dir_all(&c).unwrap();
    (tmp, a, b, c)
}

#[gpui_kit::test]
fn the_look_view_sets_every_pane_without_a_saved_view_and_saves_no_view_for_the_folder(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b, _c) = three_folders();
    let (window, ws) = open(cx, &a, &b);
    settle(cx, &ws, 0);
    settle(cx, &ws, 1);
    look_view(cx, window, "view-grid");
    assert_eq!(folder_view(cx, &ws, 0).0, ViewMode::Grid);
    assert_eq!(folder_view(cx, &ws, 1).0, ViewMode::Grid);
    let saved = std::fs::read_to_string(data_dir().join("folder_views.json")).unwrap_or_default();
    assert!(
        !saved.contains(&*a.to_string_lossy()),
        "the current folder got a saved view: {saved}"
    );
}

#[gpui_kit::test]
fn the_look_view_highlight_follows_the_pick(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _c) = three_folders();
    let (window, ws) = open(cx, &a, &b);
    settle(cx, &ws, 0);
    look_view(cx, window, "view-grid");
    assert_eq!(
        cx.update(|cx| ws.read(cx).settings_view_for_test()),
        ViewMode::Grid
    );
}

#[gpui_kit::test]
fn a_new_tab_in_a_folder_without_a_saved_view_uses_the_look_view(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, c) = three_folders();
    let (window, ws) = open(cx, &a, &b);
    settle(cx, &ws, 0);
    look_view(cx, window, "view-grid");
    send(cx, window, crate::actions::NewTab);
    navigate_pane(cx, &ws, 0, c.clone());
    assert_eq!(folder_view(cx, &ws, 0).0, ViewMode::Grid);
}

#[gpui_kit::test]
fn the_look_view_is_kept_after_a_restart(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, c) = three_folders();
    let (window, ws) = open(cx, &a, &b);
    settle(cx, &ws, 0);
    look_view(cx, window, "view-columns");
    let (_window, ws) = open(cx, &a, &b);
    settle(cx, &ws, 0);
    navigate_pane(cx, &ws, 0, c.clone());
    assert_eq!(folder_view(cx, &ws, 0).0, ViewMode::Columns);
    let saved = std::fs::read_to_string(data_dir().join("settings.json")).unwrap();
    assert!(saved.contains(r#""view": "columns""#), "{saved}");
}

#[gpui_kit::test]
fn the_look_view_waits_for_flat_view_to_end(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir_all(a.join("sub")).unwrap();
    std::fs::write(a.join("sub/inner.txt"), "i").unwrap();
    let (window, ws) = open(cx, &a, &b);
    settle(cx, &ws, 0);
    run_command(cx, window, "Flat View");
    cx.run_until_parked();
    let shown = |cx: &mut TestAppContext| (folder_view(cx, &ws, 0).0, row_names(cx, &ws));
    let (view, rows) = shown(cx);
    assert_eq!(view, ViewMode::List);
    look_view(cx, window, "view-columns");
    cx.run_until_parked();
    assert_eq!(shown(cx), (ViewMode::List, rows.clone()));
    run_command(cx, window, "Flat View");
    settle(cx, &ws, 0);
    assert_eq!(folder_view(cx, &ws, 0).0, ViewMode::Columns);
}

#[gpui_kit::test]
fn a_folder_with_its_own_saved_view_ignores_the_look_view(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _c) = three_folders();
    let (window, ws) = open(cx, &a, &b);
    settle(cx, &ws, 0);
    send(cx, window, crate::actions::ViewColumns);
    look_view(cx, window, "view-grid");
    assert_eq!(folder_view(cx, &ws, 0).0, ViewMode::Columns);
    assert_eq!(folder_view(cx, &ws, 1).0, ViewMode::Grid);
}
