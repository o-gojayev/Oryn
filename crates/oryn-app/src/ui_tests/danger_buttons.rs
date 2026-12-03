use super::*;
use crate::actions::DeleteItems;
use crate::theme::contrast;
use gpui_kit::{Hsla, Rgba};

const SEL: &str = "dialog-Move to Trash";

fn rgb(c: Hsla) -> u32 {
    let r: Rgba = c.into();
    let ch = |v: f32| (v * 255.0).round() as u32;
    (ch(r.r) << 16) | (ch(r.g) << 8) | ch(r.b)
}

fn fill_on_button(cx: &mut TestAppContext, window: AnyWindowHandle) -> u32 {
    let at = bounds_of(cx, window, SEL);
    let fills = cx
        .update_window(window, |_, w, cx| {
            w.render_frame(cx);
            let scale = w.scale_factor();
            let want = (
                at.origin.x.as_f32() * scale,
                at.origin.y.as_f32() * scale,
                at.size.width.as_f32() * scale,
                at.size.height.as_f32() * scale,
            );
            w.painted_quads()
                .iter()
                .filter(|q| {
                    let b = q.bounds;
                    (b.origin.x.0 - want.0).abs() < 0.5
                        && (b.origin.y.0 - want.1).abs() < 0.5
                        && (b.size.width.0 - want.2).abs() < 0.5
                        && (b.size.height.0 - want.3).abs() < 0.5
                })
                .filter_map(|q| q.background.as_solid())
                .collect::<Vec<_>>()
        })
        .unwrap();
    rgb(*fills.first().expect("the button paints a fill"))
}

#[gpui_kit::test]
fn the_move_to_trash_button_has_enough_contrast_for_white_text_normal_and_hover(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, DeleteItems);
    assert!(shown_dialog(cx, window));

    let normal = fill_on_button(cx, window);
    let ratio = contrast(0xffffff, normal);
    assert!(ratio >= 4.5, "normal {normal:06x} is {ratio:.2}");

    let centre = bounds_of(cx, window, SEL).center();
    VisualTestContext::from_window(window, cx).simulate_mouse_move(centre, None, Modifiers::none());
    cx.run_until_parked();
    let hover = fill_on_button(cx, window);
    let ratio = contrast(0xffffff, hover);
    assert!(ratio >= 4.5, "hover {hover:06x} is {ratio:.2}");
    assert_ne!(hover, normal);
}

fn shown_dialog(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    frame(cx, window);
    VisualTestContext::from_window(window, cx)
        .debug_bounds(SEL)
        .is_some()
}
