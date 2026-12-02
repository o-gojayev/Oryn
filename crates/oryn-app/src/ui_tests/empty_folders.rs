use std::fs;

use super::*;
use crate::tools::ToolKind;
use crate::tools::empty_folders::EmptyFoldersTool;

const LABEL: &str = "Find Empty Folders";

fn grow(a: &Path) {
    fs::create_dir_all(a.join("empty167-parent/child/grandchild")).unwrap();
    fs::create_dir_all(a.join("empty167-photos")).unwrap();
    fs::write(a.join("empty167-photos/IMG_1.jpg"), "x").unwrap();
    fs::create_dir_all(a.join("empty167-sys")).unwrap();
    fs::write(a.join("empty167-sys/.DS_Store"), "x").unwrap();
    fs::create_dir_all(a.join("empty167-plain")).unwrap();
}

fn open_tool(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Entity<EmptyFoldersTool> {
    assert_eq!(
        cx.update(|cx| ws.read(cx).tool_kind()),
        Some(ToolKind::EmptyFolders)
    );
    cx.update(|cx| ws.read(cx).tool_view()).unwrap()
}

fn listed(cx: &mut TestAppContext, tool: &Entity<EmptyFoldersTool>, root: &Path) -> Vec<String> {
    cx.run_until_parked();
    assert!(!cx.update(|cx| tool.read(cx).busy()));
    cx.update(|cx| tool.read(cx).listed())
        .iter()
        .map(|p| {
            p.strip_prefix(root)
                .unwrap()
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/")
        })
        .collect()
}

fn note(cx: &mut TestAppContext, tool: &Entity<EmptyFoldersTool>) -> String {
    cx.update(|cx| tool.read(cx).note()).unwrap_or_default()
}

fn row_of(cx: &mut TestAppContext, tool: &Entity<EmptyFoldersTool>, path: &Path) -> &'static str {
    let ix = cx
        .update(|cx| tool.read(cx).listed())
        .iter()
        .position(|p| p == path)
        .unwrap();
    leak(format!("empty-row-{ix}"))
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n != ".DS_Store")
        .collect();
    v.sort();
    v
}

const WITH_SYSTEM: [&str; 5] = [
    "empty167-parent/child/grandchild",
    "empty167-parent/child",
    "empty167-parent",
    "empty167-plain",
    "empty167-sys",
];

const WITHOUT_SYSTEM: [&str; 4] = [
    "empty167-parent/child/grandchild",
    "empty167-parent/child",
    "empty167-parent",
    "empty167-plain",
];

#[gpui_kit::test]
fn the_palette_lists_every_empty_folder_with_and_without_system_files(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    grow(&a);
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, LABEL);
    let tool = open_tool(cx, &ws);

    assert_eq!(listed(cx, &tool, &a), WITH_SYSTEM);
    assert_eq!(cx.update(|cx| tool.read(cx).ticked().len()), 5);
    assert_eq!(note(cx, &tool), "5 empty folders among 7 folders.");

    click(cx, window, "empty-system");
    assert_eq!(listed(cx, &tool, &a), WITHOUT_SYSTEM);
    assert_eq!(note(cx, &tool), "4 empty folders among 7 folders.");

    click(cx, window, "empty-system");
    assert_eq!(listed(cx, &tool, &a), WITH_SYSTEM);
    click(cx, window, "empty-scan");
    assert_eq!(listed(cx, &tool, &a), WITH_SYSTEM);
}

#[gpui_kit::test]
fn move_to_trash_removes_the_ticked_folders_and_one_undo_brings_them_back(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    grow(&a);
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, LABEL);
    let tool = open_tool(cx, &ws);
    listed(cx, &tool, &a);

    let plain = a.join("empty167-plain");
    let row = row_of(cx, &tool, &plain);
    click(cx, window, row);
    assert_eq!(cx.update(|cx| tool.read(cx).ticked().len()), 4);
    click(cx, window, row);
    assert_eq!(cx.update(|cx| tool.read(cx).ticked().len()), 5);
    click(cx, window, row);

    click(cx, window, "empty-trash");
    assert_eq!(
        names_in(&a),
        ["empty167-photos", "empty167-plain", "notes.txt"]
    );
    assert_eq!(listed(cx, &tool, &a), ["empty167-plain"]);
    assert!(note(cx, &tool).starts_with("Moved 4 folders to the Trash."));
    assert!(a.join("empty167-photos/IMG_1.jpg").is_file());

    send(cx, window, crate::actions::Undo);
    assert!(a.join("empty167-parent/child/grandchild").is_dir());
    assert!(a.join("empty167-sys").is_dir());
    assert_eq!(names_in(&a).len(), 5);

    send(cx, window, crate::actions::Redo);
    assert_eq!(
        names_in(&a),
        ["empty167-photos", "empty167-plain", "notes.txt"]
    );
}

#[gpui_kit::test]
fn a_folder_that_gained_a_file_after_the_scan_is_kept_and_a_vanished_one_is_reported(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    fs::create_dir_all(a.join("empty167-busy")).unwrap();
    fs::create_dir_all(a.join("empty167-gone")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, LABEL);
    let tool = open_tool(cx, &ws);
    assert_eq!(listed(cx, &tool, &a), ["empty167-busy", "empty167-gone"]);

    fs::write(a.join("empty167-busy/late.txt"), "x").unwrap();
    fs::remove_dir(a.join("empty167-gone")).unwrap();
    click(cx, window, "empty-trash");

    assert!(a.join("empty167-busy/late.txt").is_file());
    let text = note(cx, &tool);
    assert!(
        text.starts_with("Moved 0 folders to the Trash. Left alone, no longer empty: 1 folder.")
    );
    assert!(text.contains("1 folder could not be moved"));
    assert_eq!(listed(cx, &tool, &a), ["empty167-busy", "empty167-gone"]);
}

#[gpui_kit::test]
fn selected_folders_limit_the_scan_and_the_context_menu_offers_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    grow(&a);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "empty167-parent");
    send(cx, window, crate::actions::OpenContextMenu);
    assert!(cx.update(|cx| ws.read(cx).menu_has("Find Empty Folders\u{2026}")));
    click(cx, window, "menu-Find Empty Folders\u{2026}");
    let tool = open_tool(cx, &ws);
    assert_eq!(
        listed(cx, &tool, &a.join("empty167-parent")),
        ["child/grandchild", "child"]
    );
    send(cx, window, crate::actions::CancelPrompt);

    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::OpenContextMenu);
    assert!(!cx.update(|cx| ws.read(cx).menu_has("Find Empty Folders\u{2026}")));
    send(cx, window, crate::actions::CancelPrompt);

    for name in ["empty167-parent", "empty167-photos"] {
        cursor_to(cx, &ws, name);
        send(cx, window, crate::actions::ToggleMark);
    }
    run_command(cx, window, LABEL);
    let tool = open_tool(cx, &ws);
    assert_eq!(
        listed(cx, &tool, &a),
        ["empty167-parent/child/grandchild", "empty167-parent/child"]
    );
}

#[gpui_kit::test]
fn the_more_menu_offers_the_scan_for_the_current_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    grow(&a);
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-more");
    click(cx, window, "menu-Find Empty Folders\u{2026}");
    let tool = open_tool(cx, &ws);
    assert_eq!(listed(cx, &tool, &a), WITH_SYSTEM);
}

#[gpui_kit::test]
fn a_single_empty_folder_is_counted_in_the_singular(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    fs::create_dir(a.join("empty167-only")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, LABEL);
    let tool = open_tool(cx, &ws);
    assert_eq!(listed(cx, &tool, &a), ["empty167-only"]);
    assert_eq!(note(cx, &tool), "1 empty folder among 2 folders.");
}

#[gpui_kit::test]
fn move_to_trash_does_nothing_while_nothing_is_ticked(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    fs::create_dir(a.join("empty167-only")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, LABEL);
    let tool = open_tool(cx, &ws);
    listed(cx, &tool, &a);
    click(cx, window, "empty-row-0");
    assert!(cx.update(|cx| tool.read(cx).ticked().is_empty()));
    click(cx, window, "empty-trash");
    assert!(a.join("empty167-only").is_dir());
    assert_eq!(note(cx, &tool), "1 empty folder among 2 folders.");
}

#[gpui_kit::test]
fn a_tree_without_empty_folders_says_so(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, LABEL);
    let tool = open_tool(cx, &ws);
    assert!(listed(cx, &tool, &a).is_empty());
    assert_eq!(note(cx, &tool), "No empty folders among 1 folder.");
    click(cx, window, "empty-scan");
    assert!(listed(cx, &tool, &a).is_empty());
}

#[gpui_kit::test]
fn stop_ends_a_running_scan_with_the_count_so_far(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    grow(&a);
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, LABEL);
    let tool = open_tool(cx, &ws);
    listed(cx, &tool, &a);

    cx.update(|cx| tool.update(cx, |t, cx| t.start_scan(cx)));
    assert!(cx.update(|cx| tool.read(cx).busy()));
    cx.update_window(window, |_, w, cx| w.render_frame(cx))
        .unwrap();
    let at = VisualTestContext::from_window(window, cx)
        .debug_bounds("empty-stop")
        .unwrap()
        .center();
    cx.update_window(window, |_, w, cx| {
        for event in [
            gpui_kit::PlatformInput::MouseDown(MouseDownEvent {
                position: at,
                modifiers: Modifiers::none(),
                button: MouseButton::Left,
                click_count: 1,
                first_mouse: false,
            }),
            gpui_kit::PlatformInput::MouseUp(MouseUpEvent {
                position: at,
                modifiers: Modifiers::none(),
                button: MouseButton::Left,
                click_count: 1,
            }),
        ] {
            w.dispatch_event(event, cx);
        }
    })
    .unwrap();
    cx.run_until_parked();

    assert!(
        note(cx, &tool).starts_with("Stopped after "),
        "{}",
        note(cx, &tool)
    );
    assert!(listed(cx, &tool, &a).is_empty());
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_unreadable_folder_is_named_in_the_note_and_never_listed(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    for name in ["l1", "l2", "l3", "l4"] {
        fs::create_dir_all(a.join("empty167-locked").join(name)).unwrap();
    }
    let locked: Vec<PathBuf> = ["l1", "l2", "l3", "l4"]
        .iter()
        .map(|n| a.join("empty167-locked").join(n))
        .collect();
    for dir in &locked {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o000)).unwrap();
    }
    let unreadable = fs::read_dir(&locked[0]).is_err();
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, LABEL);
    let tool = open_tool(cx, &ws);
    let found = listed(cx, &tool, &a);
    let text = note(cx, &tool);
    for dir in &locked {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert!(!unreadable || found.is_empty());
    assert!(
        !unreadable
            || text.contains(
                "Skipped 4 folders that could not be read: empty167-locked/l1, empty167-locked/l2, empty167-locked/l3 and 1 more."
            )
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn one_unreadable_folder_is_named_without_a_tail(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let locked = a.join("empty167-locked");
    fs::create_dir_all(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let unreadable = fs::read_dir(&locked).is_err();
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, LABEL);
    let tool = open_tool(cx, &ws);
    listed(cx, &tool, &a);
    let text = note(cx, &tool);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        !unreadable
            || text
                == "No empty folders among 2 folders. Skipped 1 folder that could not be read: empty167-locked."
    );
}
