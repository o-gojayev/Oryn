use super::*;

fn last_crumb(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
) -> Option<Bounds<gpui_kit::Pixels>> {
    frame(cx, window);
    let mut found = None;
    for i in 0..32 {
        let sel = leak(format!("crumb-{i}"));
        match VisualTestContext::from_window(window, cx).debug_bounds(sel) {
            Some(b) => found = Some(b),
            None => break,
        }
    }
    found
}

#[gpui_kit::test]
fn the_current_folder_crumb_and_settings_stay_visible_in_a_small_window_with_many_tabs(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let deep = a.join("one").join("two").join("three");
    std::fs::create_dir_all(&deep).unwrap();
    let (window, _ws) = open(cx, &deep, &b);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(900.0), px(560.0)));
    for _ in 0..6 {
        send(cx, window, crate::actions::NewTab);
    }
    let width = cx
        .update_window(window, |_, w, _| w.viewport_size().width.as_f32())
        .unwrap();
    let settings = bounds_of(cx, window, "btn-settings");
    assert!(
        settings.right().as_f32() <= width,
        "settings {settings:?} past {width}"
    );
    let crumb = last_crumb(cx, window).expect("a crumb for the current folder");
    assert!(
        crumb.right().as_f32() <= width,
        "crumb {crumb:?} past {width}"
    );
}

#[gpui_kit::test]
fn a_long_path_hides_whole_folders_and_never_cuts_one_in_half(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let names = [
        "first-folder",
        "second-folder",
        "third-folder",
        "fourth-folder",
    ];
    let deep = names.iter().fold(a.clone(), |p, n| p.join(n));
    std::fs::create_dir_all(&deep).unwrap();
    let (window, _ws) = open(cx, &deep, &b);
    for width in [900.0, 1000.0, 1100.0, 1300.0] {
        VisualTestContext::from_window(window, cx).simulate_resize(size(px(width), px(700.0)));
        let current = last_crumb(cx, window).expect("a crumb for the current folder");
        let area = bounds_of(cx, window, "crumbs");
        assert!(
            current.top() >= area.top() && current.bottom() <= area.bottom(),
            "{width} {current:?} {area:?}"
        );
        let mut lefts = Vec::new();
        for i in 0..32 {
            let sel = leak(format!("crumb-item-{i}"));
            let Some(item) = VisualTestContext::from_window(window, cx).debug_bounds(sel) else {
                break;
            };
            let whole = item.left() >= area.left() && item.right() <= area.right();
            let hidden = item.top() >= area.bottom();
            assert!(whole || hidden, "{width} {sel} {item:?} {area:?}");
            if !hidden {
                lefts.push(item.left());
            }
        }
        assert!(
            lefts[0] <= area.left() + px(24.0),
            "{width} {lefts:?} {area:?}"
        );
    }
}

#[gpui_kit::test]
fn every_toolbar_button_stays_inside_a_small_window(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "settings-size-16");
    click(cx, window, "btn-settings-done");
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(900.0), px(560.0)));
    cx.run_until_parked();
    for name in [
        "tool-up",
        "tool-view-list",
        "tool-view-columns",
        "tool-preview-panel",
        "tool-more",
    ] {
        let button = bounds_of(cx, window, name);
        assert!(button.right() <= px(900.0), "{name}: {button:?}");
    }
}

#[gpui_kit::test]
fn the_toolbar_stays_on_one_line_in_a_wide_window(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(900.0)));
    cx.run_until_parked();
    let up = bounds_of(cx, window, "tool-up");
    let more = bounds_of(cx, window, "tool-more");
    assert_eq!(up.top(), more.top());
}

#[gpui_kit::test]
fn the_tab_stays_readable_in_a_small_window(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    bounds_of(cx, window, "btn-terminal");
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "settings-size-16");
    click(cx, window, "btn-settings-done");
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(700.0), px(560.0)));
    cx.run_until_parked();
    let tab = bounds_of(cx, window, "tab-0");
    assert!(tab.size.width >= px(60.0), "{tab:?}");
    let settings = bounds_of(cx, window, "btn-settings");
    assert!(settings.right() <= px(700.0), "{settings:?}");
    let mut v = VisualTestContext::from_window(window, cx);
    assert!(v.debug_bounds("btn-remote").is_none());
    assert!(v.debug_bounds("btn-terminal").is_none());
}

fn more_looks_active(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    let button = bounds_of(cx, window, "tool-more");
    cx.update_window(window, |_, w, cx| {
        w.render_frame(cx);
        let color = gpui_kit::Background::from(crate::theme::palette(cx).accent_soft);
        let scale = w.scale_factor();
        w.painted_quads().iter().any(|q| {
            q.background == color
                && (q.bounds.origin.x.0 / scale - button.origin.x.as_f32()).abs() < 1.0
                && (q.bounds.origin.y.0 / scale - button.origin.y.as_f32()).abs() < 1.0
        })
    })
    .unwrap()
}

#[gpui_kit::test]
fn only_its_own_menu_makes_the_more_button_look_active(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    click(cx, window, "tool-file-types");
    assert!(!more_looks_active(cx, window));
    keys(cx, window, "escape");
    click(cx, window, "tool-more");
    assert!(more_looks_active(cx, window));
}

#[gpui_kit::test]
fn the_terminal_button_in_the_header_opens_and_hides_the_terminal(cx: &mut TestAppContext) {
    let _serial = serial();
    cx.executor().allow_parking();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "btn-terminal");
    assert!(overlays(cx, &ws).contains(&"terminal"));
    click(cx, window, "btn-terminal");
    assert!(!overlays(cx, &ws).contains(&"terminal"));
}

#[gpui_kit::test]
fn the_toolbar_takes_the_title_spot_in_a_wide_window_and_its_own_row_in_a_small_one(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(900.0)));
    cx.run_until_parked();
    let up = bounds_of(cx, window, "tool-up");
    let settings = bounds_of(cx, window, "btn-settings");
    assert_eq!(up.center().y, settings.center().y);
    assert!(
        VisualTestContext::from_window(window, cx)
            .debug_bounds("folder-title")
            .is_none()
    );

    VisualTestContext::from_window(window, cx).simulate_resize(size(px(900.0), px(560.0)));
    cx.run_until_parked();
    let up = bounds_of(cx, window, "tool-up");
    let settings = bounds_of(cx, window, "btn-settings");
    assert!(up.top() > settings.bottom(), "{up:?} {settings:?}");
}

#[gpui_kit::test]
fn every_header_control_stays_inside_a_1280_window_with_the_sidebar_and_all_buttons(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, window, _ws, _chrome) = with_chrome(cx);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1280.0), px(800.0)));
    cx.run_until_parked();
    let close = bounds_of(cx, window, "win-close");
    assert!(close.right() <= px(1280.0), "{close:?}");
    let up = bounds_of(cx, window, "tool-up");
    assert!(up.top() > close.bottom(), "{up:?} {close:?}");
}
