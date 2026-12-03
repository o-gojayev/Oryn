use super::*;
use crate::theme::{OrynTheme, contrast, palette};
use gpui_kit::{Hsla, Rgba};
use oryn_core::settings::ThemeChoice;

fn rgb(c: Hsla) -> u32 {
    let r: Rgba = c.into();
    let ch = |v: f32| (v * 255.0).round() as u32;
    (ch(r.r) << 16) | (ch(r.g) << 8) | ch(r.b)
}

fn go_light(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update(|cx| {
        cx.global_mut::<OrynTheme>().choice = ThemeChoice::Light;
        cx.refresh_windows();
    });
    frame(cx, window);
}

fn ring_on(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str, side: f32) -> Hsla {
    let at = bounds_of(cx, window, sel);
    let centre = gpui_kit::point(at.center().x, at.top() + gpui_kit::px(side / 2.0));
    cx.update_window(window, |_, w, cx| {
        w.render_frame(cx);
        let scale = w.scale_factor();
        let (x, y) = (centre.x.as_f32() * scale, centre.y.as_f32() * scale);
        w.painted_quads()
            .iter()
            .filter(|q| {
                let b = q.bounds;
                (b.size.width.0 - side * scale).abs() < 0.5
                    && (b.size.height.0 - side * scale).abs() < 0.5
                    && q.border_widths.top.0 > 0.0
                    && x >= b.origin.x.0
                    && x <= b.origin.x.0 + b.size.width.0
                    && y >= b.origin.y.0
                    && y <= b.origin.y.0 + b.size.height.0
            })
            .map(|q| q.border_color)
            .next_back()
    })
    .unwrap()
    .expect("the selected ring is painted")
}

#[gpui_kit::test]
fn the_selected_accent_swatch_ring_is_visible_in_the_light_theme(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    go_light(cx, window);
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-look");
    let ring = ring_on(cx, window, "tray-0", 30.0);
    let card = cx.update(|cx| palette(cx)).card;
    let ratio = contrast(rgb(ring), rgb(card));
    assert!(ratio >= 3.0, "swatch ring is {ratio:.2} against the card");
}

#[gpui_kit::test]
fn the_selected_tag_filter_ring_is_visible_in_the_light_theme(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    go_light(cx, window);
    tags_tool_on(cx, window, &ws, "notes.txt");
    let ring = ring_on(cx, window, "tag-filter-0", 22.0);
    let card = cx.update(|cx| palette(cx)).card;
    let ratio = contrast(rgb(ring), rgb(card));
    assert!(
        ratio >= 3.0,
        "tag filter ring is {ratio:.2} against the card"
    );
}
