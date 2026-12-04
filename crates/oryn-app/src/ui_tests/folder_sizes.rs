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
            .filter(|r| r.is_dir)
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
    let stamp =
        oryn_core::services::fs_listing::modified_nanos(&std::fs::metadata(folder).unwrap());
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
    click(cx, window, "section-files");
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

#[gpui_kit::test]
fn a_scan_started_before_a_refresh_cannot_overwrite_the_refreshed_row(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    let release = hold_measuring(&a.join("big"));
    measure(cx, window);
    assert_eq!(size_text(cx, &ws, "big"), "\u{2026}");
    let flag = cx.update(|cx| ws.read(cx).pane_at(0).read(cx).size_cancel_flag());
    std::thread::sleep(Duration::from_millis(50));
    std::fs::write(a.join("big/more.bin"), vec![0u8; 2000]).unwrap();
    refresh(cx, &ws);
    assert!(flag.load(Ordering::Relaxed));
    assert_eq!(size_text(cx, &ws, "big"), fmt_size(Some(2150)));
    let _ = release.send(());
    cx.run_until_parked();
    assert_eq!(size_text(cx, &ws, "big"), fmt_size(Some(2150)));
    assert_eq!(cached(cx, &a.join("big")), Some(2150));
}

#[gpui_kit::test]
fn a_cached_size_is_measured_again_in_the_background_on_return(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    measure(cx, window);
    assert_eq!(size_text(cx, &ws, "big"), fmt_size(Some(150)));
    std::fs::write(a.join("big/inner/two.bin"), vec![0u8; 1030]).unwrap();
    let release = hold_measuring(&a.join("big"));
    navigate_pane(cx, &ws, 0, b.clone());
    navigate_pane(cx, &ws, 0, a.clone());
    assert_eq!(size_text(cx, &ws, "big"), fmt_size(Some(150)));
    bounds_of(cx, window, "size-pending-big");
    release.send(()).unwrap();
    cx.run_until_parked();
    assert_eq!(size_text(cx, &ws, "big"), fmt_size(Some(1150)));
    assert_eq!(cached(cx, &a.join("big")), Some(1150));
}

#[cfg(unix)]
struct Unlock(PathBuf);

#[cfg(unix)]
impl Drop for Unlock {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
    }
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_folder_that_could_not_be_fully_read_shows_a_lower_bound_and_is_not_cached(
    cx: &mut TestAppContext,
) {
    use std::os::unix::fs::PermissionsExt;
    let _serial = serial();
    let (_tmp, a, b) = tree();
    std::fs::create_dir_all(a.join("partial/vault")).unwrap();
    std::fs::write(a.join("partial/seen.bin"), vec![0u8; 10]).unwrap();
    std::fs::write(a.join("partial/vault/hidden.bin"), vec![0u8; 900]).unwrap();
    std::fs::create_dir(a.join("sealed")).unwrap();
    let _vault = Unlock(a.join("partial/vault"));
    let _sealed = Unlock(a.join("sealed"));
    std::fs::set_permissions(
        a.join("partial/vault"),
        std::fs::Permissions::from_mode(0o000),
    )
    .unwrap();
    std::fs::set_permissions(a.join("sealed"), std::fs::Permissions::from_mode(0o000)).unwrap();
    for _unreadable in std::fs::read_dir(a.join("sealed")).err().into_iter() {
        let (window, ws) = open(cx, &a, &b);
        measure(cx, window);
        assert_eq!(size_text(cx, &ws, "partial"), "\u{2265} 10 B");
        assert_eq!(cached(cx, &a.join("partial")), None);
        assert_eq!(size_text(cx, &ws, "sealed"), "");
        assert_eq!(size_text(cx, &ws, "big"), fmt_size(Some(150)));
    }
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_link_to_a_folder_is_left_without_a_size(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    std::os::unix::fs::symlink(a.join("big"), a.join("shortcut")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    measure(cx, window);
    assert_eq!(size_text(cx, &ws, "shortcut"), "");
    assert_eq!(size_text(cx, &ws, "big"), fmt_size(Some(150)));
}

#[gpui_kit::test]
fn a_result_for_an_older_version_of_a_folder_is_ignored(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    let release = hold_measuring(&a.join("big"));
    measure(cx, window);
    let name: gpui_kit::SharedString = "big".into();
    cx.update(|cx| {
        ws.read(cx).pane_at(0).update(cx, |p, cx| {
            p.finish_size(&name, i128::MIN + 1, Some((7, false)), cx)
        })
    });
    assert_eq!(size_text(cx, &ws, "big"), "\u{2026}");
    release.send(()).unwrap();
    cx.run_until_parked();
    assert_eq!(size_text(cx, &ws, "big"), fmt_size(Some(150)));
}

#[gpui_kit::test]
fn a_copy_of_many_folders_counts_every_file_and_byte_before_it_starts(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::remove_file(a.join("notes.txt")).unwrap();
    for i in 0..300u64 {
        let dir = a.join(format!("d{i:03}"));
        std::fs::create_dir_all(dir.join("inner")).unwrap();
        std::fs::write(dir.join("one.bin"), vec![0u8; i as usize]).unwrap();
        std::fs::write(dir.join("inner/two.bin"), vec![1u8; 3]).unwrap();
    }
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::MarkAll);
    let release = crate::workspace::hold_next_job();
    send(cx, window, crate::actions::CopyToOther);
    dispatch_now(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    let progress = cx
        .update(|cx| ws.read(cx).job_progress_for_test())
        .expect("a job is running");
    release.send(()).unwrap();
    cx.run_until_parked();
    let bytes: u64 = (0..300u64).map(|i| i + 3).sum();
    assert_eq!(progress.bytes_total.load(Ordering::Relaxed), bytes);
    assert_eq!(progress.total.load(Ordering::Relaxed), 600);
    assert_eq!(std::fs::read(b.join("d299/one.bin")).unwrap().len(), 299);
    assert_eq!(std::fs::read_dir(&b).unwrap().count(), 300);
}
