use super::*;
use crate::actions::{MoveDown, ViewGrid};

fn set_scale_150(cx: &mut TestAppContext, window: AnyWindowHandle) {
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "settings-scale-150");
    click(cx, window, "btn-settings-done");
}

fn first_row(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    count: usize,
) -> Vec<gpui_kit::Bounds<gpui_kit::Pixels>> {
    frame(cx, window);
    let tiles: Vec<_> = (0..count)
        .filter_map(|n| {
            VisualTestContext::from_window(window, cx)
                .debug_bounds(leak(format!("row-f{n:02}.txt")))
        })
        .collect();
    let top0 = tiles[0].top();
    tiles.into_iter().filter(|b| b.top() == top0).collect()
}

#[gpui_kit::test]
fn grid_tiles_at_150_percent_fit_the_window_and_down_moves_one_row(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    for n in 0..40 {
        std::fs::write(a.join(format!("f{n:02}.txt")), "x").unwrap();
    }
    let (window, ws) = open(cx, &a, &b);
    set_scale_150(cx, window);
    send(cx, window, ViewGrid);

    send(cx, window, MoveDown);
    let step = cx.update(|cx| ws.read(cx).pane_at(0).read(cx).cursor);
    let grid = bounds_of(cx, window, "grid");
    let row = first_row(cx, window, 40);
    assert_eq!(row.len() + 1, step, "tiles per row vs arrow step");
    for tile in &row {
        assert!(tile.right() <= grid.right(), "tile cut: {tile:?} {grid:?}");
    }
}
