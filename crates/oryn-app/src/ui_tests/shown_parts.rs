use super::*;
use gpui_kit::{MouseMoveEvent, Pixels, point};
use std::time::Duration;

const SECTIONS: [(&str, &str); 4] = [
    ("settings-show-bookmarks", "section-bookmarks"),
    ("settings-show-searches", "section-searches"),
    ("settings-show-remote", "section-remote"),
    ("settings-show-tags", "section-tags"),
];

const BUTTONS: [(&str, &str); 4] = [
    ("settings-show-sync", "btn-sync-toggle"),
    ("settings-show-flat", "btn-flat"),
    ("settings-show-remote-button", "btn-remote"),
    ("settings-show-shelf", "btn-shelf"),
];

const ALWAYS: [&str; 4] = [
    "btn-add-tab",
    "btn-pane-toggle",
    "btn-terminal",
    "btn-settings",
];

fn on_screen(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    frame(cx, window);
    VisualTestContext::from_window(window, cx)
        .debug_bounds(sel)
        .is_some()
}

fn saved() -> String {
    std::fs::read_to_string(data_dir().join("settings.json")).unwrap_or_default()
}

fn tall(cx: &mut TestAppContext, window: AnyWindowHandle) {
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(1600.0)));
}

fn move_to(cx: &mut TestAppContext, window: AnyWindowHandle, position: Point<Pixels>) {
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_event(MouseMoveEvent {
        position,
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    v.run_until_parked();
}

#[gpui_kit::test]
fn only_locations_and_four_buttons_show_at_first(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    assert!(on_screen(cx, window, "section-locations"));
    assert!(on_screen(cx, window, "section-favorites"));
    for (_, part) in SECTIONS.into_iter().chain(BUTTONS) {
        assert!(!on_screen(cx, window, part), "{part}");
    }
    for button in ALWAYS {
        assert!(on_screen(cx, window, button), "{button}");
    }
}

#[gpui_kit::test]
fn each_sidebar_section_comes_back_from_settings_and_is_saved(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    tall(cx, window);
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-sidebar");
    for (toggle, part) in SECTIONS {
        click(cx, window, toggle);
        assert!(on_screen(cx, window, part), "{part}");
    }
    assert!(saved().contains(r#""sidebarSections": ["#));
    assert!(saved().contains(r#""tags""#));
    for (toggle, part) in SECTIONS {
        click(cx, window, toggle);
        assert!(!on_screen(cx, window, part), "{part}");
    }
    assert!(saved().contains(r#""sidebarSections": []"#));
}

#[gpui_kit::test]
fn each_toolbar_button_comes_back_from_settings_and_is_saved(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    tall(cx, window);
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-toolbar");
    for (toggle, part) in BUTTONS {
        click(cx, window, toggle);
        assert!(on_screen(cx, window, part), "{part}");
    }
    assert!(saved().contains(r#""shelf""#));
    for (toggle, part) in BUTTONS {
        click(cx, window, toggle);
        assert!(!on_screen(cx, window, part), "{part}");
    }
    assert!(saved().contains(r#""toolbarButtons": []"#));
}

#[gpui_kit::test]
fn a_hidden_button_shows_while_its_feature_is_on(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ToggleShelf);
    assert!(on_screen(cx, window, "btn-shelf"));
    click(cx, window, "btn-shelf");
    assert!(!on_screen(cx, window, "btn-shelf"));
    send(cx, window, crate::actions::ToggleFlatView);
    assert!(on_screen(cx, window, "btn-flat"));
    click(cx, window, "btn-flat");
    assert!(!on_screen(cx, window, "btn-flat"));
}

#[gpui_kit::test]
fn a_toolbar_button_names_itself_when_the_mouse_rests_on_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    assert!(!on_screen(cx, window, "tooltip"));
    let at = bounds_of(cx, window, "btn-terminal").center();
    move_to(cx, window, at);
    move_to(cx, window, point(at.x + px(1.0), at.y));
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(on_screen(cx, window, "tooltip"));
}

#[gpui_kit::test]
fn the_old_tests_can_show_every_part(cx: &mut TestAppContext) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    for (_, part) in SECTIONS.into_iter().chain(BUTTONS) {
        assert!(on_screen(cx, window, part), "{part}");
    }
}
