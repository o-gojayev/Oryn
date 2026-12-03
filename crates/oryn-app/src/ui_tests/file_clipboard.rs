use super::*;
use crate::actions::{CopyItems, CutItems, MarkAll, PasteItems, SwitchPane};
use gpui_kit::{ClipboardEntry, ClipboardItem, ExternalPaths};
use oryn_core::file_clipboard::{self, BUSY, Backend, Effect};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

type Published = Vec<(Vec<PathBuf>, Effect, String)>;

static PUBLISHED: Mutex<Published> = Mutex::new(Vec::new());
static HELD: Mutex<Option<Effect>> = Mutex::new(None);
static CLEARS: AtomicUsize = AtomicUsize::new(0);

fn record(paths: &[PathBuf], effect: Effect, text: &str) -> Result<(), String> {
    PUBLISHED.lock().push((paths.to_vec(), effect, text.into()));
    *HELD.lock() = Some(effect);
    Ok(())
}

fn refuse(_: &[PathBuf], _: Effect, _: &str) -> Result<(), String> {
    Err(BUSY.into())
}

fn held() -> Option<Effect> {
    *HELD.lock()
}

fn emptied() {
    CLEARS.fetch_add(1, Ordering::SeqCst);
    *HELD.lock() = None;
}

fn install(publish: fn(&[PathBuf], Effect, &str) -> Result<(), String>) {
    PUBLISHED.lock().clear();
    *HELD.lock() = None;
    CLEARS.store(0, Ordering::SeqCst);
    file_clipboard::set_backend(Some(Backend {
        publish,
        effect: held,
        clear: emptied,
    }));
}

pub(super) fn reset() {
    install(record);
}

fn published() -> Published {
    PUBLISHED.lock().clone()
}

fn clears() -> usize {
    CLEARS.load(Ordering::SeqCst)
}

fn files_on_clipboard(cx: &mut TestAppContext, text: Option<&str>, paths: &[PathBuf]) {
    let mut item = ClipboardItem {
        entries: Vec::new(),
    };
    if let Some(text) = text {
        item = ClipboardItem::new_string(text.into());
    }
    item.entries
        .push(ClipboardEntry::ExternalPaths(ExternalPaths(
            paths.iter().cloned().collect(),
        )));
    cx.write_to_clipboard(item);
}

fn emptied_by_windows(cx: &mut TestAppContext) {
    cx.write_to_clipboard(ClipboardItem {
        entries: Vec::new(),
    });
}

fn notice_at(cx: &mut TestAppContext, ws: &Entity<Workspace>, side: usize) -> Option<String> {
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(side)
            .read(cx)
            .notice
            .as_deref()
            .map(str::to_string)
    })
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[gpui_kit::test]
fn copying_hands_the_file_to_other_programs_as_a_copy_with_its_path_as_text(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, CopyItems);
    let path = a.join("notes.txt");
    assert_eq!(
        published(),
        vec![(
            vec![path.clone()],
            Effect::Copy,
            path.to_string_lossy().into_owned()
        )]
    );
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()),
        Some(path.to_string_lossy().into_owned())
    );
    assert_eq!(
        notice_at(cx, &ws, 0).as_deref(),
        Some("1 item copied. Paste with Ctrl+V.")
    );
}

#[gpui_kit::test]
fn cutting_hands_the_file_to_other_programs_as_a_move(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, CutItems);
    let path = a.join("notes.txt");
    assert_eq!(
        published(),
        vec![(
            vec![path.clone()],
            Effect::Move,
            path.to_string_lossy().into_owned()
        )]
    );
    assert!(path.is_file());
}

#[gpui_kit::test]
fn several_files_and_folders_are_handed_over_and_paste_inside_oryn(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir_all(a.join("sub folder")).unwrap();
    std::fs::write(a.join("sub folder").join("inner.txt"), "inner").unwrap();
    std::fs::write(a.join("second file.txt"), "second").unwrap();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, MarkAll);
    send(cx, window, CopyItems);
    let mut handed = published().remove(0).0;
    handed.sort();
    let mut expected = vec![
        a.join("notes.txt"),
        a.join("second file.txt"),
        a.join("sub folder"),
    ];
    expected.sort();
    assert_eq!(handed, expected);
    send(cx, window, SwitchPane);
    send(cx, window, PasteItems);
    settle(cx, &ws, 1);
    assert_eq!(
        names_in(&b),
        vec!["notes.txt", "second file.txt", "sub folder"]
    );
    assert!(b.join("sub folder").join("inner.txt").is_file());
    assert_eq!(names_in(&a).len(), 3);
}

#[gpui_kit::test]
fn names_with_spaces_and_other_alphabets_are_handed_over_whole(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let name = "\u{41c}\u{43e}\u{439} \u{444}\u{430}\u{439}\u{43b} \u{65e5}\u{672c}\u{8a9e}.txt";
    std::fs::write(a.join(name), "x").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, name);
    send(cx, window, CopyItems);
    assert_eq!(published()[0].0, vec![a.join(name)]);
}

#[gpui_kit::test]
fn a_cut_in_oryn_still_moves_on_paste_and_a_second_paste_has_nothing_to_move(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, CutItems);
    let path = a.join("notes.txt");
    files_on_clipboard(
        cx,
        Some(&path.to_string_lossy()),
        std::slice::from_ref(&path),
    );
    send(cx, window, SwitchPane);
    send(cx, window, PasteItems);
    settle(cx, &ws, 1);
    assert_eq!(names_in(&b), vec!["notes.txt"]);
    assert!(!path.exists());
    assert_eq!(clears(), 1);
    emptied_by_windows(cx);
    send(cx, window, PasteItems);
    settle(cx, &ws, 1);
    assert_eq!(names_in(&b), vec!["notes.txt"]);
    assert_eq!(
        notice_at(cx, &ws, 1).as_deref(),
        Some("Cut or copy something first.")
    );
}

#[gpui_kit::test]
fn files_cut_in_another_program_are_moved_when_pasted(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    *HELD.lock() = Some(Effect::Move);
    files_on_clipboard(cx, None, &[a.join("notes.txt")]);
    send(cx, window, SwitchPane);
    send(cx, window, PasteItems);
    settle(cx, &ws, 1);
    assert_eq!(
        std::fs::read_to_string(b.join("notes.txt")).unwrap(),
        "hello"
    );
    assert!(!a.join("notes.txt").exists());
    assert_eq!(clears(), 1);
}

#[gpui_kit::test]
fn files_copied_in_another_program_are_copied_when_pasted(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    *HELD.lock() = Some(Effect::Copy);
    files_on_clipboard(cx, None, &[a.join("notes.txt")]);
    send(cx, window, SwitchPane);
    send(cx, window, PasteItems);
    settle(cx, &ws, 1);
    assert!(b.join("notes.txt").is_file());
    assert!(a.join("notes.txt").is_file());
    assert_eq!(clears(), 0);
}

#[gpui_kit::test]
fn a_second_paste_after_a_cut_in_another_program_moves_nothing_again(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    *HELD.lock() = Some(Effect::Move);
    files_on_clipboard(cx, None, &[a.join("notes.txt")]);
    send(cx, window, SwitchPane);
    send(cx, window, PasteItems);
    settle(cx, &ws, 1);
    emptied_by_windows(cx);
    send(cx, window, PasteItems);
    settle(cx, &ws, 1);
    assert_eq!(names_in(&b), vec!["notes.txt"]);
    assert!(names_in(&a).is_empty());
    assert_eq!(clears(), 1);
    assert_eq!(
        notice_at(cx, &ws, 1).as_deref(),
        Some("Cut or copy something first.")
    );
}

#[gpui_kit::test]
fn files_that_another_program_already_moved_away_are_not_pasted_again(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, CutItems);
    std::fs::remove_file(a.join("notes.txt")).unwrap();
    send(cx, window, SwitchPane);
    send(cx, window, PasteItems);
    settle(cx, &ws, 1);
    assert!(names_in(&b).is_empty());
    assert_eq!(
        notice_at(cx, &ws, 1).as_deref(),
        Some("Cut or copy something first.")
    );
}

#[gpui_kit::test]
fn files_in_an_archive_are_not_handed_over_and_stay_on_the_clipboard_as_text(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    make_zip(&a.join("bundle.zip"));
    let (window, ws) = open(cx, &a, &b);
    double_click(cx, window, "row-bundle.zip");
    cursor_to(cx, &ws, "top.txt");
    send(cx, window, CopyItems);
    assert!(published().is_empty());
    let text = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert!(text.ends_with("top.txt"));
    assert_eq!(
        notice_at(cx, &ws, 0).as_deref(),
        Some("1 item copied. Paste with Ctrl+V.")
    );
}

#[gpui_kit::test]
fn a_clipboard_held_by_another_program_is_reported_in_plain_words(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    install(refuse);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, CopyItems);
    assert_eq!(
        notice_at(cx, &ws, 0).as_deref(),
        Some("Another program is using the clipboard. Try again in a moment.")
    );
    send(cx, window, SwitchPane);
    send(cx, window, PasteItems);
    settle(cx, &ws, 1);
    assert!(a.join("notes.txt").is_file());
    assert_eq!(names_in(&b), vec!["notes.txt"]);
}

#[gpui_kit::test]
fn a_cut_with_only_some_files_gone_still_names_the_missing_one(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("other.txt"), "other").unwrap();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, MarkAll);
    send(cx, window, CutItems);
    std::fs::remove_file(a.join("notes.txt")).unwrap();
    send(cx, window, SwitchPane);
    send(cx, window, PasteItems);
    settle(cx, &ws, 1);
    assert_eq!(names_in(&b), vec!["other.txt"]);
    assert_eq!(
        notice_at(cx, &ws, 1).as_deref(),
        Some("Moved 1 item. 1 failed.")
    );
    assert!(failed_lines(cx, &ws).unwrap()[0].starts_with("notes.txt: "));
}

#[gpui_kit::test]
fn a_copy_with_a_deleted_source_is_left_to_the_job(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, CopyItems);
    std::fs::remove_file(a.join("notes.txt")).unwrap();
    send(cx, window, SwitchPane);
    send(cx, window, PasteItems);
    settle(cx, &ws, 1);
    assert!(names_in(&b).is_empty());
    assert_eq!(
        notice_at(cx, &ws, 1).as_deref(),
        Some("Copied 0 items. 1 failed.")
    );
    assert!(failed_lines(cx, &ws).unwrap()[0].starts_with("notes.txt: "));
}
