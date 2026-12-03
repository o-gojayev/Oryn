use super::*;
use oryn_core::settings::ThemeChoice;

const CHOICES: [&str; 3] = ["theme-light", "theme-dark", "theme-system"];

fn visual(cx: &mut TestAppContext, window: AnyWindowHandle) -> VisualTestContext {
    VisualTestContext::from_window(window, cx)
}

fn tall_window(cx: &mut TestAppContext, window: AnyWindowHandle) {
    visual(cx, window).simulate_resize(size(px(1440.0), px(1800.0)));
}

fn saved_settings() -> oryn_core::settings::Settings {
    oryn_core::settings::Settings::load_from(&data_dir().join("settings.json"))
}

fn is_dark(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| crate::theme::palette(cx).dark)
}

fn focused_theme(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
) -> Option<usize> {
    cx.update_window(window, |_, w, cx| {
        ws.read(cx).theme_focus.iter().position(|f| f.is_focused(w))
    })
    .unwrap()
}

fn open_settings_tall(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Workspace>) {
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    tall_window(cx, window);
    send(cx, window, crate::actions::OpenSettings);
    (window, ws)
}

#[gpui_kit::test]
fn the_theme_row_sits_above_the_accent_colors_with_three_choices(cx: &mut TestAppContext) {
    let _serial = serial();
    let (window, _ws) = open_settings_tall(cx);
    let group = bounds_of(cx, window, "theme-group");
    let accent = bounds_of(cx, window, "settings-accent");
    assert!(group.bottom() <= accent.top());
    for sel in CHOICES {
        let button = bounds_of(cx, window, sel);
        assert!(button.left() >= group.left() && button.right() <= group.right());
    }
}

#[gpui_kit::test]
fn choosing_a_theme_switches_the_window_and_is_saved(cx: &mut TestAppContext) {
    let _serial = serial();
    let (window, _ws) = open_settings_tall(cx);
    assert!(is_dark(cx));
    click(cx, window, "theme-light");
    assert!(!is_dark(cx));
    assert_eq!(saved_settings().theme, ThemeChoice::Light);
    click(cx, window, "theme-system");
    assert_eq!(saved_settings().theme, ThemeChoice::System);
    click(cx, window, "theme-dark");
    assert!(is_dark(cx));
    assert_eq!(saved_settings().theme, ThemeChoice::Dark);
}

#[gpui_kit::test]
fn a_click_on_a_theme_button_gives_that_button_the_focus(cx: &mut TestAppContext) {
    let _serial = serial();
    let (window, ws) = open_settings_tall(cx);
    click(cx, window, "theme-light");
    assert_eq!(focused_theme(cx, window, &ws), Some(0));
    click(cx, window, "theme-system");
    assert_eq!(focused_theme(cx, window, &ws), Some(2));
}

#[gpui_kit::test]
fn the_arrow_keys_step_the_theme_while_a_theme_button_has_focus(cx: &mut TestAppContext) {
    let _serial = serial();
    let (window, _ws) = open_settings_tall(cx);
    click(cx, window, "theme-system");
    visual(cx, window).simulate_keystrokes("left");
    assert_eq!(saved_settings().theme, ThemeChoice::Dark);
    assert!(is_dark(cx));
    visual(cx, window).simulate_keystrokes("left");
    assert_eq!(saved_settings().theme, ThemeChoice::Light);
    assert!(!is_dark(cx));
    visual(cx, window).simulate_keystrokes("right right right");
    assert_eq!(saved_settings().theme, ThemeChoice::System);
}

#[gpui_kit::test]
fn the_arrow_keys_do_nothing_while_the_dialog_itself_has_the_focus(cx: &mut TestAppContext) {
    let _serial = serial();
    let (window, ws) = open_settings_tall(cx);
    assert_eq!(focused_theme(cx, window, &ws), None);
    visual(cx, window).simulate_keystrokes("left");
    assert!(is_dark(cx));
    assert_eq!(saved_settings().theme, ThemeChoice::Dark);
    visual(cx, window).simulate_keystrokes("right");
    assert!(is_dark(cx));
    assert_eq!(saved_settings().theme, ThemeChoice::Dark);
}

#[gpui_kit::test]
fn a_light_choice_survives_a_tray_change(cx: &mut TestAppContext) {
    let _serial = serial();
    let (window, _ws) = open_settings_tall(cx);
    click(cx, window, "theme-light");
    send(cx, window, crate::actions::CycleTray);
    assert!(!is_dark(cx));
    assert_eq!(saved_settings().theme, ThemeChoice::Light);
    assert_eq!(saved_settings().tray, 1);
}

#[gpui_kit::test]
fn a_bad_theme_value_opens_dark_and_keeps_the_other_settings(cx: &mut TestAppContext) {
    let _serial = serial();
    std::fs::write(
        data_dir().join("settings.json"),
        r#"{"theme": "purple", "showLength": true}"#,
    )
    .unwrap();
    let (_tmp, a, b) = dirs();
    let (_window, ws) = open(cx, &a, &b);
    assert!(is_dark(cx));
    assert!(cx.update(|cx| ws.read(cx).pane_at(0).read(cx).show_length));
}

#[gpui_kit::test]
fn a_changed_system_appearance_reaches_the_system_theme_only(cx: &mut TestAppContext) {
    let _serial = serial();
    let (window, ws) = open_settings_tall(cx);
    let follow = |cx: &mut TestAppContext| {
        cx.update(|cx| cx.global_mut::<crate::theme::OrynTheme>().system_dark = true);
        cx.update_window(window, |_, w, cx| {
            ws.update(cx, |ws, cx| ws.follow_appearance(w, cx))
        })
        .unwrap();
    };
    click(cx, window, "theme-system");
    follow(cx);
    assert!(!is_dark(cx));
    click(cx, window, "theme-dark");
    follow(cx);
    assert!(is_dark(cx));
}

#[gpui_kit::test]
fn picking_an_accent_saves_it_and_draws_it_in_the_light_theme(cx: &mut TestAppContext) {
    let _serial = serial();
    let (window, _ws) = open_settings_tall(cx);
    click(cx, window, "theme-light");
    click(cx, window, "tray-3");
    assert_eq!(saved_settings().tray, 3);
    assert_eq!(saved_settings().theme, ThemeChoice::Light);
    let p = cx.update(|cx| crate::theme::palette(cx));
    assert_eq!(p.accent, crate::theme::hex(crate::theme::TRAYS[3].accent));
    assert!(!p.dark);
}

#[gpui_kit::test]
fn tab_reaches_the_theme_group_and_the_arrows_then_change_the_theme(cx: &mut TestAppContext) {
    let _serial = serial();
    let (window, ws) = open_settings_tall(cx);
    let mut presses = 0;
    while focused_theme(cx, window, &ws).is_none() && presses < 60 {
        visual(cx, window).simulate_keystrokes("tab");
        presses += 1;
    }
    assert!(
        focused_theme(cx, window, &ws).is_some(),
        "tab never reached the theme group"
    );
    let at = focused_theme(cx, window, &ws).unwrap();
    visual(cx, window).simulate_keystrokes(if at == 0 { "right" } else { "left" });
    assert_ne!(saved_settings().theme, ThemeChoice::Dark);
}

#[gpui_kit::test]
fn tab_stops_only_on_the_chosen_theme(cx: &mut TestAppContext) {
    let _serial = serial();
    let (window, ws) = open_settings_tall(cx);
    click(cx, window, "theme-system");
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..80 {
        visual(cx, window).simulate_keystrokes("tab");
        seen.extend(focused_theme(cx, window, &ws));
    }
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), [2]);
}
