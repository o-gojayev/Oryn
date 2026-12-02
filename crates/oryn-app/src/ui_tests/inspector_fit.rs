use super::*;
use crate::actions::*;

fn open_columns(cx: &mut TestAppContext, a: &Path, b: &Path, width: f32) -> AnyWindowHandle {
    let (window, _ws) = open(cx, a, b);
    send(cx, window, ViewColumns);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(width), px(700.0)));
    frame(cx, window);
    window
}

fn within(inner: Bounds<gpui_kit::Pixels>, outer: Bounds<gpui_kit::Pixels>) -> bool {
    inner.left() >= outer.left() && inner.right() <= outer.right()
}

fn inside_columns(cx: &mut TestAppContext, window: AnyWindowHandle, what: &str) {
    let pane = bounds_of(cx, window, "columns");
    let panel = bounds_of(cx, window, "inspector");
    assert!(within(panel, pane), "{what}: panel {panel:?} pane {pane:?}");
    for sel in [
        "inspector-name",
        "inspector-kind",
        "inspector-size",
        "inspector-modified",
    ] {
        let text = bounds_of(cx, window, sel);
        assert!(
            within(text, panel) && within(text, pane),
            "{what}: {sel} {text:?} panel {panel:?} pane {pane:?}"
        );
    }
}

#[gpui_kit::test]
pub(crate) fn details_panel_stays_inside_a_narrow_columns_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = letters();
    for width in [700.0, 600.0] {
        let window = open_columns(cx, &a, &b, width);
        click(cx, window, "col-0-a1.txt");
        inside_columns(cx, window, &format!("{width} mouse"));
        send(cx, window, SelectDown);
        inside_columns(cx, window, &format!("{width} arrow down"));
        send(cx, window, SelectUp);
        inside_columns(cx, window, &format!("{width} arrow up"));
    }
}

#[gpui_kit::test]
pub(crate) fn details_panel_keeps_a_long_name_inside_a_narrow_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let name = "averyveryverylongnamewithnospacesaveryveryverylongnamewithnospaces.txt";
    std::fs::write(a.join(name), "x").unwrap();
    let window = open_columns(cx, &a, &b, 700.0);
    click(
        cx,
        window,
        "col-0-averyveryverylongnamewithnospacesaveryveryverylongnamewithnospaces.txt",
    );
    inside_columns(cx, window, "long name");
}

#[gpui_kit::test]
pub(crate) fn details_panel_keeps_its_width_in_a_wide_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = letters();
    let window = open_columns(cx, &a, &b, 1440.0);
    click(cx, window, "col-0-a1.txt");
    assert_eq!(bounds_of(cx, window, "inspector").size.width, px(280.0));
    inside_columns(cx, window, "wide");
}

#[gpui_kit::test]
pub(crate) fn a_folder_still_shows_its_new_column_in_full(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = letters();
    let sub = a.join("sub");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(sub.join("x.txt"), "abc").unwrap();
    for width in [1440.0, 700.0] {
        let window = open_columns(cx, &a, &b, width);
        click(cx, window, "col-0-sub");
        let pane = bounds_of(cx, window, "columns");
        let row = bounds_of(cx, window, "col-1-x.txt");
        assert!(
            row.left() >= pane.left() && row.left() < pane.right(),
            "{width}: row {row:?} pane {pane:?}"
        );
        if width == 1440.0 {
            assert!(within(row, pane), "{width}: row {row:?} pane {pane:?}");
        }
    }
}
