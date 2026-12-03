use super::*;
use crate::actions::{CancelPrompt, CopyItems, OpenContextMenu, PasteAsFile, PasteItems};
use gpui_kit::{ClipboardEntry, ClipboardItem, ExternalPaths, Image, ImageFormat, point, px};

fn encoded(format: image::ImageFormat, w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    image::DynamicImage::new_rgb8(w, h)
        .write_to(&mut std::io::Cursor::new(&mut out), format)
        .unwrap();
    out
}

fn clip_text(cx: &mut TestAppContext, text: &str) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
}

fn clip_image(cx: &mut TestAppContext, format: ImageFormat, bytes: Vec<u8>) {
    cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(format, bytes)));
}

fn size_of(path: &Path) -> (u32, u32) {
    let png = std::fs::read(path).unwrap();
    assert_eq!(&png[1..4], b"PNG");
    let decoded = image::load_from_memory(&png).unwrap();
    (decoded.width(), decoded.height())
}

fn ready_to_rename(cx: &mut TestAppContext, ws: &Entity<Workspace>, name: &str) {
    assert_eq!(dialog_kind_of(cx, ws), Some("rename"));
    assert_eq!(cx.update(|cx| ws.read(cx).dialog_input_value(cx)), name);
    assert_eq!(cursor_name(cx, ws), name);
}

#[gpui_kit::test]
fn pasting_text_makes_a_text_file_that_is_ready_to_rename(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    clip_text(cx, "line one\nline two");
    send(cx, window, PasteItems);
    settle(cx, &ws, 0);
    assert_eq!(
        std::fs::read_to_string(a.join("Pasted text.txt")).unwrap(),
        "line one\nline two"
    );
    ready_to_rename(cx, &ws, "Pasted text.txt");

    type_into_dialog(cx, window, &ws, "snippet.txt");
    click(cx, window, "dialog-Rename");
    assert!(a.join("snippet.txt").is_file());
    assert!(!a.join("Pasted text.txt").exists());
}

#[gpui_kit::test]
fn a_second_paste_gets_a_numbered_name(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    clip_text(cx, "same");
    send(cx, window, PasteItems);
    send(cx, window, CancelPrompt);
    send(cx, window, PasteItems);
    settle(cx, &ws, 0);
    assert_eq!(
        std::fs::read_to_string(a.join("Pasted text.txt")).unwrap(),
        "same"
    );
    assert_eq!(
        std::fs::read_to_string(a.join("Pasted text (2).txt")).unwrap(),
        "same"
    );
    ready_to_rename(cx, &ws, "Pasted text (2).txt");
}

#[gpui_kit::test]
fn pasting_a_png_keeps_its_size(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    clip_image(cx, ImageFormat::Png, encoded(image::ImageFormat::Png, 3, 2));
    send(cx, window, PasteItems);
    settle(cx, &ws, 0);
    assert_eq!(size_of(&a.join("Pasted image.png")), (3, 2));
    ready_to_rename(cx, &ws, "Pasted image.png");
    send(cx, window, CancelPrompt);
    send(cx, window, PasteItems);
    assert_eq!(size_of(&a.join("Pasted image (2).png")), (3, 2));
}

#[gpui_kit::test]
fn pasting_a_jpeg_or_bmp_makes_a_png_of_the_same_size(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    clip_image(
        cx,
        ImageFormat::Jpeg,
        encoded(image::ImageFormat::Jpeg, 8, 5),
    );
    send(cx, window, PasteItems);
    assert_eq!(size_of(&a.join("Pasted image.png")), (8, 5));
    send(cx, window, CancelPrompt);
    clip_image(cx, ImageFormat::Bmp, encoded(image::ImageFormat::Bmp, 4, 7));
    send(cx, window, PasteItems);
    settle(cx, &ws, 0);
    assert_eq!(size_of(&a.join("Pasted image (2).png")), (4, 7));
}

#[gpui_kit::test]
fn an_image_that_cannot_be_read_is_reported(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    clip_image(cx, ImageFormat::Svg, b"<svg/>".to_vec());
    send(cx, window, PasteItems);
    assert_eq!(
        pane_notice(cx, &ws).as_deref(),
        Some("Can't read the image on the clipboard.")
    );
    assert!(!a.join("Pasted image.png").exists());
    assert_eq!(dialog_kind_of(cx, &ws), None);
}

#[gpui_kit::test]
fn files_copied_in_oryn_still_paste_as_files(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, CopyItems);
    send(cx, window, crate::actions::SwitchPane);
    send(cx, window, PasteItems);
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(b.join("notes.txt")).unwrap(),
        "hello"
    );
    assert!(!b.join("Pasted text.txt").exists());
}

#[gpui_kit::test]
fn files_copied_in_another_app_paste_as_files(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cx.write_to_clipboard(ClipboardItem {
        entries: vec![ClipboardEntry::ExternalPaths(ExternalPaths(
            [a.join("notes.txt")].into_iter().collect(),
        ))],
    });
    send(cx, window, crate::actions::SwitchPane);
    send(cx, window, PasteItems);
    cx.run_until_parked();
    settle(cx, &ws, 1);
    assert_eq!(
        std::fs::read_to_string(b.join("notes.txt")).unwrap(),
        "hello"
    );
}

#[gpui_kit::test]
fn newer_text_from_another_app_wins_over_an_old_oryn_copy(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, CopyItems);
    send(cx, window, crate::actions::SwitchPane);
    clip_text(cx, "from a browser");
    send(cx, window, PasteItems);
    settle(cx, &ws, 1);
    assert!(!b.join("notes.txt").exists());
    assert_eq!(
        std::fs::read_to_string(b.join("Pasted text.txt")).unwrap(),
        "from a browser"
    );
}

#[gpui_kit::test]
fn paste_as_file_ignores_files_that_oryn_copied(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, CopyItems);
    send(cx, window, crate::actions::SwitchPane);
    clip_image(cx, ImageFormat::Png, encoded(image::ImageFormat::Png, 2, 2));
    run_command(cx, window, "Paste as File");
    settle(cx, &ws, 1);
    assert_eq!(size_of(&b.join("Pasted image.png")), (2, 2));
    assert!(!b.join("notes.txt").exists());
    ready_to_rename_in(cx, &ws, 1, "Pasted image.png");
}

fn ready_to_rename_in(cx: &mut TestAppContext, ws: &Entity<Workspace>, side: usize, name: &str) {
    assert_eq!(dialog_kind_of(cx, ws), Some("rename"));
    let current = cx.update(|cx| {
        let pane = ws.read(cx).pane_at(side).read(cx);
        pane.row_at_cursor().unwrap().name.to_string()
    });
    assert_eq!(current, name);
}

#[gpui_kit::test]
fn paste_as_file_with_text_after_an_oryn_copy_pastes_the_path_text(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, CopyItems);
    send(cx, window, PasteAsFile);
    settle(cx, &ws, 0);
    assert_eq!(
        std::fs::read_to_string(a.join("Pasted text.txt")).unwrap(),
        a.join("notes.txt").to_string_lossy()
    );
}

#[gpui_kit::test]
fn an_empty_clipboard_keeps_the_old_message(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, PasteItems);
    assert_eq!(
        pane_notice(cx, &ws).as_deref(),
        Some("Cut or copy something first.")
    );
    clip_text(cx, "");
    send(cx, window, PasteItems);
    assert_eq!(
        pane_notice(cx, &ws).as_deref(),
        Some("Cut or copy something first.")
    );
    send(cx, window, PasteAsFile);
    assert_eq!(
        pane_notice(cx, &ws).as_deref(),
        Some("Copy some text or an image first.")
    );
    assert_eq!(std::fs::read_dir(&a).unwrap().count(), 1);
}

#[gpui_kit::test]
fn pasting_inside_an_archive_is_refused(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    make_zip(&a.join("bundle.zip"));
    let (window, ws) = open(cx, &a, &b);
    double_click(cx, window, "row-bundle.zip");
    clip_text(cx, "text");
    send(cx, window, PasteItems);
    assert_eq!(pane_notice(cx, &ws).as_deref(), Some(ARCHIVE_REFUSED));
    send(cx, window, PasteAsFile);
    assert_eq!(pane_notice(cx, &ws).as_deref(), Some(ARCHIVE_REFUSED));
    assert_eq!(dialog_kind_of(cx, &ws), None);
}

#[gpui_kit::test]
fn a_folder_that_vanished_reports_the_error(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    clip_text(cx, "text");
    std::fs::remove_dir_all(&a).unwrap();
    send(cx, window, PasteAsFile);
    let notice = pane_notice(cx, &ws).unwrap();
    assert!(notice.starts_with("Could not paste: "), "{notice}");
    assert_eq!(dialog_kind_of(cx, &ws), None);
}

#[gpui_kit::test]
fn the_menus_offer_paste_as_file_only_when_there_is_something_to_paste(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, OpenContextMenu);
    assert!(!cx.update(|cx| ws.read(cx).menu_has("Paste as File")));
    send(cx, window, CancelPrompt);

    clip_text(cx, "hi");
    send(cx, window, OpenContextMenu);
    assert!(cx.update(|cx| ws.read(cx).menu_has("Paste as File")));
    click(cx, window, "menu-Paste as File");
    settle(cx, &ws, 0);
    assert_eq!(
        std::fs::read_to_string(a.join("Pasted text.txt")).unwrap(),
        "hi"
    );
    send(cx, window, CancelPrompt);

    let row = bounds_of(cx, window, "row-notes.txt");
    let at = point(row.center().x, row.bottom() + px(200.0));
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    v.run_until_parked();
    assert!(cx.update(|cx| ws.read(cx).menu_has("Paste as File")));
    assert!(cx.update(|cx| ws.read(cx).menu_has("Paste")));
}
