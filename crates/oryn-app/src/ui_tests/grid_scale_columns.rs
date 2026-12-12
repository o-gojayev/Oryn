use super::*;
use crate::actions::{MoveDown, ViewGrid};

fn set_largest_size(cx: &mut TestAppContext, window: AnyWindowHandle) {
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "settings-size-16");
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
fn grid_tiles_at_the_largest_size_fit_the_window_and_down_moves_one_row(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    for n in 0..40 {
        std::fs::write(a.join(format!("f{n:02}.txt")), "x").unwrap();
    }
    let (window, ws) = open(cx, &a, &b);
    set_largest_size(cx, window);
    send(cx, window, ViewGrid);

    send(cx, window, MoveDown);
    send(cx, window, MoveDown);
    let step = cx.update(|cx| ws.read(cx).pane_at(0).read(cx).cursor.unwrap_or(0));
    let grid = bounds_of(cx, window, "grid");
    let row = first_row(cx, window, 40);
    assert_eq!(row.len(), step, "tiles per row vs arrow step");
    for tile in &row {
        assert!(tile.right() <= grid.right(), "tile cut: {tile:?} {grid:?}");
    }
}

fn same_row_without_a_new_frame(cx: &mut TestAppContext, window: AnyWindowHandle) -> usize {
    cx.run_until_parked();
    let mut v = VisualTestContext::from_window(window, cx);
    let tiles: Vec<_> = (0..40)
        .filter_map(|n| v.debug_bounds(leak(format!("row-f{n:02}.txt"))))
        .collect();
    tiles.iter().filter(|b| b.top() == tiles[0].top()).count()
}

#[gpui_kit::test]
fn the_grid_fills_its_width_without_another_event(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    for n in 0..40 {
        std::fs::write(a.join(format!("f{n:02}.txt")), "x").unwrap();
    }
    let (window, _ws) = open(cx, &a, &b);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(900.0)));
    cx.run_until_parked();
    cx.dispatch_action(window, ViewGrid);
    assert!(same_row_without_a_new_frame(cx, window) > 2);

    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1000.0), px(900.0)));
    let narrow = same_row_without_a_new_frame(cx, window);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1800.0), px(900.0)));
    let wide = same_row_without_a_new_frame(cx, window);
    assert!(wide > narrow, "{wide} {narrow}");
}
