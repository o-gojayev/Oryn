use super::*;
use gpui_kit::{ScrollDelta, ScrollEvent, point};

fn height_of(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> f32 {
    bounds_of(cx, window, sel).size.height.as_f32()
}

fn width_of(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> f32 {
    bounds_of(cx, window, sel).size.width.as_f32()
}

const SECONDARY: &str = if cfg!(target_os = "macos") {
    "cmd"
} else {
    "ctrl"
};

fn zoom_in_key() -> String {
    format!("{SECONDARY}-alt-=")
}

fn zoom_out_key() -> String {
    format!("{SECONDARY}-alt--")
}

fn wheel(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str, y: f32, ctrl: bool) {
    let position = bounds_of(cx, window, sel).center();
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0.0, y)),
        modifiers: if ctrl {
            toggle_key()
        } else {
            Modifiers::none()
        },
        ..Default::default()
    });
    v.run_until_parked();
}

fn icon_of(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> u16 {
    cx.update(|cx| ws.read(cx).pane_at(0).read(cx).icon)
}

fn photos(a: &Path) {
    for name in ["one.txt", "two.txt"] {
        std::fs::write(a.join(name), "x").unwrap();
    }
}

#[gpui_kit::test]
fn the_interface_scale_resizes_rows_and_is_restored_after_a_restart(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    let base = height_of(cx, window, "row-notes.txt");
    assert_eq!(base, 30.0);

    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "settings-size-16");
    click(cx, window, "btn-settings-done");
    let scaled = height_of(cx, window, "row-notes.txt");
    assert!((scaled - base * 16.0 / 14.0).abs() <= 1.0, "{scaled}");

    let (window, _ws) = open(cx, &a, &b);
    let restored = height_of(cx, window, "row-notes.txt");
    assert!((restored - base * 16.0 / 14.0).abs() <= 1.0, "{restored}");

    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(2400.0)));
    send(cx, window, crate::actions::OpenSettings);
    for (text_size, sel) in [
        (12.0, "settings-size-12"),
        (16.0, "settings-size-16"),
        (14.0, "settings-size-14"),
    ] {
        click(cx, window, sel);
        let h = height_of(cx, window, "row-notes.txt");
        assert!((h - base * text_size / 14.0).abs() <= 1.0, "{sel} {h}");
    }
}

fn saved_size() -> u16 {
    oryn_core::settings::Settings::load().text_size
}

#[gpui_kit::test]
fn the_keys_scale_the_interface_in_every_view_and_stop_at_both_ends(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    photos(&a);
    let (window, ws) = open(cx, &a, &b);
    let base = height_of(cx, window, "row-one.txt");

    for text_size in [16, 16] {
        keys(cx, window, &format!("{SECONDARY}-="));
        assert_eq!(saved_size(), text_size);
        let h = height_of(cx, window, "row-one.txt");
        assert!((h - base * f32::from(text_size) / 14.0).abs() <= 1.0, "{h}");
    }
    keys(cx, window, &format!("{SECONDARY}-0"));
    assert_eq!(saved_size(), 14);
    assert_eq!(height_of(cx, window, "row-one.txt"), base);

    send(cx, window, crate::actions::ViewGrid);
    for text_size in [12, 12] {
        keys(cx, window, &format!("{SECONDARY}--"));
        assert_eq!(saved_size(), text_size);
    }
    assert_eq!(icon_of(cx, &ws), 64, "the icon size is its own setting");

    keys(cx, window, &format!("{SECONDARY}-+"));
    assert_eq!(saved_size(), 14);

    let (window, _ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ViewList);
    let restored = height_of(cx, window, "row-one.txt");
    assert!((restored - base).abs() <= 1.0, "{restored}");
}

#[gpui_kit::test]
fn the_scale_keys_work_in_settings_and_in_a_text_field(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::OpenSettings);
    keys(cx, window, &format!("{SECONDARY}-="));
    assert_eq!(saved_size(), 16);
    click(cx, window, "btn-settings-done");
    send(cx, window, crate::actions::FocusSearch);
    keys(cx, window, &format!("{SECONDARY}--"));
    assert_eq!(saved_size(), 14);
    assert_eq!(cx.update(|cx| ws.read(cx).search_value(cx).to_string()), "");
}

#[gpui_kit::test]
fn the_grid_zooms_with_the_keys_and_stops_at_both_ends(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    photos(&a);
    let (window, ws) = open(cx, &a, &b);

    keys(cx, window, &zoom_in_key());
    assert_eq!(icon_of(cx, &ws), 64, "no zoom in the list view");

    send(cx, window, crate::actions::ViewGrid);
    assert_eq!(height_of(cx, window, "row-one.txt"), 64.0 + 56.0);
    let narrow = width_of(cx, window, "row-one.txt");

    for (icon, tile) in [
        (96, 152.0),
        (128, 184.0),
        (192, 248.0),
        (256, 312.0),
        (256, 312.0),
    ] {
        keys(cx, window, &zoom_in_key());
        assert_eq!(icon_of(cx, &ws), icon);
        assert_eq!(height_of(cx, window, "row-one.txt"), tile);
    }
    assert!(width_of(cx, window, "row-one.txt") > narrow);

    for icon in [192, 128, 96, 64, 48, 32, 32] {
        keys(cx, window, &zoom_out_key());
        assert_eq!(icon_of(cx, &ws), icon);
    }
    assert_eq!(height_of(cx, window, "row-one.txt"), 32.0 + 56.0);
}

#[gpui_kit::test]
fn grid_rows_are_spaced_evenly(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    for n in 0..40 {
        std::fs::write(a.join(format!("f{n:02}.txt")), "x").unwrap();
    }
    let (window, _ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ViewGrid);
    let mut tops: Vec<f32> = (0..24)
        .map(|n| {
            bounds_of(cx, window, leak(format!("row-f{n:02}.txt")))
                .top()
                .as_f32()
        })
        .collect();
    tops.dedup();
    let steps: Vec<f32> = tops.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(steps.len() >= 3, "{tops:?}");
    assert!(steps.iter().all(|s| *s == 64.0 + 56.0 + 6.0), "{steps:?}");
}

#[gpui_kit::test]
fn the_wheel_with_ctrl_zooms_the_grid_and_a_plain_wheel_does_not(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    photos(&a);
    let (window, ws) = open(cx, &a, &b);
    wheel(cx, window, "row-one.txt", 1.0, true);
    assert_eq!(icon_of(cx, &ws), 64, "no zoom in the list view");

    send(cx, window, crate::actions::ViewGrid);
    wheel(cx, window, "row-one.txt", 1.0, true);
    assert_eq!(icon_of(cx, &ws), 96);
    wheel(cx, window, "row-one.txt", 1.0, false);
    assert_eq!(icon_of(cx, &ws), 96);
    wheel(cx, window, "row-one.txt", -1.0, true);
    wheel(cx, window, "row-one.txt", -1.0, true);
    assert_eq!(icon_of(cx, &ws), 48);
}

#[gpui_kit::test]
fn the_icon_size_is_remembered_per_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    photos(&a);
    let other = a.join("other");
    std::fs::create_dir(&other).unwrap();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ViewGrid);
    keys(cx, window, &zoom_in_key());
    keys(cx, window, &zoom_in_key());
    assert_eq!(icon_of(cx, &ws), 128);

    navigate_pane(cx, &ws, 0, other.clone());
    send(cx, window, crate::actions::ViewGrid);
    assert_eq!(icon_of(cx, &ws), 64);
    keys(cx, window, &zoom_out_key());
    assert_eq!(icon_of(cx, &ws), 48);

    navigate_pane(cx, &ws, 0, a.clone());
    assert_eq!(icon_of(cx, &ws), 128);

    let (_window, ws) = open(cx, &a, &b);
    assert_eq!(icon_of(cx, &ws), 128);
    navigate_pane(cx, &ws, 0, other);
    assert_eq!(icon_of(cx, &ws), 48);
}

#[gpui_kit::test]
fn space_opens_quick_view_on_the_cursor_item_and_closes_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    keys(cx, window, "space");
    assert_eq!(overlays(cx, &ws), ["quick"]);
    assert!(marked(cx, &ws).is_empty());
    keys(cx, window, "space");
    assert!(overlays(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn shift_space_and_insert_mark_the_item(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    photos(&a);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    keys(cx, window, "shift-space");
    assert_eq!(marked(cx, &ws), ["notes.txt"]);
    keys(cx, window, "insert");
    assert_eq!(marked(cx, &ws), ["notes.txt", "one.txt"]);
    assert!(overlays(cx, &ws).is_empty());
}
