use super::*;

const SECTIONS: [&str; 7] = [
    "section-look",
    "section-files",
    "section-deleting",
    "section-copy-move",
    "section-window",
    "section-editor",
    "section-updates",
];

fn open_settings(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> (tempfile::TempDir, AnyWindowHandle) {
    let (tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(width), px(height)));
    send(cx, window, crate::actions::OpenSettings);
    (tmp, window)
}

fn shown(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    frame(cx, window);
    VisualTestContext::from_window(window, cx)
        .debug_bounds(sel)
        .is_some()
}

fn type_text(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) {
    click(cx, window, "settings-search");
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_input(text);
    v.run_until_parked();
}

#[gpui_kit::test]
fn settings_open_on_look_with_all_seven_sections_listed(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 1440.0, 900.0);
    for sel in SECTIONS {
        assert!(shown(cx, window, sel), "{sel} is not listed");
    }
    assert!(shown(cx, window, "settings-accent"));
    assert!(!shown(cx, window, "settings-hidden"));
}

#[gpui_kit::test]
fn picking_a_section_shows_only_its_own_settings(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 1440.0, 900.0);
    click(cx, window, "section-files");
    assert!(shown(cx, window, "settings-hidden"));
    assert!(!shown(cx, window, "settings-accent"));
    assert!(!shown(cx, window, "settings-trash"));
    click(cx, window, "section-deleting");
    assert!(shown(cx, window, "settings-trash"));
    assert!(shown(cx, window, "settings-confirm"));
    assert!(!shown(cx, window, "settings-hidden"));
}

#[gpui_kit::test]
fn search_lists_matching_settings_from_every_section(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 1440.0, 900.0);
    type_text(cx, window, "trash");
    assert!(shown(cx, window, "settings-trash"));
    assert!(shown(cx, window, "settings-confirm"));
    assert!(!shown(cx, window, "settings-accent"));
    assert!(!shown(cx, window, "settings-hidden"));
}

#[gpui_kit::test]
fn search_for_a_column_finds_both_media_columns_in_files_and_folders(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 1440.0, 900.0);
    type_text(cx, window, "column");
    assert!(shown(cx, window, "settings-dimensions"));
    assert!(shown(cx, window, "settings-length"));
    assert!(!shown(cx, window, "settings-trash"));
}

#[gpui_kit::test]
fn a_search_with_no_match_shows_no_setting(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 1440.0, 900.0);
    type_text(cx, window, "zzzqx");
    for sel in SECTIONS {
        assert!(shown(cx, window, sel), "{sel} should stay listed");
    }
    assert!(!shown(cx, window, "settings-accent"));
    assert!(!shown(cx, window, "settings-trash"));
    assert!(shown(cx, window, "settings-body"));
}

#[gpui_kit::test]
fn clearing_the_search_returns_to_the_section_that_was_picked(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 1440.0, 900.0);
    click(cx, window, "section-files");
    type_text(cx, window, "trash");
    assert!(!shown(cx, window, "settings-hidden"));
    let mut v = VisualTestContext::from_window(window, cx);
    for _ in 0..5 {
        v.simulate_keystrokes("backspace");
    }
    v.run_until_parked();
    assert!(shown(cx, window, "settings-hidden"));
    assert!(!shown(cx, window, "settings-trash"));
}

#[gpui_kit::test]
fn the_sections_and_the_footer_fit_a_small_window(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 900.0, 560.0);
    let dialog = bounds_of(cx, window, "settings-dialog");
    let last = bounds_of(cx, window, "section-updates");
    let done = bounds_of(cx, window, "btn-settings-done");
    assert!(last.bottom() <= dialog.bottom(), "{last:?} {dialog:?}");
    assert!(done.bottom() <= px(560.0), "{done:?}");
    let search = bounds_of(cx, window, "settings-search");
    assert!(search.top() >= dialog.top(), "{search:?} {dialog:?}");
}

fn press(cx: &mut TestAppContext, window: AnyWindowHandle, keys: &str) {
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_keystrokes(keys);
    v.run_until_parked();
}

#[gpui_kit::test]
fn the_search_field_has_the_focus_when_settings_open(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 1440.0, 900.0);
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_input("trash");
    v.run_until_parked();
    assert!(shown(cx, window, "settings-trash"));
    assert!(!shown(cx, window, "settings-accent"));
}

#[gpui_kit::test]
fn escape_closes_settings_from_the_search_field(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(900.0)));
    send(cx, window, crate::actions::OpenSettings);
    assert_eq!(overlays(cx, &ws), ["settings"]);
    press(cx, window, "escape");
    assert!(overlays(cx, &ws).is_empty());
    drop(tmp);
}

#[gpui_kit::test]
fn down_in_the_search_field_keeps_the_section(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 1440.0, 900.0);
    press(cx, window, "down");
    assert!(shown(cx, window, "settings-accent"));
    assert!(!shown(cx, window, "settings-hidden"));
}

#[gpui_kit::test]
fn tab_reaches_the_section_list_and_down_moves_between_sections(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 1440.0, 900.0);
    press(cx, window, "tab");
    press(cx, window, "down");
    assert!(shown(cx, window, "settings-hidden"));
    assert!(!shown(cx, window, "settings-accent"));
    press(cx, window, "up");
    assert!(shown(cx, window, "settings-accent"));
}

#[gpui_kit::test]
fn enter_and_space_pick_the_focused_section(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 1440.0, 900.0);
    press(cx, window, "tab");
    press(cx, window, "tab");
    press(cx, window, "enter");
    assert!(shown(cx, window, "settings-hidden"));
    press(cx, window, "tab");
    press(cx, window, "space");
    assert!(shown(cx, window, "settings-trash"));
    assert!(!shown(cx, window, "settings-hidden"));
}

#[gpui_kit::test]
fn tab_stays_inside_the_dialog(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(900.0), px(560.0)));
    send(cx, window, crate::actions::OpenSettings);
    for _ in 0..40 {
        press(cx, window, "tab");
    }
    assert_eq!(overlays(cx, &ws), ["settings"]);
    press(cx, window, "escape");
    assert!(overlays(cx, &ws).is_empty());
    drop(tmp);
}

#[gpui_kit::test]
fn shift_tab_goes_back_to_the_search_field_and_wraps_round(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 1440.0, 900.0);
    press(cx, window, "tab");
    press(cx, window, "tab");
    press(cx, window, "shift-tab");
    press(cx, window, "enter");
    assert!(shown(cx, window, "settings-accent"));
    press(cx, window, "shift-tab");
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_input("trash");
    v.run_until_parked();
    assert!(shown(cx, window, "settings-trash"));
    press(cx, window, "shift-tab");
    assert!(shown(cx, window, "settings-dialog"));
}

#[gpui_kit::test]
fn other_keys_on_a_section_row_pick_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 1440.0, 900.0);
    press(cx, window, "tab");
    press(cx, window, "tab");
    press(cx, window, "x");
    assert!(shown(cx, window, "settings-accent"));
}

#[gpui_kit::test]
fn picking_a_section_ends_the_search(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 1440.0, 900.0);
    type_text(cx, window, "trash");
    assert!(shown(cx, window, "settings-trash"));
    click(cx, window, "section-files");
    assert!(shown(cx, window, "settings-hidden"));
    assert!(!shown(cx, window, "settings-trash"));
}

#[gpui_kit::test]
fn the_dialog_keeps_its_place_when_the_section_changes(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window) = open_settings(cx, 1440.0, 900.0);
    let top = bounds_of(cx, window, "settings-dialog").origin;
    let row = bounds_of(cx, window, "section-updates");
    for sel in SECTIONS {
        click(cx, window, sel);
        let dialog = bounds_of(cx, window, "settings-dialog");
        assert_eq!(dialog.origin, top, "{sel}");
        assert_eq!(bounds_of(cx, window, "section-updates"), row, "{sel}");
    }
}
