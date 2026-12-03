use super::*;

fn shown(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    frame(cx, window);
    VisualTestContext::from_window(window, cx)
        .debug_bounds(sel)
        .is_some()
}

#[gpui_kit::test]
fn the_file_type_row_is_gone_from_both_panes(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    for sel in ["chip-all", "chip-images", "chip-folders", "chip-code"] {
        assert!(!shown(cx, window, sel), "{sel} is still shown");
    }
}

#[gpui_kit::test]
fn settings_has_no_file_type_row_setting(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-files");
    assert!(shown(cx, window, "settings-hidden"));
    assert!(!shown(cx, window, "settings-type-chips"));
}
