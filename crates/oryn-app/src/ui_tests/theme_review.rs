use super::*;
use crate::theme::{OrynTheme, contrast, hex, palette};
use crate::tools::git::line_look;
use crate::tools::replace::{ReplaceTool, skipped_dim};
use gpui_kit::{Hsla, Rgba};
use oryn_core::settings::ThemeChoice;
use oryn_core::tools::repo::LineKind;

fn rgb(c: Hsla) -> (f32, f32, f32) {
    let c: Rgba = c.into();
    (c.r * 255.0, c.g * 255.0, c.b * 255.0)
}

fn pack(c: (f32, f32, f32)) -> u32 {
    ((c.0.round() as u32) << 16) | ((c.1.round() as u32) << 8) | c.2.round() as u32
}

fn fill(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    field: &Entity<gpui_kit::component::input::InputState>,
    text: &str,
) {
    cx.update_window(window, |_, w, cx| {
        field.update(cx, |s, cx| s.set_value(text.to_string(), w, cx))
    })
    .unwrap();
}

fn go(cx: &mut TestAppContext, window: AnyWindowHandle, choice: ThemeChoice, tray: usize) {
    cx.update(|cx| {
        let t = cx.global_mut::<OrynTheme>();
        t.choice = choice;
        t.tray = tray;
        cx.refresh_windows();
    });
    frame(cx, window);
}

#[gpui_kit::test]
fn a_diff_hunk_header_reads_in_light_for_every_accent_and_keeps_the_accent_in_dark(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    for tray in 0..crate::theme::TRAYS.len() {
        go(cx, window, ThemeChoice::Light, tray);
        let p = cx.update(|cx| palette(cx));
        let (bg, fg, _) = line_look(LineKind::Hunk, &p);
        let tint = bg.a;
        let tinted = |surface: Hsla| {
            let (s, t) = (rgb(surface), rgb(hex(crate::theme::TRAYS[tray].accent)));
            pack((
                s.0 + (t.0 - s.0) * tint,
                s.1 + (t.1 - s.1) * tint,
                s.2 + (t.2 - s.2) * tint,
            ))
        };
        for surface in [p.bg, p.card] {
            let ratio = contrast(pack(rgb(fg)), tinted(surface));
            assert!(ratio >= 4.5, "tray {tray} hunk header is {ratio:.2}");
        }
        go(cx, window, ThemeChoice::Dark, tray);
        let p = cx.update(|cx| palette(cx));
        assert_eq!(line_look(LineKind::Hunk, &p).1, p.accent);
    }
}

#[test]
fn only_the_light_theme_dims_the_header_of_a_skipped_file() {
    assert_eq!(skipped_dim(true, true), (1.0, 1.0));
    assert_eq!(skipped_dim(true, false), (1.0, 1.0));
    assert_eq!(skipped_dim(false, true), (0.45, 1.0));
    assert_eq!(skipped_dim(false, false), (1.0, 0.45));
}

#[gpui_kit::test]
fn a_skipped_file_card_is_drawn_in_both_themes(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(1800.0)));
    send(cx, window, crate::actions::ShowReplace);
    let tool = cx
        .update(|cx| ws.read(cx).tool_view::<ReplaceTool>())
        .expect("the replace tool is open");
    let (find, with) = cx.update(|cx| (tool.read(cx).find_field(), tool.read(cx).replace_field()));
    fill(cx, window, &find, "hello");
    fill(cx, window, &with, "world");
    click(cx, window, "rep-preview");
    wait_until(cx, "the replace preview", |cx| {
        cx.update(|cx| !tool.read(cx).hit_paths().is_empty())
    });
    frame(cx, window);
    click(cx, window, "rep-file-0");
    for choice in [ThemeChoice::Light, ThemeChoice::Dark] {
        go(cx, window, choice, 0);
        bounds_of(cx, window, "rep-file-0");
    }
}
