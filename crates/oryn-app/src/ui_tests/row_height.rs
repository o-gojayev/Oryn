use super::*;
use oryn_core::settings::RowHeight;
use oryn_core::ui::arrange::ViewMode;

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
            pane.update(cx, |p, _| p.cursor = Some(0));
        });
        send(cx, window, crate::actions::PageDown);
        cx.update(|cx| ws.read(cx).pane_at(0).read(cx).cursor.unwrap_or(0))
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

fn on_screen(cx: &mut TestAppContext, window: AnyWindowHandle, name: &'static str) -> bool {
    let head = bounds_of(cx, window, "head-name");
    let row = bounds_of(cx, window, name);
    let status = bounds_of(cx, window, "status-left");
    row.top() >= head.bottom() && row.bottom() <= status.top()
}

#[gpui_kit::test]
fn the_cursor_row_stays_on_screen_through_every_height_from_any_place(cx: &mut TestAppContext) {
    let _serial = serial();
    for (count, down, scale) in [
        (80, 10, 100),
        (80, 50, 100),
        (80, 79, 100),
        (30, 25, 100),
        (80, 50, 125),
        (80, 50, 80),
    ] {
        std::fs::write(
            data_dir().join("settings.json"),
            format!(r#"{{"uiScale": {scale}}}"#),
        )
        .unwrap();
        let (_tmp, a, b) = dirs();
        for n in 0..count {
            std::fs::write(a.join(format!("f{n:02}.txt")), "x").unwrap();
        }
        let (window, ws) = open(cx, &a, &b);
        tall_window(cx, window);
        VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(860.0)));
        frame(cx, window);
        for _ in 0..down {
            send(cx, window, crate::actions::MoveDown);
        }
        frame(cx, window);
        let name = cx.update(|cx| {
            let pane = ws.read(cx).pane_at(0);
            pane.read(cx).row_at_cursor().unwrap().name.to_string()
        });
        let sel: &'static str = Box::leak(format!("row-{name}").into_boxed_str());
        assert!(on_screen(cx, window, sel), "{count} {down} {scale} start");
        for pick in [
            "row-height-compact",
            "row-height-roomy",
            "row-height-normal",
            "row-height-compact",
            "row-height-normal",
        ] {
            send(cx, window, crate::actions::OpenSettings);
            click(cx, window, pick);
            click(cx, window, "btn-settings-done");
            frame(cx, window);
            assert!(on_screen(cx, window, sel), "{count} {down} {scale} {pick}");
        }
    }
}

fn cursor_sel(cx: &mut TestAppContext, ws: &Entity<Workspace>, side: usize) -> &'static str {
    let name = cx.update(|cx| {
        let pane = ws.read(cx).pane_at(side);
        pane.read(cx).row_at_cursor().unwrap().name.to_string()
    });
    Box::leak(format!("row-{name}").into_boxed_str())
}

#[gpui_kit::test]
fn an_inactive_tab_shows_its_cursor_row_when_it_comes_back(cx: &mut TestAppContext) {
    let _serial = serial();
    for heights in [
        [
            "row-height-compact",
            "row-height-roomy",
            "row-height-normal",
        ],
        [
            "row-height-roomy",
            "row-height-compact",
            "row-height-normal",
        ],
    ] {
        for (first, second) in [(50, 70), (79, 10), (30, 60)] {
            let (_tmp, a, b) = dirs();
            for n in 0..80 {
                std::fs::write(a.join(format!("f{n:02}.txt")), "x").unwrap();
            }
            let (window, ws) = open(cx, &a, &b);
            VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(700.0)));
            frame(cx, window);
            for _ in 0..first {
                send(cx, window, crate::actions::MoveDown);
            }
            send(cx, window, crate::actions::NewTab);
            for _ in 0..second {
                send(cx, window, crate::actions::MoveDown);
            }
            for pick in heights {
                send(cx, window, crate::actions::OpenSettings);
                click(cx, window, pick);
                click(cx, window, "btn-settings-done");
                for _ in 0..2 {
                    send(cx, window, crate::actions::PrevTab);
                    frame(cx, window);
                    let sel = cursor_sel(cx, &ws, 0);
                    assert!(on_screen(cx, window, sel), "{first} {second} {pick} {sel}");
                    send(cx, window, crate::actions::NextTab);
                    frame(cx, window);
                    let sel = cursor_sel(cx, &ws, 0);
                    assert!(on_screen(cx, window, sel), "{first} {second} {pick} {sel}");
                }
            }
        }
    }
}

#[gpui_kit::test]
fn tab_reaches_the_row_height_group(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::OpenSettings);
    frame(cx, window);
    let mut reached = false;
    for _ in 0..60 {
        keys(cx, window, "tab");
        reached = reached
            || cx
                .update_window(window, |_, w, cx| {
                    let ws = ws.read(cx);
                    ws.row_height_focus.iter().any(|h| h.is_focused(w))
                })
                .unwrap();
    }
    assert!(reached);
}

#[gpui_kit::test]
fn page_down_in_columns_and_grid_ignores_the_row_height(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    many(&a);
    let (window, ws) = open(cx, &a, &b);
    tall_window(cx, window);
    for view in [ViewMode::Columns, ViewMode::Grid] {
        cx.update(|cx| {
            ws.read(cx)
                .pane_at(0)
                .update(cx, |p, cx| p.set_view(view, cx))
        });
        cx.run_until_parked();
        let mut landed = Vec::new();
        for height in [RowHeight::Compact, RowHeight::Normal, RowHeight::Roomy] {
            cx.update(|cx| {
                ws.read(cx)
                    .pane_at(0)
                    .update(cx, |p, cx| p.set_row_height(height, cx))
            });
            send(cx, window, crate::actions::MoveHome);
            send(cx, window, crate::actions::PageDown);
            landed.push(cursor_name(cx, &ws));
        }
        assert_eq!(landed[0], landed[1], "{view:?}");
        assert_eq!(landed[1], landed[2], "{view:?}");
    }
}

#[gpui_kit::test]
fn tab_stops_only_on_the_chosen_row_height(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open_settings(cx, &a, &b);
    click(cx, window, "row-height-roomy");
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..80 {
        keys(cx, window, "tab");
        seen.extend(focused(cx, window, &ws));
    }
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), [2]);
}
