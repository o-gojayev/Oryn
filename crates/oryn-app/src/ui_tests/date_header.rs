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

fn set_scale(cx: &mut TestAppContext, window: AnyWindowHandle, percent: u32) {
    send(cx, window, crate::actions::OpenSettings);
    let sel = if percent == 150 {
        "settings-scale-150"
    } else {
        "settings-scale-100"
    };
    click(cx, window, sel);
    click(cx, window, "btn-settings-done");
}

fn resize(cx: &mut TestAppContext, window: AnyWindowHandle, width: f32) {
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(width), px(700.0)));
    frame(cx, window);
    frame(cx, window);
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
    std::fs::write(a.join("notes.wav"), "x").unwrap();
    (tmp, a, b)
}

#[gpui_kit::test]
pub(crate) fn header_labels_stay_inside_their_cells(cx: &mut TestAppContext) {
    let _serial = serial();
    let (window, _ws) = open_with_meta_columns(cx);
    for percent in [100, 150] {
        set_scale(cx, window, percent);
        for width in WIDTHS {
            resize(cx, window, width);
            for (cell, label) in CELLS {
                let cell = bounds_of(cx, window, cell);
                let label = bounds_of(cx, window, label);
                assert!(
                    within(label, cell),
                    "{percent}% {width} label {label:?} cell {cell:?}"
                );
            }
        }
    }
}

#[gpui_kit::test]
pub(crate) fn the_sorted_header_keeps_its_arrow_inside_its_cell(cx: &mut TestAppContext) {
    let _serial = serial();
    let (window, ws) = open_with_meta_columns(cx);
    for percent in [100, 150] {
        set_scale(cx, window, percent);
        for width in WIDTHS {
            resize(cx, window, width);
            for (field, arrow, cell, label) in SORTED {
                sort_both_panes(cx, &ws, field);
                let cell = bounds_of(cx, window, cell);
                let label = bounds_of(cx, window, label);
                let arrow = bounds_of(cx, window, arrow);
                assert!(
                    within(label, cell),
                    "{percent}% {width} {field:?} label {label:?} cell {cell:?}"
                );
                assert!(
                    within(arrow, cell),
                    "{percent}% {width} {field:?} arrow {arrow:?} cell {cell:?}"
                );
            }
        }
    }
}

#[test]
fn the_date_header_says_date_only_when_the_full_name_does_not_fit() {
    assert_eq!(date_head_label(180.0), "Date modified");
    assert_eq!(date_head_label(100.0), "Date modified");
    assert_eq!(date_head_label(99.0), "Date");
    assert_eq!(date_head_label(40.0), "Date");
}
