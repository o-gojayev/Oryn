use super::*;
use crate::theme::{OrynTheme, contrast, palette};
use gpui_kit::{Hsla, Rgba};
use oryn_core::settings::ThemeChoice;

fn rgb(c: Hsla) -> u32 {
    let r: Rgba = c.into();
    let ch = |v: f32| (v * 255.0).round() as u32;
    (ch(r.r) << 16) | (ch(r.g) << 8) | ch(r.b)
}

fn over(top: Hsla, under: Hsla) -> u32 {
    let (t, u): (Rgba, Rgba) = (top.into(), under.into());
    let mix = |a: f32, b: f32| a * t.a + b * (1.0 - t.a);
    let ch = |v: f32| (v * 255.0).round() as u32;
    (ch(mix(t.r, u.r)) << 16) | (ch(mix(t.g, u.g)) << 8) | ch(mix(t.b, u.b))
}

fn go_light(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update(|cx| {
        cx.global_mut::<OrynTheme>().choice = ThemeChoice::Light;
        cx.refresh_windows();
    });
    frame(cx, window);
}

#[gpui_kit::test]
fn the_off_toggle_track_is_visible_against_the_card_in_the_light_theme(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    go_light(cx, window);
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-files");
    click(cx, window, "settings-hidden");
    let row = bounds_of(cx, window, "settings-hidden");
    let track = cx
        .update_window(window, |_, w, cx| {
            w.render_frame(cx);
            let scale = w.scale_factor();
            let (x, y) = (
                (row.right().as_f32() - 18.0) * scale,
                row.center().y.as_f32() * scale,
            );
            w.painted_quads()
                .iter()
                .filter(|q| {
                    let b = q.bounds;
                    (b.size.width.0 - 36.0 * scale).abs() < 0.5
                        && (b.size.height.0 - 20.0 * scale).abs() < 0.5
                        && x >= b.origin.x.0
                        && x <= b.origin.x.0 + b.size.width.0
                        && y >= b.origin.y.0
                        && y <= b.origin.y.0 + b.size.height.0
                })
                .filter_map(|q| q.background.as_solid())
                .next_back()
        })
        .unwrap()
        .expect("the off track is painted");
    let p = cx.update(|cx| palette(cx));
    let ratio = contrast(over(track, p.card), rgb(p.card));
    assert!(ratio >= 3.0, "track is {ratio:.2} against the card");
}

#[gpui_kit::test]
fn file_type_and_folder_icons_read_on_the_card_in_the_light_theme_for_every_accent(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    go_light(cx, window);
    for (ix, tray) in crate::theme::TRAYS.iter().enumerate() {
        cx.update(|cx| {
            cx.global_mut::<OrynTheme>().tray = ix;
            cx.refresh_windows();
        });
        frame(cx, window);
        let p = cx.update(|cx| palette(cx));
        let card = rgb(p.card);
        assert!(
            contrast(rgb(p.accent_text), card) >= 3.0,
            "{} folder",
            tray.name
        );
        for key in ["md", "yaml", "js", "ts", "css", "git", "html"] {
            let icon = p.icon(oryn_core::icons::icon_color(key).unwrap());
            assert!(contrast(rgb(icon), card) >= 3.0, "{} {key}", tray.name);
        }
    }
}

#[gpui_kit::test]
fn a_grid_folder_is_drawn_in_the_light_theme(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir_all(a.join("folder")).unwrap();
    let (window, _ws) = open(cx, &a, &b);
    go_light(cx, window);
    send(cx, window, crate::actions::ViewGrid);
    let folder = bounds_of(cx, window, "grid-folder-folder");
    let tile = bounds_of(cx, window, "row-folder");
    assert!(folder.left() >= tile.left() && folder.right() <= tile.right());
}
