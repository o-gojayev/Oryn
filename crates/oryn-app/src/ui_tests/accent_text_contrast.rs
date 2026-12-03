use super::*;
use crate::theme::{OrynTheme, TRAYS, contrast, hex, palette};

fn pick_tray(cx: &mut TestAppContext, window: AnyWindowHandle, ix: usize) {
    cx.update(|cx| {
        cx.global_mut::<OrynTheme>().tray = ix;
        cx.refresh_windows();
    });
    frame(cx, window);
}

fn reads_best_on(fill: u32) -> u32 {
    [0x1c1c1e, 0xffffff]
        .into_iter()
        .max_by(|a, b| contrast(*a, fill).total_cmp(&contrast(*b, fill)))
        .unwrap()
}

#[gpui_kit::test]
fn the_text_on_every_accent_is_the_higher_contrast_of_white_and_near_black(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    for (ix, tray) in TRAYS.iter().enumerate() {
        pick_tray(cx, window, ix);
        let p = cx.update(|cx| palette(cx));
        let want = reads_best_on(tray.accent);
        assert_eq!(p.on_accent, hex(want), "{}", tray.name);
        let hover = reads_best_on(tray.accent_hover);
        assert_eq!(p.on_accent_hover, hex(hover), "{} hover", tray.name);
    }
}
