use super::*;
use crate::pane::DragItem;

const FILES: usize = 41;

fn crowd() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    for i in 0..FILES - 1 {
        std::fs::write(a.join(format!("file-{i:02}.txt")), "x").unwrap();
    }
    (tmp, a, b)
}

fn set_view(cx: &mut TestAppContext, ws: &Entity<Workspace>, view: ViewMode) {
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.set_view(view, cx))
    });
    cx.run_until_parked();
}

fn items(cx: &mut TestAppContext, ws: &Entity<Workspace>, dir: &Path) -> Vec<(String, DragItem)> {
    cx.update(|cx| {
        let pane = ws.read(cx).pane_at(0).read(cx);
        pane.rows
            .iter()
            .filter(|r| !r.is_parent)
            .map(|r| (r.name.to_string(), pane.drag_item(dir.to_path_buf(), r)))
            .collect()
    })
}

fn names_of(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

fn every_selected_row_shares_one_list(cx: &mut TestAppContext, view: ViewMode) {
    let _serial = serial();
    let (_tmp, a, b) = crowd();
    let (window, ws) = open(cx, &a, &b);
    set_view(cx, &ws, view);
    send(cx, window, crate::actions::MarkAll);

    let first = items(cx, &ws, &a);
    let second = items(cx, &ws, &a);
    assert_eq!(first.len(), FILES);
    for (_, item) in first.iter().chain(second.iter()) {
        assert!(item.shares_list_with(&first[0].1));
    }
    let mut expected: Vec<String> = first.iter().map(|(n, _)| n.clone()).collect();
    expected.sort();
    assert_eq!(names_of(&first[3].1.paths()), expected);
}

#[gpui_kit::test]
fn list_rows_of_a_fully_selected_folder_share_one_list_of_paths(cx: &mut TestAppContext) {
    every_selected_row_shares_one_list(cx, ViewMode::List);
}

#[gpui_kit::test]
fn grid_tiles_of_a_fully_selected_folder_share_one_list_of_paths(cx: &mut TestAppContext) {
    every_selected_row_shares_one_list(cx, ViewMode::Grid);
}

#[gpui_kit::test]
fn column_rows_of_a_fully_selected_folder_share_one_list_of_paths(cx: &mut TestAppContext) {
    every_selected_row_shares_one_list(cx, ViewMode::Columns);
}

#[gpui_kit::test]
fn a_row_that_is_not_selected_drags_only_itself(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = crowd();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::MarkAll);
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, _| p.selection.toggle("file-07.txt"))
    });

    let all = items(cx, &ws, &a);
    let (_, left_out) = all.iter().find(|(n, _)| n == "file-07.txt").unwrap();
    let (_, picked) = all.iter().find(|(n, _)| n == "file-08.txt").unwrap();
    assert_eq!(left_out.paths(), [a.join("file-07.txt")]);
    assert!(!left_out.shares_list_with(picked));
    assert_eq!(picked.paths().len(), FILES - 1);
    assert!(!names_of(&picked.paths()).contains(&"file-07.txt".to_string()));
}

#[gpui_kit::test]
fn changing_the_selection_gives_the_rows_a_fresh_list(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = crowd();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::MarkAll);
    let before = items(cx, &ws, &a);

    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, _| p.selection.toggle("file-07.txt"))
    });
    let after = items(cx, &ws, &a);
    assert!(!after[1].1.shares_list_with(&before[1].1));
    assert_eq!(after[1].1.paths().len(), before[1].1.paths().len() - 1);
}

#[gpui_kit::test]
fn a_selection_in_another_folder_does_not_reuse_the_list_of_this_one(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = crowd();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::MarkAll);
    let here = items(cx, &ws, &a);
    let elsewhere = items(cx, &ws, &b);
    assert_eq!(here[0].1.paths().len(), FILES);
    assert_eq!(elsewhere[0].1.paths(), [b.join(&elsewhere[0].0)]);
}

#[gpui_kit::test]
fn a_drag_of_a_selected_row_keeps_the_sorted_order_of_the_selection(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = crowd();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::MarkAll);
    let targets = cx.update(|cx| ws.read(cx).pane_at(0).read(cx).targets());
    let dragged = items(cx, &ws, &a)[5].1.paths();
    assert_eq!(dragged, targets);
    assert!(dragged.windows(2).all(|w| w[0] < w[1]));
}
