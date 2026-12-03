use super::*;
use gpui_kit::Role;
use gpui_kit::test::TestQueryExt;

const GROUP: &str = "How long to hold a drag over a folder before it opens";

fn visual(cx: &mut TestAppContext, window: AnyWindowHandle) -> VisualTestContext {
    VisualTestContext::from_window(window, cx)
}

fn in_settings(cx: &mut TestAppContext, window: AnyWindowHandle, choose: &[&'static str]) {
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-files");
    for sel in choose {
        click(cx, window, sel);
    }
    click(cx, window, "btn-settings-done");
}

fn saved_settings() -> oryn_core::settings::Settings {
    oryn_core::settings::Settings::load_from(&data_dir().join("settings.json"))
}

fn tall_window(cx: &mut TestAppContext, window: AnyWindowHandle) {
    visual(cx, window).simulate_resize(size(px(1440.0), px(1800.0)));
}

#[gpui_kit::test]
fn the_delay_choices_sit_under_open_folders_while_dragging_and_above_check_for_updates(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    tall_window(cx, window);
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-files");
    let spring = bounds_of(cx, window, "settings-spring");
    let short = bounds_of(cx, window, "spring-delay-Short");
    let long = bounds_of(cx, window, "spring-delay-Long");
    assert!(short.top() >= spring.bottom());
    assert!(long.bottom() > short.top());
}

#[gpui_kit::test]
fn while_open_folders_while_dragging_is_off_a_click_on_a_delay_choice_changes_nothing(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    tall_window(cx, window);
    in_settings(cx, window, &["settings-spring"]);
    assert!(!saved_settings().spring_loading);
    in_settings(cx, window, &["spring-delay-Long"]);
    assert_eq!(
        saved_settings().spring_delay,
        oryn_core::spring::Delay::Normal
    );
    assert!(!saved_settings().spring_loading);
}

#[gpui_kit::test]
fn once_open_folders_while_dragging_is_on_again_a_click_on_a_delay_choice_saves_it(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    tall_window(cx, window);
    in_settings(cx, window, &["settings-spring"]);
    in_settings(cx, window, &["settings-spring", "spring-delay-Long"]);
    let saved = saved_settings();
    assert!(saved.spring_loading);
    assert_eq!(saved.spring_delay, oryn_core::spring::Delay::Long);
}

#[gpui_kit::test]
fn the_saved_delay_stays_when_open_folders_while_dragging_is_turned_off_and_on_again(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    tall_window(cx, window);
    in_settings(cx, window, &["spring-delay-Long"]);
    in_settings(cx, window, &["settings-spring"]);
    in_settings(cx, window, &["settings-spring"]);
    let saved = saved_settings();
    assert!(saved.spring_loading);
    assert_eq!(saved.spring_delay, oryn_core::spring::Delay::Long);
}

#[gpui_kit::test]
fn a_screen_reader_names_the_delay_choices_as_a_radio_group(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    tall_window(cx, window);
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-files");
    frame(cx, window);
    let role = cx
        .update_window(window, |_, window, _| window.find_by_label(GROUP).role())
        .unwrap();
    assert_eq!(role, Some(Role::RadioGroup));
}
