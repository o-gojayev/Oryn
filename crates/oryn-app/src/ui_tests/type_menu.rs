use super::type_chips::{EVERYTHING, mixed, sorted, status};
use super::*;

fn pick(cx: &mut TestAppContext, window: AnyWindowHandle, item: &'static str) {
    click(cx, window, "tool-file-types");
    click(cx, window, item);
}

fn pane_rows(cx: &mut TestAppContext, ws: &Entity<Workspace>, side: usize) -> Vec<String> {
    let mut names: Vec<String> = cx.update(|cx| {
        ws.read(cx)
            .pane_at(side)
            .read(cx)
            .rows
            .iter()
            .filter(|r| !r.is_parent)
            .map(|r| r.name.to_string())
            .collect()
    });
    names.sort();
    names
}

fn button_looks_active(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    let row = bounds_of(cx, window, "tool-file-types");
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let color = gpui_kit::Background::from(crate::theme::palette(cx).ink(0.1));
        let scale = window.scale_factor();
        window.painted_quads().iter().any(|q| {
            q.background == color
                && (q.bounds.origin.x.0 / scale - row.origin.x.as_f32()).abs() < 1.0
                && (q.bounds.origin.y.0 / scale - row.origin.y.as_f32()).abs() < 1.0
                && (q.bounds.size.width.0 / scale - row.size.width.as_f32()).abs() < 1.0
        })
    })
    .unwrap()
}

fn chip_is_shown(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    let mut v = VisualTestContext::from_window(window, cx);
    v.debug_bounds(sel).is_some()
}

#[gpui_kit::test]
fn the_type_row_is_hidden_until_the_setting_shows_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = mixed();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    assert!(!chip_is_shown(cx, window, "chip-all"));
    assert!(chip_is_shown(cx, window, "tool-file-types"));
    assert_eq!(sorted(cx, &ws), EVERYTHING);
}

#[gpui_kit::test]
fn a_settings_file_that_shows_the_row_keeps_it(cx: &mut TestAppContext) {
    let _serial = serial();
    super::type_chips::show_type_row();
    let (_tmp, a, b) = mixed();
    let (window, _ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    assert!(chip_is_shown(cx, window, "chip-all"));
}

#[gpui_kit::test]
fn the_menu_picks_one_type_with_the_row_hidden(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = mixed();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    pick(cx, window, "menu-Images");
    assert!(!chip_is_shown(cx, window, "chip-all"));
    assert_eq!(sorted(cx, &ws), ["cat.png", "dog.jpg"]);
    assert_eq!(status(cx, &ws), "2 of 10 items \u{2014} 400 B");
}

#[gpui_kit::test]
fn the_menu_turns_a_type_off_again_and_all_clears(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = mixed();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    pick(cx, window, "menu-Images");
    pick(cx, window, "menu-Videos");
    assert_eq!(sorted(cx, &ws), ["cat.png", "clip.mp4", "dog.jpg"]);
    pick(cx, window, "menu-Images");
    assert_eq!(sorted(cx, &ws), ["clip.mp4"]);
    pick(cx, window, "menu-All");
    assert_eq!(sorted(cx, &ws), EVERYTHING);
    assert!(status(cx, &ws).starts_with("10 items"));
}

#[gpui_kit::test]
fn the_menu_and_the_chips_work_together_when_the_row_is_shown(cx: &mut TestAppContext) {
    let _serial = serial();
    super::type_chips::show_type_row();
    let (_tmp, a, b) = mixed();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    click(cx, window, "chip-images");
    pick(cx, window, "menu-Videos");
    assert_eq!(sorted(cx, &ws), ["cat.png", "clip.mp4", "dog.jpg"]);
    click(cx, window, "chip-videos");
    assert_eq!(sorted(cx, &ws), ["cat.png", "dog.jpg"]);
}

#[gpui_kit::test]
fn the_menu_acts_on_the_active_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = mixed();
    let (window, ws) = open(cx, &a, &b);
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(1)
            .update(cx, |p, cx| p.navigate(a.clone(), cx))
    });
    cx.run_until_parked();
    send(cx, window, crate::actions::SwitchPane);
    pick(cx, window, "menu-Images");
    assert_eq!(pane_rows(cx, &ws, 1), ["cat.png", "dog.jpg"]);
    assert_eq!(pane_rows(cx, &ws, 0), EVERYTHING);
}

#[gpui_kit::test]
fn the_button_looks_active_while_the_pane_has_a_type_filter(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = mixed();
    let (window, _ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    assert!(!button_looks_active(cx, window));
    pick(cx, window, "menu-Images");
    assert!(button_looks_active(cx, window));
    pick(cx, window, "menu-All");
    assert!(!button_looks_active(cx, window));
}

#[gpui_kit::test]
fn hiding_the_row_keeps_the_chosen_type(cx: &mut TestAppContext) {
    let _serial = serial();
    super::type_chips::show_type_row();
    let (_tmp, a, b) = mixed();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    click(cx, window, "chip-images");
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-files");
    click(cx, window, "settings-type-chips");
    click(cx, window, "btn-settings-done");
    assert!(!chip_is_shown(cx, window, "chip-all"));
    assert_eq!(sorted(cx, &ws), ["cat.png", "dog.jpg"]);
    assert_eq!(status(cx, &ws), "2 of 10 items \u{2014} 400 B");
    assert!(button_looks_active(cx, window));
}

#[gpui_kit::test]
fn every_menu_item_picks_its_own_kind(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = mixed();
    std::fs::write(a.join("song.mp3"), "x").unwrap();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    for (item, expected) in [
        ("menu-Folders", vec!["sub"]),
        ("menu-Images", vec!["cat.png", "dog.jpg"]),
        ("menu-Videos", vec!["clip.mp4"]),
        ("menu-Audio", vec!["song.mp3"]),
        ("menu-Documents", vec!["notes.txt", "paper.pdf"]),
        ("menu-Archives", vec!["bundle.zip"]),
        ("menu-Code", vec!["main.rs"]),
    ] {
        pick(cx, window, item);
        assert_eq!(sorted(cx, &ws), expected, "{item}");
        pick(cx, window, item);
    }
}
