use super::*;
use crate::actions::{
    ConfirmPrompt, CopyItems, CopyToOther, CutItems, MarkAll, MoveToOther, PasteItems, SwitchPane,
};
use gpui_kit::{ClipboardEntry, ClipboardItem, ExternalPaths};
use oryn_core::file_clipboard::{self, BUSY, Backend, Effect};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

type Published = Vec<(Vec<PathBuf>, Effect, String)>;

static PUBLISHED: Mutex<Published> = Mutex::new(Vec::new());
static CUT: Mutex<Option<Vec<PathBuf>>> = Mutex::new(None);
static CLEARS: AtomicUsize = AtomicUsize::new(0);

fn record(paths: &[PathBuf], effect: Effect, text: &str) -> Result<(), String> {
    PUBLISHED.lock().push((paths.to_vec(), effect, text.into()));
    *CUT.lock() = (effect == Effect::Move).then(|| paths.to_vec());
    Ok(())
}

fn refuse(_: &[PathBuf], _: Effect, _: &str) -> Result<(), String> {
    Err(BUSY.into())
}

fn cut_on_clipboard() -> Option<Vec<PathBuf>> {
    CUT.lock().clone()
}

fn emptied() {
    CLEARS.fetch_add(1, Ordering::SeqCst);
    *CUT.lock() = None;
}

fn install(publish: fn(&[PathBuf], Effect, &str) -> Result<(), String>) {
    PUBLISHED.lock().clear();
    *CUT.lock() = None;
    CLEARS.store(0, Ordering::SeqCst);
    file_clipboard::set_backend(Some(Backend {
        publish,
        cut: cut_on_clipboard,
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

fn cut_elsewhere(cx: &mut TestAppContext, paths: &[PathBuf]) {
    *CUT.lock() = Some(paths.to_vec());
    files_on_clipboard(cx, None, paths);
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
    cut_elsewhere(cx, &[a.join("notes.txt")]);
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
    *CUT.lock() = None;
    files_on_clipboard(cx, None, &[a.join("notes.txt")]);
    send(cx, window, SwitchPane);
    send(cx, window, PasteItems);
    settle(cx, &ws, 1);
    assert!(b.join("notes.txt").is_file());
    assert!(a.join("notes.txt").is_file());
    assert_eq!(clears(), 0);
}

#[gpui_kit::test]
fn files_copied_in_another_program_stay_copies_when_another_cut_is_on_the_clipboard(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("other.txt"), "other").unwrap();
    let (window, ws) = open(cx, &a, &b);
    *CUT.lock() = Some(vec![a.join("other.txt")]);
    files_on_clipboard(cx, None, &[a.join("notes.txt")]);
    send(cx, window, SwitchPane);
    send(cx, window, PasteItems);
    settle(cx, &ws, 1);
    assert_eq!(names_in(&b), vec!["notes.txt"]);
    assert!(a.join("notes.txt").is_file());
    assert!(a.join("other.txt").is_file());
    assert_eq!(clears(), 0);
}

#[gpui_kit::test]
fn a_second_paste_after_a_cut_in_another_program_moves_nothing_again(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cut_elsewhere(cx, &[a.join("notes.txt")]);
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
fn moving_one_file_of_a_cut_in_another_program_keeps_the_clipboard_for_the_rest(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("other.txt"), "other").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cut_elsewhere(cx, &[a.join("notes.txt"), a.join("other.txt")]);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, MoveToOther);
    dispatch_now(cx, window, ConfirmPrompt);
    cx.run_until_parked();
    settle(cx, &ws, 1);
    assert_eq!(names_in(&b), vec!["notes.txt"]);
    let rest = vec![a.join("other.txt")];
    let text = rest[0].to_string_lossy().into_owned();
    assert_eq!(published(), vec![(rest.clone(), Effect::Move, text)]);
    assert_eq!(cut_on_clipboard(), Some(rest.clone()));
    std::fs::write(a.join("notes.txt"), "new").unwrap();
    files_on_clipboard(cx, None, &rest);
    paste_on_other_pane(cx, window, &ws);
    settle(cx, &ws, 1);
    assert_eq!(names_in(&b), vec!["notes.txt", "other.txt"]);
    assert_eq!(std::fs::read_to_string(a.join("notes.txt")).unwrap(), "new");
    assert_eq!(cut_on_clipboard(), None);
}

#[gpui_kit::test]
fn moving_one_file_of_a_cut_in_oryn_leaves_only_the_rest_for_the_next_paste(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("other.txt"), "other").unwrap();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, MarkAll);
    send(cx, window, CutItems);
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .clone()
            .update(cx, |p, _| p.clear_marks())
    });
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, MoveToOther);
    dispatch_now(cx, window, ConfirmPrompt);
    cx.run_until_parked();
    settle(cx, &ws, 1);
    std::fs::write(a.join("notes.txt"), "new").unwrap();
    paste_on_other_pane(cx, window, &ws);
    settle(cx, &ws, 1);
    assert!(b.join("other.txt").is_file());
    assert_eq!(std::fs::read_to_string(a.join("notes.txt")).unwrap(), "new");
}

#[gpui_kit::test]
fn a_new_file_with_the_name_of_a_moved_one_is_not_moved_by_the_next_paste(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cut_elsewhere(cx, &[a.join("notes.txt")]);
    let again = a.join("notes.txt");
    crate::workspace::after_next_job(move || std::fs::write(again, "new").unwrap());
    paste_on_other_pane(cx, window, &ws);
    settle(cx, &ws, 1);
    assert_eq!(names_in(&b), vec!["notes.txt"]);
    assert_eq!(clears(), 1);
    assert_eq!(cut_on_clipboard(), None);
    assert_eq!(std::fs::read_to_string(a.join("notes.txt")).unwrap(), "new");
}

#[gpui_kit::test]
fn a_cut_in_oryn_is_used_up_when_a_new_file_takes_the_name_of_the_moved_one(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, CutItems);
    let again = a.join("notes.txt");
    crate::workspace::after_next_job(move || std::fs::write(again, "new").unwrap());
    paste_on_other_pane(cx, window, &ws);
    settle(cx, &ws, 1);
    std::fs::remove_file(b.join("notes.txt")).unwrap();
    send(cx, window, PasteItems);
    cx.run_until_parked();
    settle(cx, &ws, 1);
    assert!(!b.join("notes.txt").exists());
    assert_eq!(std::fs::read_to_string(a.join("notes.txt")).unwrap(), "new");
}

#[gpui_kit::test]
fn a_cut_whose_move_is_cancelled_in_the_queue_stays_on_the_clipboard(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("other.txt"), "other").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cut_elsewhere(cx, &[a.join("other.txt")]);
    let first = crate::workspace::hold_next_job();
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, CopyToOther);
    dispatch_now(cx, window, ConfirmPrompt);
    cursor_to(cx, &ws, "other.txt");
    send(cx, window, MoveToOther);
    dispatch_now(cx, window, ConfirmPrompt);
    frame(cx, window);
    bounds_of(cx, window, "queue-row-0");
    click(cx, window, "queue-cancel-0");
    first.send(()).unwrap();
    cx.run_until_parked();
    settle(cx, &ws, 1);
    assert!(a.join("other.txt").is_file());
    assert_eq!(clears(), 0);
    assert_eq!(cut_on_clipboard(), Some(vec![a.join("other.txt")]));
}

#[gpui_kit::test]
fn a_cut_that_changed_on_the_clipboard_during_its_move_is_not_cleared(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("other.txt"), "other").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cut_elsewhere(cx, &[a.join("notes.txt")]);
    let first = crate::workspace::hold_next_job();
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, MoveToOther);
    dispatch_now(cx, window, ConfirmPrompt);
    cx.run_until_parked();
    cut_elsewhere(cx, &[a.join("other.txt")]);
    first.send(()).unwrap();
    cx.run_until_parked();
    settle(cx, &ws, 1);
    assert_eq!(names_in(&b), vec!["notes.txt"]);
    assert_eq!(clears(), 0);
    assert_eq!(cut_on_clipboard(), Some(vec![a.join("other.txt")]));
}

#[gpui_kit::test]
fn a_cut_in_oryn_survives_a_cancelled_move_and_can_still_be_pasted(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("other.txt"), "other").unwrap();
    let (window, ws) = open(cx, &a, &b);
    let first = crate::workspace::hold_next_job();
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, CopyToOther);
    dispatch_now(cx, window, ConfirmPrompt);
    cursor_to(cx, &ws, "other.txt");
    send(cx, window, CutItems);
    send(cx, window, MoveToOther);
    dispatch_now(cx, window, ConfirmPrompt);
    frame(cx, window);
    bounds_of(cx, window, "queue-row-0");
    click(cx, window, "queue-cancel-0");
    first.send(()).unwrap();
    cx.run_until_parked();
    settle(cx, &ws, 1);
    assert!(a.join("other.txt").is_file());
    assert_eq!(clears(), 0);

    assert_eq!(cx.update(|cx| ws.read(cx).active_for_test()), 1);
    send(cx, window, PasteItems);
    settle(cx, &ws, 1);
    assert_eq!(names_in(&b), vec!["notes.txt", "other.txt"]);
    assert!(!a.join("other.txt").exists());
}

fn paste_on_other_pane(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>) {
    if cx.update(|cx| ws.read(cx).active_for_test()) != 1 {
        send(cx, window, SwitchPane);
    }
    send(cx, window, PasteItems);
}

fn queued(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> {
    cx.update(|cx| ws.read(cx).waiting_for_test())
}

#[gpui_kit::test]
fn a_paste_of_a_cut_still_moving_from_another_program_starts_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cut_elsewhere(cx, &[a.join("notes.txt")]);
    let first = crate::workspace::hold_next_job();
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, MoveToOther);
    dispatch_now(cx, window, ConfirmPrompt);
    cx.run_until_parked();
    paste_on_other_pane(cx, window, &ws);
    cx.run_until_parked();
    assert!(dialog_kind_of(cx, &ws).is_none());
    assert_eq!(queued(cx, &ws), Vec::<String>::new());
    assert_eq!(
        notice_at(cx, &ws, 1).as_deref(),
        Some("These files are already being moved.")
    );
    first.send(()).unwrap();
    cx.run_until_parked();
    settle(cx, &ws, 1);
    assert_eq!(names_in(&b), vec!["notes.txt"]);
    assert_eq!(clears(), 1);
}

#[gpui_kit::test]
fn a_paste_of_a_part_of_a_cut_still_moving_starts_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("other.txt"), "other").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cut_elsewhere(cx, &[a.join("notes.txt"), a.join("other.txt")]);
    let first = crate::workspace::hold_next_job();
    cursor_to(cx, &ws, "other.txt");
    send(cx, window, MoveToOther);
    dispatch_now(cx, window, ConfirmPrompt);
    cx.run_until_parked();
    cut_elsewhere(cx, &[a.join("other.txt")]);
    paste_on_other_pane(cx, window, &ws);
    cx.run_until_parked();
    assert_eq!(queued(cx, &ws), Vec::<String>::new());
    assert_eq!(
        notice_at(cx, &ws, 1).as_deref(),
        Some("These files are already being moved.")
    );
    first.send(()).unwrap();
    cx.run_until_parked();
    settle(cx, &ws, 1);
    assert_eq!(names_in(&b), vec!["other.txt"]);
    assert_eq!(cut_on_clipboard(), None);
}

#[gpui_kit::test]
fn a_paste_of_another_file_of_the_cut_is_not_held_back(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("other.txt"), "other").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cut_elsewhere(cx, &[a.join("notes.txt"), a.join("other.txt")]);
    let first = crate::workspace::hold_next_job();
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, MoveToOther);
    dispatch_now(cx, window, ConfirmPrompt);
    cx.run_until_parked();
    cut_elsewhere(cx, &[a.join("other.txt")]);
    paste_on_other_pane(cx, window, &ws);
    first.send(()).unwrap();
    cx.run_until_parked();
    settle(cx, &ws, 1);
    assert_eq!(names_in(&b), vec!["notes.txt", "other.txt"]);
}

#[gpui_kit::test]
fn a_busy_clipboard_keeps_the_whole_cut_when_only_a_part_moved(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("other.txt"), "other").unwrap();
    let (window, ws) = open(cx, &a, &b);
    install(refuse);
    let both = [a.join("notes.txt"), a.join("other.txt")];
    cut_elsewhere(cx, &both);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, MoveToOther);
    dispatch_now(cx, window, ConfirmPrompt);
    cx.run_until_parked();
    settle(cx, &ws, 1);
    assert_eq!(names_in(&b), vec!["notes.txt"]);
    assert_eq!(clears(), 0);
    assert_eq!(cut_on_clipboard(), Some(both.to_vec()));
}

#[gpui_kit::test]
fn a_paste_of_a_cut_still_moving_from_oryn_starts_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, CutItems);
    let first = crate::workspace::hold_next_job();
    send(cx, window, MoveToOther);
    dispatch_now(cx, window, ConfirmPrompt);
    cx.run_until_parked();
    paste_on_other_pane(cx, window, &ws);
    cx.run_until_parked();
    assert!(dialog_kind_of(cx, &ws).is_none());
    assert_eq!(queued(cx, &ws), Vec::<String>::new());
    assert_eq!(
        notice_at(cx, &ws, 1).as_deref(),
        Some("These files are already being moved.")
    );
    first.send(()).unwrap();
    cx.run_until_parked();
    settle(cx, &ws, 1);
    assert_eq!(names_in(&b), vec!["notes.txt"]);
}

#[gpui_kit::test]
fn a_paste_of_a_cut_waiting_in_the_queue_starts_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("second.txt"), "second").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cut_elsewhere(cx, &[a.join("notes.txt")]);
    let first = crate::workspace::hold_next_job();
    cursor_to(cx, &ws, "second.txt");
    send(cx, window, CopyToOther);
    dispatch_now(cx, window, ConfirmPrompt);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, MoveToOther);
    dispatch_now(cx, window, ConfirmPrompt);
    cx.run_until_parked();
    assert_eq!(queued(cx, &ws).len(), 1);
    paste_on_other_pane(cx, window, &ws);
    cx.run_until_parked();
    assert!(dialog_kind_of(cx, &ws).is_none());
    assert_eq!(queued(cx, &ws).len(), 1);
    assert_eq!(
        notice_at(cx, &ws, 1).as_deref(),
        Some("These files are already being moved.")
    );
    first.send(()).unwrap();
    cx.run_until_parked();
    settle(cx, &ws, 1);
    assert_eq!(names_in(&b), vec!["notes.txt", "second.txt"]);
    assert_eq!(clears(), 1);
}

#[gpui_kit::test]
fn a_paste_of_a_cut_whose_queued_move_was_cancelled_works_again(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("second.txt"), "second").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cut_elsewhere(cx, &[a.join("notes.txt")]);
    let first = crate::workspace::hold_next_job();
    cursor_to(cx, &ws, "second.txt");
    send(cx, window, CopyToOther);
    dispatch_now(cx, window, ConfirmPrompt);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, MoveToOther);
    dispatch_now(cx, window, ConfirmPrompt);
    frame(cx, window);
    bounds_of(cx, window, "queue-row-0");
    click(cx, window, "queue-cancel-0");
    assert_eq!(queued(cx, &ws), Vec::<String>::new());
    paste_on_other_pane(cx, window, &ws);
    cx.run_until_parked();
    assert_eq!(queued(cx, &ws).len(), 1);
    first.send(()).unwrap();
    cx.run_until_parked();
    settle(cx, &ws, 1);
    assert_eq!(names_in(&b), vec!["notes.txt", "second.txt"]);
    assert_eq!(clears(), 1);
}

#[gpui_kit::test]
fn a_paste_of_another_cut_while_a_move_runs_is_not_held_back(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("second.txt"), "second").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cut_elsewhere(cx, &[a.join("notes.txt")]);
    let first = crate::workspace::hold_next_job();
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, MoveToOther);
    dispatch_now(cx, window, ConfirmPrompt);
    cx.run_until_parked();
    cut_elsewhere(cx, &[a.join("second.txt")]);
    paste_on_other_pane(cx, window, &ws);
    cx.run_until_parked();
    assert_eq!(queued(cx, &ws).len(), 1);
    assert_ne!(
        notice_at(cx, &ws, 1).as_deref(),
        Some("These files are already being moved.")
    );
    first.send(()).unwrap();
    cx.run_until_parked();
    settle(cx, &ws, 1);
    assert_eq!(names_in(&b), vec!["notes.txt", "second.txt"]);
}

#[gpui_kit::test]
fn a_copy_of_files_that_are_being_moved_is_not_held_back(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cut_elsewhere(cx, &[a.join("notes.txt")]);
    let first = crate::workspace::hold_next_job();
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, MoveToOther);
    dispatch_now(cx, window, ConfirmPrompt);
    cx.run_until_parked();
    *CUT.lock() = None;
    paste_on_other_pane(cx, window, &ws);
    cx.run_until_parked();
    assert_ne!(
        notice_at(cx, &ws, 1).as_deref(),
        Some("These files are already being moved.")
    );
    first.send(()).unwrap();
    cx.run_until_parked();
    settle(cx, &ws, 1);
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
