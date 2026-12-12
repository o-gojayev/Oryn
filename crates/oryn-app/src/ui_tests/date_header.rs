use super::*;
use crate::actions::*;
use crate::pane::date_head_label;

const WIDTHS: [f32; 4] = [640.0, 800.0, 900.0, 1020.0];

const CELLS: [(&str, &str); 5] = [
    ("head-name", "label-sort-name"),
    ("head-date", "label-sort-date"),
    ("head-size", "label-sort-size"),
    ("head-dims", "label-sort-dims"),
    ("head-length", "label-sort-length"),
];

const SORTED: [(SortField, &str, &str, &str); 4] = [
    (
        SortField::Date,
        "arrow-sort-date",
        "head-date",
        "label-sort-date",
    ),
    (
        SortField::Size,
        "arrow-sort-size",
        "head-size",
        "label-sort-size",
    ),
    (
        SortField::Dimensions,
        "arrow-sort-dims",
        "head-dims",
        "label-sort-dims",
    ),
    (
        SortField::Length,
        "arrow-sort-length",
        "head-length",
        "label-sort-length",
    ),
];

fn set_scale(cx: &mut TestAppContext, window: AnyWindowHandle, text_size: u32) {
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(900.0)));
    send(cx, window, crate::actions::OpenSettings);
    let sel = if text_size == 16 {
        "settings-size-16"
    } else {
        "settings-size-14"
    };
    click(cx, window, sel);
    click(cx, window, "btn-settings-done");
}

fn resize(cx: &mut TestAppContext, window: AnyWindowHandle, width: f32) {
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(width), px(700.0)));
    frame(cx, window);
    frame(cx, window);
}

fn shown(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    VisualTestContext::from_window(window, cx)
        .debug_bounds(sel)
        .is_some()
}

fn within(inner: Bounds<gpui_kit::Pixels>, outer: Bounds<gpui_kit::Pixels>) -> bool {
    inner.left() >= outer.left() && inner.right() <= outer.right()
}

fn open_with_meta_columns(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Workspace>) {
    let (_tmp, a, b) = media_folder();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, ToggleDimensionsColumn);
    send(cx, window, ToggleLengthColumn);
    (window, ws)
}

fn sort_both_panes(cx: &mut TestAppContext, ws: &Entity<Workspace>, field: SortField) {
    for side in 0..2 {
        cx.update(|cx| {
            ws.read(cx)
                .pane_at(side)
                .update(cx, |pane, cx| pane.sort_by(field, cx))
        });
    }
}

fn media_folder() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    std::fs::write(a.join("mid.png"), "x").unwrap();
    std::fs::write(b.join("mid.png"), "x").unwrap();
    std::fs::write(a.join("notes.wav"), "x").unwrap();
    (tmp, a, b)
}

#[gpui_kit::test]
pub(crate) fn header_labels_stay_inside_their_cells(cx: &mut TestAppContext) {
    let _serial = serial();
    let (window, _ws) = open_with_meta_columns(cx);
    for text_size in [14, 16] {
        set_scale(cx, window, text_size);
        for width in WIDTHS {
            resize(cx, window, width);
            let pane = bounds_of(cx, window, "row-mid.png");
            assert!(shown(cx, window, "head-name"), "{text_size}px {width}");
            let tiny = width == 640.0 && text_size == 16;
            assert_eq!(
                shown(cx, window, "head-size"),
                !tiny,
                "{text_size}px {width}"
            );
            for (cell, label) in CELLS {
                if !shown(cx, window, cell) {
                    continue;
                }
                let right = bounds_of(cx, window, cell).right();
                assert!(
                    right < pane.right(),
                    "{text_size}px {width} {cell} {pane:?}"
                );
                let cell = bounds_of(cx, window, cell);
                let label = bounds_of(cx, window, label);
                assert!(
                    within(label, cell),
                    "{text_size}px {width} label {label:?} cell {cell:?}"
                );
            }
        }
    }
}

#[gpui_kit::test]
pub(crate) fn the_sorted_header_keeps_its_arrow_inside_its_cell(cx: &mut TestAppContext) {
    let _serial = serial();
    let (window, ws) = open_with_meta_columns(cx);
    for text_size in [14, 16] {
        set_scale(cx, window, text_size);
        for width in WIDTHS {
            resize(cx, window, width);
            for (field, arrow, cell, label) in SORTED {
                if !shown(cx, window, cell) {
                    continue;
                }
                sort_both_panes(cx, &ws, field);
                let cell = bounds_of(cx, window, cell);
                let label = bounds_of(cx, window, label);
                let arrow = bounds_of(cx, window, arrow);
                assert!(
                    within(label, cell),
                    "{text_size}px {width} {field:?} label {label:?} cell {cell:?}"
                );
                assert!(
                    within(arrow, cell),
                    "{text_size}px {width} {field:?} arrow {arrow:?} cell {cell:?}"
                );
            }
        }
    }
}

#[gpui_kit::test]
fn a_tight_list_shows_a_whole_short_date_and_keeps_the_size_off_the_edge(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = media_folder();
    let (window, _ws) = open(cx, &a, &b);
    set_scale(cx, window, 16);
    resize(cx, window, 978.0);
    let row = bounds_of(cx, window, "row-mid.png");
    let name = bounds_of(cx, window, "name-cell-mid.png");
    let date = bounds_of(cx, window, "cell-date-mid.png");
    let size = bounds_of(cx, window, "cell-size-mid.png");
    assert!(name.size.width >= px(110.0 * 16.0 / 14.0 - 1.0), "{name:?}");
    assert!(date.size.width >= px(56.0 * 16.0 / 14.0 - 1.0), "{date:?}");
    assert!(
        size.right() <= row.right() - px(16.0 * 16.0 / 14.0 - 1.0),
        "{size:?} {row:?}"
    );
    let term = bounds_of(cx, window, "status-term");
    let path = bounds_of(cx, window, "status-path");
    assert!(path.left() >= term.right() + px(12.0), "{term:?} {path:?}");
}

#[test]
fn the_date_header_says_date_only_when_the_full_name_does_not_fit() {
    assert_eq!(date_head_label(180.0), "Date modified");
    assert_eq!(date_head_label(100.0), "Date modified");
    assert_eq!(date_head_label(99.0), "Date");
    assert_eq!(date_head_label(40.0), "Date");
}
