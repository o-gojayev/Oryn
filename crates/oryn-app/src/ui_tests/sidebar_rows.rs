use super::*;
use gpui_kit::{ScrollDelta, ScrollEvent, point};
use oryn_core::stats::Volume;

const ROWS: [&str; 13] = [
    "sidebar-home",
    "sidebar-trash",
    "section-favorites",
    "fav-0",
    "section-bookmarks",
    "section-searches",
    "section-locations",
    "drive-0",
    "drive-1",
    "section-remote",
    "section-tags",
    "tag-Red",
    "tag-Gray",
];

fn two_drives(cx: &mut TestAppContext, ws: &Entity<Workspace>, dir: &Path) {
    let volumes = ["one", "two"].map(|name| Volume {
        name: name.into(),
        mount: dir.join(name),
        total: 100,
        free: 40,
        removable: false,
        network: false,
    });
    cx.update(|cx| ws.update(cx, |w, cx| w.set_volumes_for_test(volumes.into(), cx)));
}

fn pin(dir: &Path) {
    oryn_core::favorites::Favorites {
        paths: vec![dir.to_path_buf()],
    }
    .save_to(&data_dir().join("favorites.json"))
    .unwrap();
}

fn resize(cx: &mut TestAppContext, window: AnyWindowHandle, height: f32) {
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1000.0), px(height)));
}

fn layout(cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<(f32, f32)> {
    let first = bounds_of(cx, window, ROWS[0]).top();
    ROWS.map(|row| {
        let at = bounds_of(cx, window, row);
        (f32::from(at.top() - first), f32::from(at.size.height))
    })
    .into()
}

#[gpui_kit::test]
fn a_small_window_does_not_squeeze_the_sidebar_rows(cx: &mut TestAppContext) {
    let _serial = serial();
    show_every_section_and_button();
    let (tmp, a, b) = dirs();
    pin(&a);
    let (window, ws) = open(cx, &a, &b);
    two_drives(cx, &ws, tmp.path());
    resize(cx, window, 1400.0);
    let tall = layout(cx, window);
    assert_eq!(tall[0], (0.0, 30.0));
    assert_eq!(tall[1], (30.0, 30.0));
    assert_eq!(tall[2], (74.0, 30.0));
    assert_eq!(tall[3], (104.0, 30.0));
    resize(cx, window, 420.0);
    assert_eq!(layout(cx, window), tall);
}

#[gpui_kit::test]
fn a_small_window_scrolls_the_sidebar_to_its_last_row(cx: &mut TestAppContext) {
    let _serial = serial();
    show_every_section_and_button();
    let (tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    two_drives(cx, &ws, tmp.path());
    resize(cx, window, 420.0);
    assert!(bounds_of(cx, window, "tag-Gray").top() >= px(420.0));
    let position = bounds_of(cx, window, "sidebar-home").center();
    VisualTestContext::from_window(window, cx).simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-2000.0))),
        ..Default::default()
    });
    let last = bounds_of(cx, window, "tag-Gray");
    assert!(last.bottom() <= px(420.0), "{last:?}");
}
