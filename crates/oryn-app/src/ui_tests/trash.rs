use std::fs;

use oryn_core::trash_view;

use super::*;
use crate::tools::ToolKind;
use crate::tools::trash::TrashTool;

struct Bin {
    dir: PathBuf,
    #[cfg(target_os = "macos")]
    _fake: tempfile::TempDir,
}

impl Drop for Bin {
    fn drop(&mut self) {
        trash_view::set_scope(Some(&self.dir));
        let _ = trash_view::empty();
        trash_view::set_scope(None);
    }
}

fn scoped(tmp: &Path) -> Bin {
    #[cfg(target_os = "macos")]
    let fake = {
        let fake = tempfile::tempdir().unwrap();
        unsafe {
            std::env::set_var("ORYN_TRASH_DIR", fake.path());
        }
        fake
    };
    trash_view::set_scope(Some(tmp));
    Bin {
        dir: tmp.to_path_buf(),
        #[cfg(target_os = "macos")]
        _fake: fake,
    }
}

fn trash_away(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    dir: &Path,
    name: &str,
) {
    #[cfg(not(target_os = "macos"))]
    {
        cursor_to(cx, ws, name);
        send(cx, window, crate::actions::DeleteItems);
        send(cx, window, crate::actions::ConfirmPrompt);
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (&window, &ws);
        let path = dir.join(name);
        fs::rename(&path, trash_view::root().join(name)).unwrap();
        trash_view::record(name, &fs::canonicalize(dir).unwrap().join(name));
        cx.run_until_parked();
    }
    assert!(!dir.join(name).exists());
}

fn trash_direct(dir: &Path, name: &str) {
    #[cfg(not(target_os = "macos"))]
    oryn_core::services::fs_delete::delete_path(&dir.join(name).to_string_lossy(), true, None)
        .unwrap();
    #[cfg(target_os = "macos")]
    {
        fs::rename(dir.join(name), trash_view::root().join(name)).unwrap();
        trash_view::record(name, &fs::canonicalize(dir).unwrap().join(name));
    }
}

fn make(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    dir: &Path,
    name: &str,
    text: &str,
) {
    fs::write(dir.join(name), text).unwrap();
    refresh(cx, window, ws);
}

fn refresh(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>) {
    send(cx, window, crate::actions::RefreshPanes);
    settle(cx, ws, 0);
}

fn open_trash(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
) -> Entity<TrashTool> {
    click(cx, window, "sidebar-trash");
    assert_eq!(
        cx.update(|cx| ws.read(cx).tool_kind()),
        Some(ToolKind::Trash)
    );
    let tool = cx.update(|cx| ws.read(cx).trash_tool()).unwrap();
    loaded(cx, &tool);
    frame(cx, window);
    tool
}

fn loaded(cx: &mut TestAppContext, tool: &Entity<TrashTool>) {
    let done = (0..1000).any(|_| {
        std::thread::sleep(Duration::from_millis(5));
        cx.run_until_parked();
        !cx.update(|cx| tool.read(cx).loading())
    });
    assert!(done, "the trash never finished loading");
}

fn listed(cx: &mut TestAppContext, tool: &Entity<TrashTool>) -> Vec<(String, String)> {
    loaded(cx, tool);
    cx.update(|cx| tool.read(cx).listed())
}

fn names(cx: &mut TestAppContext, tool: &Entity<TrashTool>) -> Vec<String> {
    listed(cx, tool).into_iter().map(|(name, _)| name).collect()
}

fn selection(cx: &mut TestAppContext, tool: &Entity<TrashTool>) -> Vec<usize> {
    loaded(cx, tool);
    cx.update(|cx| tool.read(cx).selection())
}

fn message(cx: &mut TestAppContext, tool: &Entity<TrashTool>) -> Option<String> {
    loaded(cx, tool);
    cx.update(|cx| tool.read(cx).message())
}

fn read(path: PathBuf) -> String {
    fs::read_to_string(path).unwrap()
}

fn clash_in_the_trash(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    a: &Path,
) -> Entity<TrashTool> {
    trash_away(cx, window, ws, a, "notes.txt");
    make(cx, window, ws, a, "notes.txt", "second");
    let tool = open_trash(cx, window, ws);
    click(cx, window, "trash-row-0");
    click(cx, window, "trash-restore");
    bounds_of(cx, window, "restore-replace");
    assert_eq!(
        cx.update(|cx| ws.read(cx).dialog_kind()),
        Some("trash-clash")
    );
    tool
}

#[gpui_kit::test]
fn a_deleted_file_shows_in_the_trash_with_its_folder_and_restores_with_its_content(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let _bin = scoped(tmp.path());
    let (window, ws) = open(cx, &a, &b);
    trash_away(cx, window, &ws, &a, "notes.txt");

    let tool = open_trash(cx, window, &ws);
    let rows = listed(cx, &tool);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "notes.txt");
    assert_eq!(
        fs::canonicalize(&rows[0].1).unwrap(),
        fs::canonicalize(&a).unwrap()
    );
    bounds_of(cx, window, "trash-row-0");

    click(cx, window, "trash-row-0");
    click(cx, window, "trash-restore");
    assert!(listed(cx, &tool).is_empty());
    assert_eq!(read(a.join("notes.txt")), "hello");
    assert_eq!(message(cx, &tool).as_deref(), Some("Restored 1"));
    let shown = cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .read(cx)
            .rows
            .iter()
            .any(|r| r.name.as_ref() == "notes.txt")
    });
    assert!(shown);
}

#[gpui_kit::test]
fn the_palette_opens_the_trash_and_an_empty_trash_says_so(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let _bin = scoped(tmp.path());
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, "Open Trash");
    assert_eq!(
        cx.update(|cx| ws.read(cx).tool_kind()),
        Some(ToolKind::Trash)
    );
    let tool = cx.update(|cx| ws.read(cx).trash_tool()).unwrap();
    assert!(listed(cx, &tool).is_empty());
    frame(cx, window);

    click(cx, window, "trash-restore");
    click(cx, window, "trash-delete");
    click(cx, window, "trash-empty");
    assert!(!overlays(cx, &ws).contains(&"dialog"));
}

#[gpui_kit::test]
fn a_name_clash_on_restore_asks_and_keep_both_keeps_both(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let _bin = scoped(tmp.path());
    let (window, ws) = open(cx, &a, &b);
    let tool = clash_in_the_trash(cx, window, &ws, &a);
    assert!(overlays(cx, &ws).contains(&"dialog"));
    bounds_of(cx, window, "restore-skip");

    click(cx, window, "restore-keep-both");
    assert!(listed(cx, &tool).is_empty());
    assert_eq!(read(a.join("notes.txt")), "second");
    assert_eq!(read(a.join("notes (2).txt")), "hello");
    assert!(listed(cx, &tool).is_empty());
    assert!(!overlays(cx, &ws).contains(&"dialog"));
}

#[gpui_kit::test]
fn replace_on_a_restore_clash_puts_the_trashed_file_back(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let _bin = scoped(tmp.path());
    let (window, ws) = open(cx, &a, &b);
    let tool = clash_in_the_trash(cx, window, &ws, &a);
    click(cx, window, "restore-replace");
    assert!(listed(cx, &tool).is_empty());
    assert_eq!(read(a.join("notes.txt")), "hello");
}

#[gpui_kit::test]
fn skip_on_a_restore_clash_leaves_the_file_in_the_trash(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let _bin = scoped(tmp.path());
    let (window, ws) = open(cx, &a, &b);
    let tool = clash_in_the_trash(cx, window, &ws, &a);
    click(cx, window, "restore-skip");
    assert_eq!(names(cx, &tool), ["notes.txt"]);
    assert_eq!(read(a.join("notes.txt")), "second");
    assert_eq!(message(cx, &tool).as_deref(), Some("Restored 0"));
}

#[gpui_kit::test]
fn enter_on_a_restore_clash_keeps_both_and_escape_cancels(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let _bin = scoped(tmp.path());
    let (window, ws) = open(cx, &a, &b);
    let tool = clash_in_the_trash(cx, window, &ws, &a);
    send(cx, window, crate::actions::CancelPrompt);
    assert!(!overlays(cx, &ws).contains(&"dialog"));
    assert_eq!(names(cx, &tool), ["notes.txt"]);

    click(cx, window, "trash-restore");
    send(cx, window, crate::actions::ConfirmPrompt);
    loaded(cx, &tool);
    assert_eq!(read(a.join("notes (2).txt")), "hello");
}

#[gpui_kit::test]
fn delete_permanently_asks_first_and_removes_the_item_for_good(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let _bin = scoped(tmp.path());
    let (window, ws) = open(cx, &a, &b);
    trash_away(cx, window, &ws, &a, "notes.txt");
    let tool = open_trash(cx, window, &ws);
    click(cx, window, "trash-row-0");
    click(cx, window, "trash-delete");
    bounds_of(cx, window, "dialog-Delete Permanently");
    assert_eq!(
        cx.update(|cx| ws.read(cx).dialog_kind()),
        Some("trash-purge")
    );
    send(cx, window, crate::actions::CancelPrompt);
    assert_eq!(names(cx, &tool), ["notes.txt"]);

    click(cx, window, "trash-delete");
    send(cx, window, crate::actions::ConfirmPrompt);
    assert!(listed(cx, &tool).is_empty());
    assert!(trash_view::list().unwrap().is_empty());
    assert!(!a.join("notes.txt").exists());
    assert_eq!(message(cx, &tool).as_deref(), Some("Deleted 1"));
}

#[gpui_kit::test]
fn empty_trash_asks_first_and_clears_the_scoped_list(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let _bin = scoped(tmp.path());
    let (window, ws) = open(cx, &a, &b);
    make(cx, window, &ws, &a, "second.txt", "2");
    trash_away(cx, window, &ws, &a, "notes.txt");
    trash_away(cx, window, &ws, &a, "second.txt");
    let tool = open_trash(cx, window, &ws);
    assert_eq!(listed(cx, &tool).len(), 2);

    click(cx, window, "trash-empty");
    bounds_of(cx, window, "dialog-Empty Trash");
    send(cx, window, crate::actions::CancelPrompt);
    assert_eq!(listed(cx, &tool).len(), 2);

    click(cx, window, "trash-empty");
    click(cx, window, "dialog-Empty Trash");
    assert!(listed(cx, &tool).is_empty());
    assert!(trash_view::list().unwrap().is_empty());
    frame(cx, window);
}

#[gpui_kit::test]
fn click_ctrl_click_and_shift_click_select_rows(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let _bin = scoped(tmp.path());
    let (window, ws) = open(cx, &a, &b);
    for name in ["one.txt", "two.txt"] {
        make(cx, window, &ws, &a, name, name);
    }
    for name in ["notes.txt", "one.txt", "two.txt"] {
        trash_away(cx, window, &ws, &a, name);
    }
    let tool = open_trash(cx, window, &ws);
    click(cx, window, "trash-row-0");
    assert_eq!(selection(cx, &tool), [0]);
    click_with(cx, window, "trash-row-2", toggle_key());
    assert_eq!(selection(cx, &tool), [0, 2]);
    click_with(cx, window, "trash-row-0", toggle_key());
    assert_eq!(selection(cx, &tool), [2]);
    click_with(cx, window, "trash-row-2", shift_key());
    assert_eq!(selection(cx, &tool), [0, 1, 2]);

    click(cx, window, "trash-restore");
    loaded(cx, &tool);
    for name in ["notes.txt", "one.txt", "two.txt"] {
        assert!(a.join(name).is_file());
    }
}

#[gpui_kit::test]
fn restore_recreates_a_folder_that_is_gone(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let _bin = scoped(tmp.path());
    let (window, ws) = open(cx, &a, &b);
    let deep = a.join("deep");
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("inner.txt"), "inside").unwrap();
    trash_direct(&deep, "inner.txt");
    fs::remove_dir_all(&deep).unwrap();

    let tool = open_trash(cx, window, &ws);
    click(cx, window, "trash-row-0");
    click(cx, window, "trash-restore");
    assert!(listed(cx, &tool).is_empty());
    assert_eq!(read(deep.join("inner.txt")), "inside");
}

#[gpui_kit::test]
fn a_restore_that_cannot_happen_says_why_and_reloads_the_list(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let _bin = scoped(tmp.path());
    let (window, ws) = open(cx, &a, &b);
    make(cx, window, &ws, &a, "second.txt", "2");
    trash_away(cx, window, &ws, &a, "notes.txt");
    trash_away(cx, window, &ws, &a, "second.txt");
    let tool = open_trash(cx, window, &ws);
    click(cx, window, "trash-row-0");
    let gone = trash_view::list().unwrap().remove(0);
    trash_view::purge(std::slice::from_ref(&gone)).unwrap();
    click(cx, window, "trash-restore");
    loaded(cx, &tool);
    assert!(message(cx, &tool).is_some_and(|m| !m.starts_with("Restored")));
    assert_eq!(names(cx, &tool).len(), 1);
    assert!(!names(cx, &tool).contains(&gone.name));
    assert!(selection(cx, &tool).is_empty());
    assert!(!a.join(&gone.name).exists());
}

#[gpui_kit::test]
fn a_reload_forgets_the_shift_click_anchor(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let _bin = scoped(tmp.path());
    let (window, ws) = open(cx, &a, &b);
    for name in ["one.txt", "two.txt"] {
        make(cx, window, &ws, &a, name, name);
    }
    for name in ["notes.txt", "one.txt", "two.txt"] {
        trash_away(cx, window, &ws, &a, name);
    }
    let tool = open_trash(cx, window, &ws);
    click(cx, window, "trash-row-2");
    cx.update(|cx| tool.update(cx, |t, cx| t.reload(cx)));
    loaded(cx, &tool);
    frame(cx, window);
    click_with(cx, window, "trash-row-0", shift_key());
    assert_eq!(selection(cx, &tool), [0]);
}

#[gpui_kit::test]
fn actions_wait_while_a_trash_job_is_running(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let _bin = scoped(tmp.path());
    let (window, ws) = open(cx, &a, &b);
    trash_away(cx, window, &ws, &a, "notes.txt");
    let tool = open_trash(cx, window, &ws);
    click(cx, window, "trash-row-0");
    cx.update(|cx| tool.update(cx, |t, cx| t.busy(cx)));
    for id in ["trash-restore", "trash-delete", "trash-empty"] {
        click(cx, window, id);
        assert!(!overlays(cx, &ws).contains(&"dialog"));
    }
    cx.update(|cx| tool.update(cx, |t, cx| t.reload(cx)));
    assert_eq!(names(cx, &tool), ["notes.txt"]);
    assert!(!a.join("notes.txt").exists());
    click(cx, window, "trash-row-0");
    click(cx, window, "trash-delete");
    assert!(overlays(cx, &ws).contains(&"dialog"));
}

#[gpui_kit::test]
fn empty_trash_deletes_only_what_the_user_confirmed(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let _bin = scoped(tmp.path());
    let (window, ws) = open(cx, &a, &b);
    trash_away(cx, window, &ws, &a, "notes.txt");
    let tool = open_trash(cx, window, &ws);
    fs::write(a.join("late.txt"), "late").unwrap();
    trash_direct(&a, "late.txt");

    click(cx, window, "trash-empty");
    click(cx, window, "dialog-Empty Trash");
    loaded(cx, &tool);
    assert_eq!(message(cx, &tool).as_deref(), Some("Deleted 1"));
    assert_eq!(names(cx, &tool), ["late.txt"]);
}

#[gpui_kit::test]
fn a_file_moved_to_the_system_trash_comes_back_with_put_back(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    unsafe {
        std::env::remove_var("ORYN_TRASH_DIR");
    }
    trash_view::set_scope(Some(tmp.path()));
    let _bin = Bin {
        dir: tmp.path().to_path_buf(),
        #[cfg(target_os = "macos")]
        _fake: tempfile::tempdir().unwrap(),
    };
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::DeleteItems);
    send(cx, window, crate::actions::ConfirmPrompt);
    assert!(!a.join("notes.txt").exists());
    assert_eq!(failed_lines(cx, &ws), None);

    let tool = open_trash(cx, window, &ws);
    let rows = listed(cx, &tool);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].0, "notes.txt");
    assert_eq!(
        fs::canonicalize(&rows[0].1).unwrap(),
        fs::canonicalize(&a).unwrap()
    );
    click(cx, window, "trash-row-0");
    click(cx, window, "trash-restore");
    assert!(listed(cx, &tool).is_empty());
    assert_eq!(read(a.join("notes.txt")), "hello");
}
