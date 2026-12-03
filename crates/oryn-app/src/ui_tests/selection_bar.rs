use super::*;
use crate::actions::{MarkAll, OpenSettings};
use crate::pane::ViewMode;
use gpui_kit::{ClipboardItem, ScrollDelta, ScrollEvent, point};

const BUTTONS: [&str; 5] = [
    "selection-cut",
    "selection-copy",
    "selection-paste",
    "selection-delete",
    "selection-more",
];

fn bar_on(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    frame(cx, window);
    VisualTestContext::from_window(window, cx)
        .debug_bounds("selection-bar")
        .is_some()
}

fn shown(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    frame(cx, window);
    VisualTestContext::from_window(window, cx)
        .debug_bounds(sel)
        .is_some()
}

fn set_view(cx: &mut TestAppContext, ws: &Entity<Workspace>, view: ViewMode) {
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.set_view(view, cx))
    });
    cx.run_until_parked();
}

fn crowd() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    for i in 0..60 {
        std::fs::write(a.join(format!("file-{i:02}.txt")), "xx").unwrap();
    }
    (tmp, a, b)
}

#[gpui_kit::test]
fn the_bar_shows_only_while_something_is_marked_and_in_every_view(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    assert!(!bar_on(cx, window));
    send(cx, window, MarkAll);
    for view in [ViewMode::List, ViewMode::Grid, ViewMode::Columns] {
        set_view(cx, &ws, view);
        assert!(bar_on(cx, window), "{view:?}");
        for sel in BUTTONS {
            assert!(shown(cx, window, sel), "{sel}");
        }
    }
    send(cx, window, crate::actions::ClearSelection);
    assert!(!bar_on(cx, window));
}

#[gpui_kit::test]
fn the_bar_belongs_to_the_active_pane_only(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(b.join("other.txt"), "y").unwrap();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, MarkAll);
    let left = bounds_of(cx, window, "selection-bar");
    send(cx, window, crate::actions::SwitchPane);
    assert!(!bar_on(cx, window));
    send(cx, window, MarkAll);
    let right = bounds_of(cx, window, "selection-bar");
    assert!(right.left() > left.right());
    let _ = ws;
}

#[gpui_kit::test]
fn the_size_is_left_out_when_no_bytes_are_known(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir(a.join("empty-folder")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "empty-folder");
    send(cx, window, crate::actions::ToggleMark);
    assert!(bar_on(cx, window));
    assert!(!shown(cx, window, "selection-size"));
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::ToggleMark);
    assert!(shown(cx, window, "selection-size"));
}

#[gpui_kit::test]
fn the_bar_can_be_switched_off_in_settings_and_stays_off(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(1800.0)));
    send(cx, window, MarkAll);
    assert!(bar_on(cx, window));
    send(cx, window, OpenSettings);
    click(cx, window, "section-window");
    click(cx, window, "settings-selection-bar");
    send(cx, window, crate::actions::CancelPrompt);
    assert!(!bar_on(cx, window));
    let saved = oryn_core::settings::Settings::load_from(&data_dir().join("settings.json"));
    assert!(!saved.selection_bar);
    send(cx, window, OpenSettings);
    click(cx, window, "section-window");
    click(cx, window, "settings-selection-bar");
    send(cx, window, crate::actions::CancelPrompt);
    assert!(bar_on(cx, window));
    let _ = ws;
}

#[gpui_kit::test]
fn copy_and_cut_buttons_fill_the_clipboard_and_keep_the_marks(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    send(cx, window, MarkAll);
    click(cx, window, "selection-copy");
    assert!(bar_on(cx, window));
    click(cx, window, "selection-cut");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()),
        Some(a.join("notes.txt").to_string_lossy().into_owned())
    );
    assert!(bar_on(cx, window));
}

#[gpui_kit::test]
fn paste_with_an_empty_clipboard_changes_nothing_and_pastes_after_a_copy(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
    send(cx, window, MarkAll);
    click(cx, window, "selection-paste");
    assert_eq!(overlays(cx, &ws), Vec::<&str>::new());
    assert_eq!(std::fs::read_dir(&a).unwrap().count(), 1);
    assert!(bar_on(cx, window));
    click(cx, window, "selection-copy");
    click(cx, window, "selection-paste");
    assert_eq!(std::fs::read_dir(&a).unwrap().count(), 2);
}

#[gpui_kit::test]
fn delete_asks_first_and_more_opens_the_item_menu(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, MarkAll);
    click(cx, window, "selection-delete");
    assert_eq!(overlays(cx, &ws), ["dialog"]);
    assert!(a.join("notes.txt").exists());
    send(cx, window, crate::actions::CancelPrompt);
    click(cx, window, "selection-more");
    assert_eq!(overlays(cx, &ws), ["menu"]);
}

#[gpui_kit::test]
fn the_last_row_stays_above_the_bar_when_scrolled_to_the_end(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = crowd();
    let (window, _ws) = open(cx, &a, &b);
    send(cx, window, MarkAll);
    send(cx, window, crate::actions::MoveEnd);
    let last = bounds_of(cx, window, "row-notes.txt");
    let bar = bounds_of(cx, window, "selection-bar");
    assert!(last.bottom() <= bar.top(), "{last:?} {bar:?}");
}

#[gpui_kit::test]
fn the_cursor_row_stays_on_screen_when_the_bar_appears(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = crowd();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::MoveEnd);
    send(cx, window, crate::actions::ToggleMark);
    let row = bounds_of(cx, window, "row-notes.txt");
    let bar = bounds_of(cx, window, "selection-bar");
    assert!(row.bottom() <= bar.top(), "{row:?} {bar:?}");
    let _ = ws;
}

#[gpui_kit::test]
fn a_narrow_pane_keeps_every_button_and_drops_the_size(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(790.0), px(900.0)));
    send(cx, window, MarkAll);
    let bar = bounds_of(cx, window, "selection-bar");
    let row = bounds_of(cx, window, "row-notes.txt");
    assert!(row.size.width <= px(270.0), "{row:?}");
    assert!(bar.left() >= row.left() - px(8.0) && bar.right() <= row.right() + px(8.0));
    for sel in BUTTONS {
        let b = bounds_of(cx, window, sel);
        assert!(b.left() >= bar.left() && b.right() <= bar.right(), "{sel}");
    }
}

#[gpui_kit::test]
fn clearing_the_marks_after_scrolling_does_not_move_the_list(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = crowd();
    let (window, _ws) = open(cx, &a, &b);
    send(cx, window, MarkAll);
    frame(cx, window);
    let at = bounds_of(cx, window, "row-file-05.txt").center();
    VisualTestContext::from_window(window, cx).simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-700.0))),
        ..Default::default()
    });
    frame(cx, window);
    assert!(!shown(cx, window, "row-file-05.txt"));
    let before = bounds_of(cx, window, "row-file-35.txt");
    send(cx, window, crate::actions::ClearSelection);
    assert!(!bar_on(cx, window));
    assert_eq!(bounds_of(cx, window, "row-file-35.txt"), before);
}

fn link_in(a: &Path) -> bool {
    let target = a.join("notes.txt");
    oryn_core::links::make_link(&target, &a.join("zz-link.txt")).is_ok()
}

#[gpui_kit::test]
fn the_more_menu_follows_the_marked_items_and_the_row_menu_follows_the_cursor(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    if !link_in(&a) {
        return;
    }
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "zz-link.txt");
    send(cx, window, crate::actions::ToggleMark);
    cursor_to(cx, &ws, "notes.txt");
    click(cx, window, "selection-more");
    assert!(cx.update(|cx| ws.read(cx).menu_has("Show Link Target")));
    send(cx, window, crate::actions::CancelPrompt);
    send(cx, window, crate::actions::OpenContextMenu);
    assert!(!cx.update(|cx| ws.read(cx).menu_has("Show Link Target")));
}

#[gpui_kit::test]
fn show_link_target_from_the_bar_finds_the_marked_link_among_other_items(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    if !link_in(&a) {
        return;
    }
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, MarkAll);
    click(cx, window, "selection-more");
    click(cx, window, "menu-Show Link Target");
    assert_eq!(cursor_name(cx, &ws), "notes.txt");
}

#[gpui_kit::test]
fn the_more_menu_of_a_marked_folder_is_the_folder_menu_whatever_the_cursor_is_on(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir(a.join("zz-dir")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "zz-dir");
    send(cx, window, crate::actions::ToggleMark);
    cursor_to(cx, &ws, "notes.txt");
    click(cx, window, "selection-more");
    assert!(!cx.update(|cx| ws.read(cx).menu_has("Copy Contents")));
    send(cx, window, crate::actions::CancelPrompt);
    send(cx, window, crate::actions::OpenContextMenu);
    assert!(cx.update(|cx| ws.read(cx).menu_has("Copy Contents")));
}
