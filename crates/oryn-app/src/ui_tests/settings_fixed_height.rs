use super::*;
use gpui_kit::{ScrollDelta, ScrollEvent, point};

const SECTIONS: [&str; 9] = [
    "section-look",
    "section-files",
    "section-deleting",
    "section-copy-move",
    "section-window",
    "section-sidebar",
    "section-toolbar",
    "section-editor",
    "section-updates",
];

fn scroll_down(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) {
    let position = bounds_of(cx, window, sel).center();
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0.0, -10.0)),
        ..Default::default()
    });
    v.run_until_parked();
}

#[gpui_kit::test]
fn the_settings_dialog_keeps_its_height_in_every_section_at_the_largest_size(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "settings-size-16");
    click(cx, window, "btn-settings-done");

    VisualTestContext::from_window(window, cx).simulate_resize(size(px(900.0), px(560.0)));
    send(cx, window, crate::actions::OpenSettings);
    let mut heights = Vec::new();
    for sel in SECTIONS {
        if matches!(
            sel,
            "section-toolbar" | "section-editor" | "section-updates"
        ) {
            scroll_down(cx, window, "settings-sidebar");
        }
        click(cx, window, sel);
        let dialog = bounds_of(cx, window, "settings-dialog");
        assert!(dialog.top() >= px(0.0), "{sel} {dialog:?}");
        assert!(dialog.bottom() <= px(560.0), "{sel} {dialog:?}");
        heights.push(dialog.size.height);
    }
    assert!(heights.iter().all(|h| *h == heights[0]), "{heights:?}");
}

#[gpui_kit::test]
fn the_settings_dialog_is_1120_tall_at_100_percent_in_a_large_window(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(1500.0)));
    send(cx, window, crate::actions::OpenSettings);
    let mut heights = Vec::new();
    for sel in SECTIONS {
        click(cx, window, sel);
        let dialog = bounds_of(cx, window, "settings-dialog");
        heights.push(dialog.size.height.as_f32());
    }
    assert!(heights.iter().all(|h| *h == heights[0]), "{heights:?}");
    assert!(heights[0] == 1120.0, "{heights:?}");
}
