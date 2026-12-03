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
