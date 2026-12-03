use super::*;
use crate::actions::{ConfirmPrompt, CopyToOther, MultiRename, SelectByExtension};

fn pane_with(names: &[&str]) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    std::fs::remove_file(a.join("notes.txt")).unwrap();
    for name in names {
        std::fs::write(a.join(name), "hello").unwrap();
    }
    (tmp, a, b)
}

fn copied(cx: &mut TestAppContext, names: &[&str]) -> Option<String> {
    let _serial = serial();
    let (_tmp, a, b) = pane_with(names);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, names[0]);
    send(cx, window, SelectByExtension);
    send(cx, window, CopyToOther);
    send(cx, window, ConfirmPrompt);
    cx.run_until_parked();
    notice_of(cx, &ws, 0)
}

fn selected(cx: &mut TestAppContext, names: &[&str]) -> Option<String> {
    let _serial = serial();
    let (_tmp, a, b) = pane_with(names);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, names[0]);
    send(cx, window, SelectByExtension);
    notice_of(cx, &ws, 0)
}

fn batch_rename(
    cx: &mut TestAppContext,
    a: &Path,
    b: &Path,
    marked: &[&str],
) -> (AnyWindowHandle, Entity<Workspace>) {
    let (window, ws) = open(cx, a, b);
    cursor_to(cx, &ws, marked[0]);
    if marked.len() > 1 {
        send(cx, window, SelectByExtension);
    }
    send(cx, window, MultiRename);
    VisualTestContext::from_window(window, cx).simulate_input("1");
    cx.run_until_parked();
    (window, ws)
}

#[gpui_kit::test]
fn copying_one_file_says_one_item(cx: &mut TestAppContext) {
    assert_eq!(copied(cx, &["a.txt"]).as_deref(), Some("Copied 1 item."));
}

#[gpui_kit::test]
fn copying_two_files_says_two_items(cx: &mut TestAppContext) {
    let notice = copied(cx, &["a.txt", "b.txt"]);
    assert_eq!(notice.as_deref(), Some("Copied 2 items."));
}

#[gpui_kit::test]
fn selecting_by_extension_counts_one_file(cx: &mut TestAppContext) {
    let notice = selected(cx, &["a.txt", "b.jpg"]);
    assert_eq!(notice.as_deref(), Some("Selected *.txt: 1 file, 1 total."));
}

#[gpui_kit::test]
fn selecting_by_extension_counts_two_files(cx: &mut TestAppContext) {
    let notice = selected(cx, &["a.txt", "b.txt"]);
    assert_eq!(notice.as_deref(), Some("Selected *.txt: 2 files, 2 total."));
}

#[gpui_kit::test]
fn batch_renaming_one_file_says_one_item(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = pane_with(&["a1.txt"]);
    let (window, ws) = batch_rename(cx, &a, &b, &["a1.txt"]);
    assert!(on_screen(cx, window, "Batch rename 1 item"));
    click(cx, window, "batch-apply");
    assert!(a.join("a.txt").is_file());
    assert_eq!(notice_of(cx, &ws, 0).as_deref(), Some("Renamed 1 item."));
}

#[gpui_kit::test]
fn batch_renaming_two_files_says_two_items(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = pane_with(&["a1.txt", "b1.txt"]);
    let (window, ws) = batch_rename(cx, &a, &b, &["a1.txt", "b1.txt"]);
    assert!(on_screen(cx, window, "Batch rename 2 items"));
    click(cx, window, "batch-apply");
    assert!(a.join("a.txt").is_file() && a.join("b.txt").is_file());
    assert_eq!(notice_of(cx, &ws, 0).as_deref(), Some("Renamed 2 items."));
}

#[gpui_kit::test]
fn one_taken_name_needs_attention(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = pane_with(&["a1.txt", "a.txt"]);
    let (window, _ws) = batch_rename(cx, &a, &b, &["a1.txt"]);
    assert!(on_screen(
        cx,
        window,
        "batch-status-1 name needs attention."
    ));
}

#[gpui_kit::test]
fn two_taken_names_need_attention(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = pane_with(&["a1.jpg", "b1.jpg"]);
    std::fs::create_dir(a.join("a.jpg")).unwrap();
    std::fs::create_dir(a.join("b.jpg")).unwrap();
    let (window, _ws) = batch_rename(cx, &a, &b, &["a1.jpg", "b1.jpg"]);
    assert!(on_screen(
        cx,
        window,
        "batch-status-2 names need attention."
    ));
}
