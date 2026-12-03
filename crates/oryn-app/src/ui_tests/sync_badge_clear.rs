use super::*;
use crate::actions::{ViewColumns, ViewGrid, ViewList};

fn trees() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let (tmp, a, b) = dirs();
    std::fs::create_dir_all(a.join("x")).unwrap();
    std::fs::create_dir_all(b.join("x")).unwrap();
    for name in ["f00.txt", "f01.txt", "f02.txt"] {
        std::fs::write(a.join(name), "x").unwrap();
    }
    (tmp, a, b)
}

fn assert_pill_clear_of_last_row(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &str,
    last: &'static str,
) {
    let pill = bounds_of(cx, window, "sync-badge-0");
    let row = bounds_of(cx, window, last);
    assert!(
        pill.top() >= row.bottom(),
        "{view}: pill {pill:?} covers the last row {row:?}"
    );
}

fn resize_to(cx: &mut TestAppContext, window: AnyWindowHandle, height: f32) {
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(900.0), px(height)));
}

#[gpui_kit::test]
fn the_synced_pill_sits_below_the_size_header_and_the_last_row_in_every_view(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = trees();
    let (window, _ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ToggleSyncBrowsing);

    resize_to(cx, window, 386.0);
    send(cx, window, ViewList);
    let pill = bounds_of(cx, window, "sync-badge-0");
    let header = bounds_of(cx, window, "head-size");
    assert!(
        pill.top() >= header.bottom(),
        "pill {pill:?} covers the header {header:?}"
    );

    assert_pill_clear_of_last_row(cx, window, "list", "row-f02.txt");
    resize_to(cx, window, 587.0);
    send(cx, window, ViewGrid);
    assert_pill_clear_of_last_row(cx, window, "grid", "row-f02.txt");

    resize_to(cx, window, 314.0);
    send(cx, window, ViewColumns);
    assert_pill_clear_of_last_row(cx, window, "columns", "col-0-f02.txt");
}
