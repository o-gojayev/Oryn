use super::*;
use crate::size_store::{SizeStore, hold_measuring};
use oryn_core::format::fmt_size;
use oryn_core::settings::Settings;
use std::sync::atomic::Ordering;

fn tree() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    std::fs::create_dir_all(a.join("big/inner/deep")).unwrap();
    std::fs::write(a.join("big/one.bin"), vec![0u8; 100]).unwrap();
    std::fs::write(a.join("big/inner/two.bin"), vec![0u8; 30]).unwrap();
    std::fs::write(a.join("big/inner/deep/three.bin"), vec![0u8; 20]).unwrap();
    std::fs::create_dir_all(a.join("small")).unwrap();
    std::fs::write(a.join("small/x.bin"), vec![0u8; 10]).unwrap();
    std::fs::create_dir_all(a.join("empty")).unwrap();
    (tmp, a, b)
}

fn size_text(cx: &mut TestAppContext, ws: &Entity<Workspace>, name: &str) -> String {
    cx.update(|cx| ws.read(cx).pane_at(0).read(cx).size_text(name))
}

fn folders(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> {
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .read(cx)
            .rows
            .iter()
            .filter(|r| r.is_dir && !r.is_parent)
            .map(|r| r.name.to_string())
            .collect()
    })
}

fn measure(cx: &mut TestAppContext, window: AnyWindowHandle) {
    run_command(cx, window, "Calculate Folder Sizes");
}

fn refresh(cx: &mut TestAppContext, ws: &Entity<Workspace>) {
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.refresh(None, cx))
    });
    cx.run_until_parked();
}

fn cached(cx: &mut TestAppContext, folder: &Path) -> Option<u64> {
    let stamp = std::fs::metadata(folder)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as i64;
    cx.update(|cx| SizeStore::shared(cx).get(folder, stamp))
}

#[gpui_kit::test]
fn the_command_fills_the_size_column_for_every_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    assert_eq!(size_text(cx, &ws, "big"), "");
    measure(cx, window);
    assert_eq!(size_text(cx, &ws, "big"), fmt_size(Some(150)));
    assert_eq!(size_text(cx, &ws, "small"), fmt_size(Some(10)));
    assert_eq!(size_text(cx, &ws, "empty"), fmt_size(Some(0)));
    assert_eq!(size_text(cx, &ws, "notes.txt"), fmt_size(Some(5)));
}

#[gpui_kit::test]
fn the_view_menu_lists_the_command(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-more");
    assert_eq!(overlays(cx, &ws), ["menu"]);
    click(cx, window, "menu-Calculate Folder Sizes");
    assert_eq!(size_text(cx, &ws, "big"), fmt_size(Some(150)));
}

#[gpui_kit::test]
fn sorting_by_size_orders_folders_by_what_was_measured(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::SortBySize);
    measure(cx, window);
    assert_eq!(folders(cx, &ws), ["empty", "small", "big"]);
    send(cx, window, crate::actions::SortBySize);
    assert_eq!(folders(cx, &ws), ["big", "small", "empty"]);
}

#[gpui_kit::test]
fn a_folder_still_being_measured_shows_a_marker(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    let release = hold_measuring(&a.join("big"));
    measure(cx, window);
    assert_eq!(size_text(cx, &ws, "big"), "\u{2026}");
    assert_eq!(size_text(cx, &ws, "small"), fmt_size(Some(10)));
    bounds_of(cx, window, "size-pending-big");
    release.send(()).unwrap();
    cx.run_until_parked();
    assert_eq!(size_text(cx, &ws, "big"), fmt_size(Some(150)));
}

#[gpui_kit::test]
fn leaving_the_folder_cancels_the_walk_and_drops_its_result(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    let release = hold_measuring(&a.join("big"));
    measure(cx, window);
    let flag = cx.update(|cx| ws.read(cx).pane_at(0).read(cx).size_cancel_flag());
    assert!(!flag.load(Ordering::Relaxed));
    navigate_pane(cx, &ws, 0, b.clone());
    assert!(flag.load(Ordering::Relaxed));
    let _ = release.send(());
    cx.run_until_parked();
    assert_eq!(cached(cx, &a.join("big")), None);
    navigate_pane(cx, &ws, 0, a.clone());
    assert_eq!(size_text(cx, &ws, "big"), "");
}

#[gpui_kit::test]
fn a_cached_size_shows_at_once_on_return(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    measure(cx, window);
    navigate_pane(cx, &ws, 0, b.clone());
    navigate_pane(cx, &ws, 0, a.clone());
    assert_eq!(size_text(cx, &ws, "big"), fmt_size(Some(150)));
    assert_eq!(size_text(cx, &ws, "small"), fmt_size(Some(10)));
}

#[gpui_kit::test]
fn adding_a_file_makes_the_size_update(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    measure(cx, window);
    assert_eq!(size_text(cx, &ws, "big"), fmt_size(Some(150)));
    std::thread::sleep(Duration::from_millis(50));
    std::fs::write(a.join("big/more.bin"), vec![0u8; 2000]).unwrap();
    refresh(cx, &ws);
    assert_eq!(size_text(cx, &ws, "big"), fmt_size(Some(2150)));
    assert_eq!(size_text(cx, &ws, "small"), fmt_size(Some(10)));
}

#[gpui_kit::test]
fn a_change_in_a_folder_drops_its_cached_size_and_its_parents(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, a.join("big"));
    measure(cx, window);
    assert!(cached(cx, &a.join("big/inner")).is_some());
    navigate_pane(cx, &ws, 0, a.clone());
    measure(cx, window);
    assert!(cached(cx, &a.join("big")).is_some());
    navigate_pane(cx, &ws, 0, a.join("big/inner"));
    refresh(cx, &ws);
    assert_eq!(cached(cx, &a.join("big")), None);
    assert_eq!(cached(cx, &a.join("big/inner")), None);
}

#[gpui_kit::test]
fn the_setting_measures_folders_when_they_open(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    Settings {
        auto_folder_sizes: true,
        ..Default::default()
    }
    .save_to(&data_dir().join("settings.json"))
    .unwrap();
    let (_window, ws) = open(cx, &a, &b);
    assert_eq!(size_text(cx, &ws, "big"), fmt_size(Some(150)));
    navigate_pane(cx, &ws, 0, a.join("big"));
    assert_eq!(size_text(cx, &ws, "inner"), fmt_size(Some(50)));
}

#[gpui_kit::test]
fn without_the_setting_nothing_is_measured_on_open(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (_window, ws) = open(cx, &a, &b);
    assert_eq!(size_text(cx, &ws, "big"), "");
}

#[gpui_kit::test]
fn the_settings_toggle_turns_automatic_measuring_on(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(1400.0)));
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "settings-folder-sizes");
    click(cx, window, "btn-settings-done");
    assert!(
        std::fs::read_to_string(data_dir().join("settings.json"))
            .unwrap()
            .contains("\"autoFolderSizes\": true")
    );
    assert_eq!(size_text(cx, &ws, "big"), fmt_size(Some(150)));
    send(cx, window, crate::actions::NewTab);
    settle(cx, &ws, 0);
    assert_eq!(size_text(cx, &ws, "big"), fmt_size(Some(150)));
}

#[gpui_kit::test]
fn the_command_waits_while_the_folder_is_still_loading(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    let release = crate::pane::hold_listing(&b);
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.navigate(b.clone(), cx))
    });
    measure(cx, window);
    release.send(()).unwrap();
    settle(cx, &ws, 0);
    navigate_pane(cx, &ws, 0, a.clone());
    assert_eq!(size_text(cx, &ws, "big"), "");
}

#[gpui_kit::test]
fn folders_inside_an_archive_are_not_measured(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    make_zip(&a.join("bundle.zip"));
    let (window, ws) = open(cx, &a, &b);
    double_click(cx, window, "row-bundle.zip");
    measure(cx, window);
    assert_eq!(size_text(cx, &ws, "docs"), "");
}
