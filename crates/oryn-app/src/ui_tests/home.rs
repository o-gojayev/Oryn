use super::*;
use crate::tools::home::{HomeTool, Section};
use oryn_core::format::fmt_size;
use oryn_core::stats::{Volume, volume_label};
use oryn_core::tools::launch::Os;

const GIB: u64 = 1024 * 1024 * 1024;

fn home(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Entity<HomeTool> {
    cx.update(|cx| ws.read(cx).home_tool()).unwrap()
}

fn listed(
    cx: &mut TestAppContext,
    ws: &Entity<Workspace>,
    section: Section,
) -> Vec<(String, String)> {
    let tool = home(cx, ws);
    cx.update(|cx| tool.read(cx).listed(section))
}

fn labels(cx: &mut TestAppContext, ws: &Entity<Workspace>, section: Section) -> Vec<String> {
    listed(cx, ws, section)
        .into_iter()
        .map(|(label, _)| label)
        .collect()
}

fn scratch(mount: &Path) -> Volume {
    Volume {
        name: "Scratch".into(),
        mount: mount.to_path_buf(),
        total: 4 * GIB,
        free: GIB,
        removable: false,
        network: false,
    }
}

fn set_volumes(cx: &mut TestAppContext, ws: &Entity<Workspace>, mount: &Path) {
    let volume = scratch(mount);
    cx.update(|cx| ws.update(cx, |ws, cx| ws.set_volumes_for_test(vec![volume], cx)));
}

fn keys(cx: &mut TestAppContext, window: AnyWindowHandle, keystrokes: &str) {
    VisualTestContext::from_window(window, cx).simulate_keystrokes(keystrokes);
    cx.run_until_parked();
}

fn show(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>) {
    run_command(cx, window, "Home");
    assert_eq!(
        cx.update(|cx| ws.read(cx).tool_kind()),
        Some(ToolKind::Home)
    );
}

fn close(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>) {
    keys(cx, window, "escape");
    assert!(overlays(cx, ws).is_empty());
}

fn visible(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    frame(cx, window);
    VisualTestContext::from_window(window, cx)
        .debug_bounds(sel)
        .is_some()
}

fn open_entry(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    name: &str,
) {
    cursor_to(cx, ws, name);
    send(cx, window, crate::actions::OpenEntry);
}

fn create_file(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    name: &str,
) {
    send(cx, window, crate::actions::NewFile);
    type_into_dialog(cx, window, ws, name);
    click(cx, window, "dialog-Create");
    settle(cx, ws, 0);
}

fn rename_file(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    from: &str,
    to: &str,
) {
    cursor_to(cx, ws, from);
    send(cx, window, crate::actions::RenameItem);
    type_into_dialog(cx, window, ws, to);
    click(cx, window, "dialog-Rename");
    settle(cx, ws, 0);
}

fn seed(a: &Path) {
    std::fs::write(a.join("one.txt"), "1").unwrap();
    std::fs::write(a.join("two.txt"), "2").unwrap();
}

fn worked(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>) {
    open_entry(cx, window, ws, "one.txt");
    open_entry(cx, window, ws, "two.txt");
    create_file(cx, window, ws, "made.txt");
    rename_file(cx, window, ws, "notes.txt", "renamed.txt");
}

#[gpui_kit::test]
fn home_lists_the_files_you_opened_and_changed_newest_first(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    seed(&a);
    let (window, ws) = open(cx, &a, &b);
    worked(cx, window, &ws);

    show(cx, window, &ws);
    assert_eq!(
        labels(cx, &ws, Section::Files),
        ["renamed.txt", "made.txt", "two.txt", "one.txt"]
    );
    let details: Vec<String> = listed(cx, &ws, Section::Files)
        .into_iter()
        .map(|(_, d)| d)
        .collect();
    let here = a.display().to_string();
    assert_eq!(
        details,
        [
            format!("Changed \u{2022} {here}"),
            format!("Changed \u{2022} {here}"),
            format!("Opened \u{2022} {here}"),
            format!("Opened \u{2022} {here}"),
        ]
    );
    let first = bounds_of(cx, window, "home-file-0").origin.y;
    let last = bounds_of(cx, window, "home-file-3").origin.y;
    assert!(first < last);
    assert!(!visible(cx, window, "home-file-4"));
    for section in [
        "home-files",
        "home-folders",
        "home-favorites",
        "home-drives",
    ] {
        assert!(visible(cx, window, section));
    }
}

#[gpui_kit::test]
fn home_opens_from_the_sidebar_too(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    assert!(overlays(cx, &ws).is_empty());
    click(cx, window, "sidebar-home");
    assert_eq!(
        cx.update(|cx| ws.read(cx).tool_kind()),
        Some(ToolKind::Home)
    );
    assert!(labels(cx, &ws, Section::Files).is_empty());
    assert!(visible(cx, window, "home-clear"));
}

#[gpui_kit::test]
fn an_item_removed_from_disk_leaves_the_list(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    seed(&a);
    let (window, ws) = open(cx, &a, &b);
    worked(cx, window, &ws);

    std::fs::remove_file(a.join("two.txt")).unwrap();
    show(cx, window, &ws);
    assert_eq!(
        labels(cx, &ws, Section::Files),
        ["renamed.txt", "made.txt", "one.txt"]
    );
    assert!(!visible(cx, window, "home-file-3"));
}

#[gpui_kit::test]
fn clear_empties_the_list_and_the_list_survives_a_restart_until_then(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    seed(&a);
    let (window, ws) = open(cx, &a, &b);
    worked(cx, window, &ws);

    let (window, ws) = open(cx, &a, &b);
    show(cx, window, &ws);
    assert_eq!(
        labels(cx, &ws, Section::Files),
        ["renamed.txt", "made.txt", "two.txt", "one.txt"]
    );
    assert!(labels(cx, &ws, Section::Folders).contains(&"a".to_string()));

    click(cx, window, "home-clear");
    assert!(labels(cx, &ws, Section::Files).is_empty());
    assert!(labels(cx, &ws, Section::Folders).is_empty());
    assert!(!visible(cx, window, "home-file-0"));

    close(cx, window, &ws);
    show(cx, window, &ws);
    assert!(labels(cx, &ws, Section::Files).is_empty());

    let (window, ws) = open(cx, &a, &b);
    show(cx, window, &ws);
    assert!(labels(cx, &ws, Section::Files).is_empty());
}

#[gpui_kit::test]
fn home_keeps_the_most_recent_folders_newest_first(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir_all(a.join("deep").join("er")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, a.join("deep"));
    navigate_pane(cx, &ws, 0, a.join("deep").join("er"));

    show(cx, window, &ws);
    let folders = labels(cx, &ws, Section::Folders);
    assert_eq!(&folders[..2], ["er", "deep"]);
    click(cx, window, "home-folder-1");
    assert_eq!(pane_path(cx, &ws, 0), a.join("deep"));
    assert!(overlays(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn a_file_row_opens_on_click_and_closes_home(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    seed(&a);
    let (window, ws) = open(cx, &a, &b);
    worked(cx, window, &ws);
    crate::opener::OPENED.lock().clear();

    show(cx, window, &ws);
    click(cx, window, "home-file-2");
    assert_eq!(*crate::opener::OPENED.lock(), [a.join("two.txt")]);
    assert!(overlays(cx, &ws).is_empty());

    show(cx, window, &ws);
    assert_eq!(labels(cx, &ws, Section::Files)[0], "two.txt");
}

#[gpui_kit::test]
fn enter_opens_the_selected_row_and_the_arrows_move_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    seed(&a);
    let (window, ws) = open(cx, &a, &b);
    worked(cx, window, &ws);
    crate::opener::OPENED.lock().clear();

    show(cx, window, &ws);
    keys(cx, window, "up down down");
    let tool = home(cx, &ws);
    assert_eq!(
        cx.update(|cx| tool.read(cx).selected_path()),
        Some(a.join("two.txt"))
    );
    keys(cx, window, "enter");
    assert_eq!(*crate::opener::OPENED.lock(), [a.join("two.txt")]);
    assert!(overlays(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn the_arrows_stop_at_both_ends_and_other_keys_are_left_alone(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (first, second) = (a.join("first"), a.join("second"));
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    oryn_core::favorites::Favorites {
        paths: vec![first.clone(), second],
    }
    .save_to(&data_dir().join("favorites.json"))
    .unwrap();
    let drive = a.join("drive");
    std::fs::create_dir_all(&drive).unwrap();
    let (window, ws) = open(cx, &a, &b);
    set_volumes(cx, &ws, &drive);
    show(cx, window, &ws);
    click(cx, window, "home-clear");
    let tool = home(cx, &ws);

    keys(cx, window, "up up");
    assert_eq!(cx.update(|cx| tool.read(cx).selected_path()), Some(first));
    keys(cx, window, "down down down down down");
    assert_eq!(cx.update(|cx| tool.read(cx).selected_path()), Some(drive));
    keys(cx, window, "x");
    assert_eq!(
        cx.update(|cx| ws.read(cx).tool_kind()),
        Some(ToolKind::Home)
    );
}

#[gpui_kit::test]
fn reveal_shows_the_item_in_its_folder_by_button_and_by_key(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(b.join("far.txt"), "x").unwrap();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, b.clone());
    open_entry(cx, window, &ws, "far.txt");
    navigate_pane(cx, &ws, 0, a.clone());

    show(cx, window, &ws);
    click(cx, window, "home-reveal-file-0");
    assert_eq!(pane_path(cx, &ws, 0), b);
    assert!(overlays(cx, &ws).is_empty());

    navigate_pane(cx, &ws, 0, a.clone());
    show(cx, window, &ws);
    keys(cx, window, "ctrl-enter");
    assert_eq!(pane_path(cx, &ws, 0), b);
    assert!(overlays(cx, &ws).is_empty());

    navigate_pane(cx, &ws, 0, a.clone());
    show(cx, window, &ws);
    click(cx, window, "home-reveal-folder-0");
    assert_eq!(pane_path(cx, &ws, 0), _tmp.path());
}

#[gpui_kit::test]
fn favourites_and_drives_take_the_pane_there(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let projects = a.join("projects");
    std::fs::create_dir_all(&projects).unwrap();
    oryn_core::favorites::Favorites {
        paths: vec![projects.clone()],
    }
    .save_to(&data_dir().join("favorites.json"))
    .unwrap();
    let (window, ws) = open(cx, &a, &b);
    set_volumes(cx, &ws, &b);

    show(cx, window, &ws);
    assert_eq!(labels(cx, &ws, Section::Favorites), ["projects"]);
    assert_eq!(
        listed(cx, &ws, Section::Drives),
        [(
            volume_label(&scratch(&b), Os::current()),
            format!(
                "{} free of {}",
                fmt_size(Some(GIB)),
                fmt_size(Some(4 * GIB))
            )
        )]
    );
    click(cx, window, "home-favorite-0");
    assert_eq!(pane_path(cx, &ws, 0), projects);

    show(cx, window, &ws);
    click(cx, window, "home-drive-0");
    assert_eq!(pane_path(cx, &ws, 0), b);
}

#[gpui_kit::test]
fn the_start_on_home_setting_opens_home_in_a_new_window(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    assert!(overlays(cx, &ws).is_empty());
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(1400.0)));
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-window");
    click(cx, window, "settings-home");
    click(cx, window, "btn-settings-done");
    assert!(
        std::fs::read_to_string(data_dir().join("settings.json"))
            .unwrap()
            .contains("\"startOnHome\": true")
    );

    let (_window, ws) = open(cx, &a, &b);
    assert_eq!(
        cx.update(|cx| ws.read(cx).tool_kind()),
        Some(ToolKind::Home)
    );
}
