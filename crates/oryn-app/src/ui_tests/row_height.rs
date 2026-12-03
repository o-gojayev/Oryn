use super::*;
use oryn_core::settings::RowHeight;

fn tall_window(cx: &mut TestAppContext, window: AnyWindowHandle) {
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(1800.0)));
}

fn saved_settings() -> oryn_core::settings::Settings {
    oryn_core::settings::Settings::load_from(&data_dir().join("settings.json"))
}

fn row_height(cx: &mut TestAppContext, window: AnyWindowHandle, name: &'static str) -> f32 {
    bounds_of(cx, window, name).size.height.as_f32()
}

fn many(a: &Path) {
    for n in 0..60 {
        std::fs::write(a.join(format!("f{n:02}.txt")), "x").unwrap();
    }
}

fn focused(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
) -> Option<usize> {
    cx.update_window(window, |_, w, cx| {
        ws.read(cx)
            .row_height_focus
            .iter()
            .position(|f| f.is_focused(w))
    })
    .unwrap()
}

fn open_settings(
    cx: &mut TestAppContext,
    a: &Path,
    b: &Path,
) -> (AnyWindowHandle, Entity<Workspace>) {
    let (window, ws) = open(cx, a, b);
    tall_window(cx, window);
    send(cx, window, crate::actions::OpenSettings);
    (window, ws)
}

#[gpui_kit::test]
fn the_row_height_group_sits_after_the_accent_colors_with_three_choices(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open_settings(cx, &a, &b);
    let accent = bounds_of(cx, window, "settings-accent");
    let group = bounds_of(cx, window, "row-height-group");
    assert!(accent.bottom() <= group.top());
    for sel in [
        "row-height-compact",
        "row-height-normal",
        "row-height-roomy",
    ] {
        let button = bounds_of(cx, window, sel);
        assert!(button.left() >= group.left() && button.right() <= group.right());
    }
}

#[gpui_kit::test]
fn rows_are_30_pixels_until_a_height_is_chosen(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    assert_eq!(row_height(cx, window, "row-notes.txt"), 30.0);
}

#[gpui_kit::test]
fn each_choice_resizes_the_rows_at_once_and_is_saved(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open_settings(cx, &a, &b);
    click(cx, window, "row-height-compact");
    assert_eq!(row_height(cx, window, "row-notes.txt"), 24.0);
    assert_eq!(saved_settings().row_height, RowHeight::Compact);
    click(cx, window, "row-height-roomy");
    assert_eq!(row_height(cx, window, "row-notes.txt"), 38.0);
    assert_eq!(saved_settings().row_height, RowHeight::Roomy);
    click(cx, window, "row-height-normal");
    assert_eq!(row_height(cx, window, "row-notes.txt"), 30.0);
    assert_eq!(saved_settings().row_height, RowHeight::Normal);
}

#[gpui_kit::test]
fn the_choice_comes_back_after_a_restart(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open_settings(cx, &a, &b);
    click(cx, window, "row-height-roomy");
    let (window, _ws) = open(cx, &a, &b);
    assert_eq!(row_height(cx, window, "row-notes.txt"), 38.0);
}

#[gpui_kit::test]
fn an_unknown_value_in_the_file_gives_normal_rows(cx: &mut TestAppContext) {
    let _serial = serial();
    std::fs::write(data_dir().join("settings.json"), r#"{"rowHeight": "huge"}"#).unwrap();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    assert_eq!(row_height(cx, window, "row-notes.txt"), 30.0);
}

#[gpui_kit::test]
fn both_panes_and_new_tabs_follow_the_choice(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(b.join("other.txt"), "x").unwrap();
    let (window, ws) = open_settings(cx, &a, &b);
    click(cx, window, "row-height-compact");
    assert_eq!(row_height(cx, window, "row-other.txt"), 24.0);
    send(cx, window, crate::actions::NewTab);
    let heights = cx.update(|cx| {
        let ws = ws.read(cx);
        [0, 1].map(|side| ws.pane_at(side).read(cx).row_height)
    });
    assert_eq!(heights, [RowHeight::Compact; 2]);
    let tab_rows = row_height(cx, window, "row-notes.txt");
    assert_eq!(tab_rows, 24.0);
}

#[gpui_kit::test]
fn a_click_lands_on_the_row_under_the_pointer_at_every_height(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    many(&a);
    let (window, ws) = open(cx, &a, &b);
    tall_window(cx, window);
    for sel in ["row-height-compact", "row-height-roomy"] {
        send(cx, window, crate::actions::OpenSettings);
        click(cx, window, sel);
        click(cx, window, "btn-settings-done");
        let first = bounds_of(cx, window, "row-f00.txt");
        let second = bounds_of(cx, window, "row-f01.txt");
        assert_eq!(second.top() - first.top(), first.size.height);
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_click(second.center(), Modifiers::none());
        v.run_until_parked();
        assert_eq!(cursor_name(cx, &ws), "f01.txt");
    }
}

#[gpui_kit::test]
fn page_down_moves_further_when_the_rows_are_shorter(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    many(&a);
    let (window, ws) = open_settings(cx, &a, &b);
    let page = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let pane = ws.read(cx).pane_at(0);
            pane.update(cx, |p, _| p.cursor = 0);
        });
        send(cx, window, crate::actions::PageDown);
        cx.update(|cx| ws.read(cx).pane_at(0).read(cx).cursor)
    };
    click(cx, window, "btn-settings-done");
    let normal = page(cx);
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "row-height-compact");
    click(cx, window, "btn-settings-done");
    let compact = page(cx);
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "row-height-roomy");
    click(cx, window, "btn-settings-done");
    let roomy = page(cx);
    assert!(
        compact > normal && normal > roomy,
        "{compact} {normal} {roomy}"
    );
}

#[gpui_kit::test]
fn the_cursor_row_stays_on_screen_after_the_height_changes(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    many(&a);
    let (window, ws) = open_settings(cx, &a, &b);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(700.0)));
    click(cx, window, "btn-settings-done");
    cursor_to(cx, &ws, "f40.txt");
    frame(cx, window);
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "row-height-roomy");
    click(cx, window, "btn-settings-done");
    frame(cx, window);
    let row = bounds_of(cx, window, "row-f40.txt");
    assert!(row.bottom() <= px(700.0) && row.top() >= px(0.0), "{row:?}");
}

#[gpui_kit::test]
fn a_click_gives_the_button_the_focus_and_the_arrow_keys_step_the_height(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open_settings(cx, &a, &b);
    assert_eq!(focused(cx, window, &ws), None);
    click(cx, window, "row-height-roomy");
    assert_eq!(focused(cx, window, &ws), Some(2));
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_keystrokes("left");
    assert_eq!(saved_settings().row_height, RowHeight::Normal);
    v.simulate_keystrokes("left left");
    assert_eq!(saved_settings().row_height, RowHeight::Compact);
    v.simulate_keystrokes("right right right");
    assert_eq!(saved_settings().row_height, RowHeight::Roomy);
    assert_eq!(focused(cx, window, &ws), Some(2));
}

#[gpui_kit::test]
fn searching_the_settings_for_row_finds_the_group(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open_settings(cx, &a, &b);
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_input("rows");
    v.run_until_parked();
    bounds_of(cx, window, "row-height-group");
}
