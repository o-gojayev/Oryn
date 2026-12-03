use super::*;
use crate::pane::ViewMode;
use gpui_kit::{ScrollDelta, ScrollEvent, point};
use oryn_core::ui::arrange::SortField;

fn files(dir: &Path, names: impl IntoIterator<Item = String>) {
    for name in names {
        std::fs::write(dir.join(name), "x").unwrap();
    }
}

fn many(dir: &Path) {
    files(dir, (0..300).map(|i| format!("file{i:03}.txt")));
}

fn refresh(cx: &mut TestAppContext, ws: &Entity<Workspace>) {
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.refresh(None, cx))
    });
    cx.run_until_parked();
}

fn error_of(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Option<String> {
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .read(cx)
            .error
            .as_deref()
            .map(str::to_string)
    })
}

fn cursor_name(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String {
    cx.update(|cx| {
        let pane = ws.read(cx).pane_at(0);
        let p = pane.read(cx);
        p.row_at_cursor().unwrap().name.to_string()
    })
}

fn selected(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> {
    cx.update(|cx| {
        let pane = ws.read(cx).pane_at(0);
        let mut names: Vec<String> = pane
            .read(cx)
            .selection
            .names()
            .map(str::to_string)
            .collect();
        names.sort();
        names
    })
}

fn scroll_away(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) {
    let position = bounds_of(cx, window, sel).center();
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0.0, -60.0)),
        ..Default::default()
    });
    v.run_until_parked();
}

fn visible_files(cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<usize> {
    frame(cx, window);
    frame(cx, window);
    let mut v = VisualTestContext::from_window(window, cx);
    (0..300)
        .filter(|i| {
            v.debug_bounds(leak(format!("row-file{i:03}.txt")))
                .is_some()
        })
        .collect()
}

fn on_screen(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) -> bool {
    frame(cx, window);
    let mut v = VisualTestContext::from_window(window, cx);
    v.debug_bounds(leak(format!("row-{name}"))).is_some()
}

#[gpui_kit::test]
pub(crate) fn a_good_refresh_clears_the_error_of_a_folder_that_was_away(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let (_window, ws) = open(cx, &a, &b);
    let away = tmp.path().join("away");
    std::fs::rename(&a, &away).unwrap();
    refresh(cx, &ws);
    assert!(
        error_of(cx, &ws)
            .unwrap()
            .starts_with("Can't open this folder")
    );
    refresh(cx, &ws);
    assert!(error_of(cx, &ws).is_some());
    std::fs::rename(&away, &a).unwrap();
    refresh(cx, &ws);
    assert_eq!(error_of(cx, &ws), None);
    assert!(cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .read(cx)
            .rows
            .iter()
            .any(|r| r.name.as_ref() == "notes.txt")
    }));
}

#[gpui_kit::test]
pub(crate) fn a_refresh_does_not_scroll_the_list(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    many(&a);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "file000.txt");
    scroll_away(cx, window, "row-file000.txt");
    let before = visible_files(cx, window);
    assert!(!before.is_empty() && !before.contains(&0), "{before:?}");
    std::fs::write(a.join("zz-new.txt"), "x").unwrap();
    refresh(cx, &ws);
    assert_eq!(visible_files(cx, window), before);
    assert_eq!(cursor_name(cx, &ws), "file000.txt");
}

#[gpui_kit::test]
pub(crate) fn a_refresh_does_not_scroll_the_grid(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    many(&a);
    let (window, ws) = open(cx, &a, &b);
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.set_view(ViewMode::Grid, cx))
    });
    cursor_to(cx, &ws, "file000.txt");
    scroll_away(cx, window, "row-file000.txt");
    let before = visible_files(cx, window);
    assert!(!before.is_empty() && !before.contains(&0), "{before:?}");
    std::fs::write(a.join("zz-new.txt"), "x").unwrap();
    refresh(cx, &ws);
    assert_eq!(visible_files(cx, window), before);
    assert_eq!(cursor_name(cx, &ws), "file000.txt");
}

#[gpui_kit::test]
pub(crate) fn a_vanished_cursor_file_moves_the_cursor_to_its_neighbour(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    files(&a, (1..=9).map(|i| format!("f{i}.txt")));
    let (_window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "f5.txt");
    std::fs::remove_file(a.join("f5.txt")).unwrap();
    refresh(cx, &ws);
    assert_eq!(cursor_name(cx, &ws), "f6.txt");
}

#[gpui_kit::test]
pub(crate) fn a_shift_selection_goes_on_from_its_start_after_a_refresh(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    files(&a, (1..=9).map(|i| format!("f{i}.txt")));
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "f2.txt");
    for _ in 0..3 {
        send(cx, window, crate::actions::SelectDown);
    }
    std::fs::write(a.join("f0.txt"), "x").unwrap();
    refresh(cx, &ws);
    assert_eq!(cursor_name(cx, &ws), "f5.txt");
    send(cx, window, crate::actions::SelectUp);
    assert_eq!(cursor_name(cx, &ws), "f4.txt");
    assert_eq!(selected(cx, &ws), ["f2.txt", "f3.txt", "f4.txt"]);
}

#[gpui_kit::test]
pub(crate) fn reveal_still_scrolls_to_the_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    many(&a);
    let (window, ws) = open(cx, &a, &b);
    assert!(!on_screen(cx, window, "file250.txt"));
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.reveal(&a.join("file250.txt"), cx))
    });
    cx.run_until_parked();
    assert_eq!(cursor_name(cx, &ws), "file250.txt");
    assert!(on_screen(cx, window, "file250.txt"));
}

#[gpui_kit::test]
pub(crate) fn a_rename_still_scrolls_to_the_new_name(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    many(&a);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "file000.txt");
    send(cx, window, crate::actions::RenameItem);
    type_into_dialog(cx, window, &ws, "zzz.txt");
    click(cx, window, "dialog-Rename");
    cx.run_until_parked();
    assert_eq!(cursor_name(cx, &ws), "zzz.txt");
    assert!(on_screen(cx, window, "zzz.txt"));
}

#[gpui_kit::test]
pub(crate) fn a_deleted_file_does_not_come_back_with_a_shift_selection(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    files(&a, (1..=9).map(|i| format!("f{i}.txt")));
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "f1.txt");
    send(cx, window, crate::actions::ToggleMark);
    cursor_to(cx, &ws, "f4.txt");
    send(cx, window, crate::actions::SelectDown);
    assert_eq!(selected(cx, &ws), ["f1.txt", "f4.txt", "f5.txt"]);
    std::fs::remove_file(a.join("f1.txt")).unwrap();
    refresh(cx, &ws);
    send(cx, window, crate::actions::SelectDown);
    assert_eq!(selected(cx, &ws), ["f4.txt", "f5.txt", "f6.txt"]);
}

#[gpui_kit::test]
pub(crate) fn measured_folder_sizes_do_not_scroll_a_list_sorted_by_size(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    many(&a);
    std::fs::create_dir(a.join("album")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.sort_by(SortField::Size, cx))
    });
    cursor_to(cx, &ws, "file000.txt");
    scroll_away(cx, window, "row-file000.txt");
    let before = visible_files(cx, window);
    assert!(!before.is_empty() && !before.contains(&0), "{before:?}");
    run_command(cx, window, "Calculate Folder Sizes");
    cx.run_until_parked();
    assert_eq!(visible_files(cx, window), before);
    assert_eq!(cursor_name(cx, &ws), "file000.txt");
}

#[gpui_kit::test]
pub(crate) fn media_values_keep_the_start_of_a_shift_selection(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    for (name, side) in [("a.png", 10), ("b.png", 20), ("c.png", 30), ("d.png", 40)] {
        image::RgbImage::new(side, side).save(a.join(name)).unwrap();
    }
    let (window, ws) = open(cx, &a, &b);
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.sort_by(SortField::Dimensions, cx))
    });
    cx.run_until_parked();
    cursor_to(cx, &ws, "b.png");
    send(cx, window, crate::actions::SelectDown);
    assert_eq!(selected(cx, &ws), ["b.png", "c.png"]);
    image::RgbImage::new(5, 5).save(a.join("new.png")).unwrap();
    refresh(cx, &ws);
    send(cx, window, crate::actions::SelectDown);
    assert_eq!(selected(cx, &ws), ["b.png", "c.png", "d.png"]);
}
