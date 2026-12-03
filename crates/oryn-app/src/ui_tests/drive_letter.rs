use super::*;
use crate::workspace::drive_text;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, Render, Styled, Window, div,
};
use oryn_core::stats::{Volume, volume_label};
use oryn_core::tools::launch::Os;

const LONG: &str = "projects (\\\\fileserver01.office.example)";

fn volume(name: &str, mount: &str) -> Volume {
    Volume {
        name: name.into(),
        mount: mount.into(),
        total: 100,
        free: 40,
        removable: false,
        network: false,
    }
}

struct Row {
    volume: Volume,
    os: Os,
}

impl Render for Row {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .items_start()
            .child(
                div()
                    .flex()
                    .w(px(160.0))
                    .debug_selector(|| "row".into())
                    .child(drive_text(0, &self.volume, self.os)),
            )
            .child(
                div()
                    .debug_selector(|| "whole".into())
                    .child(volume_label(&self.volume, self.os)),
            )
    }
}

fn row(cx: &mut TestAppContext, volume: Volume, os: Os) -> AnyWindowHandle {
    cx.add_window(|_, _| Row { volume, os }).into()
}

#[gpui_kit::test]
fn a_long_name_leaves_the_drive_letter_visible(cx: &mut TestAppContext) {
    let _serial = serial();
    let short = row(cx, volume("C", "P:\\"), Os::Windows);
    let wanted = bounds_of(cx, short, "drive-letter-0").size.width;
    let long = row(cx, volume(LONG, "P:\\"), Os::Windows);
    let (all, letter) = (
        bounds_of(cx, long, "row"),
        bounds_of(cx, long, "drive-letter-0"),
    );
    assert!(bounds_of(cx, long, "whole").size.width > all.size.width);
    assert!(wanted > px(0.0));
    assert_eq!(letter.size.width, wanted);
    assert_eq!(letter.right(), all.right());
    assert_eq!(bounds_of(cx, long, "drive-name-0").right(), letter.left());
}

#[gpui_kit::test]
fn a_name_that_fits_looks_like_one_text(cx: &mut TestAppContext) {
    let _serial = serial();
    let window = row(cx, volume("System", "C:\\"), Os::Windows);
    let name = bounds_of(cx, window, "drive-name-0");
    let letter = bounds_of(cx, window, "drive-letter-0");
    let whole = bounds_of(cx, window, "whole");
    assert_eq!(letter.left(), name.right());
    assert_eq!(letter.right() - name.left(), whole.size.width);
}

#[gpui_kit::test]
fn a_drive_on_macos_and_linux_has_no_letter(cx: &mut TestAppContext) {
    let _serial = serial();
    for os in [Os::Mac, Os::Linux] {
        let window = row(cx, volume("USB", "/Volumes/USB"), os);
        assert!(on_screen(cx, window, "drive-name-0"));
        assert!(!on_screen(cx, window, "drive-letter-0"));
    }
}

fn sidebar(cx: &mut TestAppContext) -> (AnyWindowHandle, tempfile::TempDir) {
    let (tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cx.update(|cx| {
        ws.update(cx, |w, cx| {
            w.set_volumes_for_test(vec![volume(LONG, "P:\\")], cx)
        })
    });
    (window, tmp)
}

#[cfg(windows)]
#[gpui_kit::test]
fn the_sidebar_shows_the_letter_of_a_drive_with_a_long_name(cx: &mut TestAppContext) {
    let _serial = serial();
    let (window, _tmp) = sidebar(cx);
    let all = bounds_of(cx, window, "drive-0");
    let letter = bounds_of(cx, window, "drive-letter-0");
    assert!(letter.size.width > px(0.0));
    assert!(letter.right() <= all.right(), "{letter:?} {all:?}");
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn the_sidebar_shows_a_drive_without_a_letter(cx: &mut TestAppContext) {
    let _serial = serial();
    let (window, _tmp) = sidebar(cx);
    assert!(on_screen(cx, window, "drive-0"));
    assert!(on_screen(cx, window, "drive-name-0"));
    assert!(!on_screen(cx, window, "drive-letter-0"));
}
