use super::*;
use gpui_kit::{ClipboardItem, Image, ImageFormat};

fn clipboard_text(cx: &mut TestAppContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|c| c.text())
}

fn picture(path: &Path, width: u32, height: u32) {
    image::RgbImage::new(width, height).save(path).unwrap();
}

fn mark_all(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>, n: &[&str]) {
    for name in n {
        cursor_to(cx, ws, name);
        send(cx, window, crate::actions::ToggleMark);
    }
}

#[gpui_kit::test]
fn a_text_file_lands_on_the_clipboard_as_text(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("poem.txt"), "one\r\ntwo\r\nthree\r\n").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "poem.txt");
    run_command(cx, window, "Copy Contents");
    assert_eq!(
        clipboard_text(cx).as_deref(),
        Some("one\r\ntwo\r\nthree\r\n")
    );
    assert_eq!(pane_notice(cx, &ws).as_deref(), Some("Copied 3 lines"));
    cursor_to(cx, &ws, "notes.txt");
    run_command(cx, window, "Copy Contents");
    assert_eq!(clipboard_text(cx).as_deref(), Some("hello"));
    assert_eq!(pane_notice(cx, &ws).as_deref(), Some("Copied 1 line"));
}

#[gpui_kit::test]
fn every_image_format_lands_on_the_clipboard_with_its_size(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let formats = [
        ("pic.png", ImageFormat::Png),
        ("pic.jpg", ImageFormat::Jpeg),
        ("pic.gif", ImageFormat::Gif),
        ("pic.webp", ImageFormat::Webp),
        ("pic.bmp", ImageFormat::Bmp),
    ];
    for (name, _) in formats {
        picture(&a.join(name), 4, 3);
    }
    let (window, ws) = open(cx, &a, &b);
    for (name, format) in formats {
        cursor_to(cx, &ws, name);
        run_command(cx, window, "Copy Contents");
        let bytes = std::fs::read(a.join(name)).unwrap();
        assert_eq!(
            cx.read_from_clipboard(),
            Some(ClipboardItem::new_image(&Image::from_bytes(
                format,
                bytes.clone()
            ))),
            "{name}"
        );
        let decoded = ::image::load_from_memory(&bytes).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (4, 3), "{name}");
        assert_eq!(
            pane_notice(cx, &ws).as_deref(),
            Some("Copied image 4\u{d7}3"),
            "{name}"
        );
    }
}

#[gpui_kit::test]
fn a_broken_image_is_reported_and_the_clipboard_is_kept(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("broken.png"), "not a picture").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    cursor_to(cx, &ws, "broken.png");
    run_command(cx, window, "Copy Contents");
    assert!(
        pane_notice(cx, &ws)
            .unwrap()
            .starts_with("Could not read the image")
    );
    assert_eq!(clipboard_text(cx).as_deref(), Some("before"));
}

#[gpui_kit::test]
fn a_binary_file_and_a_folder_are_refused(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("blob.bin"), [0u8, 159, 146, 150, 0]).unwrap();
    std::fs::create_dir(a.join("sub")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    cursor_to(cx, &ws, "blob.bin");
    run_command(cx, window, "Copy Contents");
    assert_eq!(
        pane_notice(cx, &ws).as_deref(),
        Some("\u{201c}blob.bin\u{201d} is not text or an image.")
    );
    assert_eq!(clipboard_text(cx).as_deref(), Some("before"));
    cursor_to(cx, &ws, "sub");
    run_command(cx, window, "Copy Contents");
    assert_eq!(
        pane_notice(cx, &ws).as_deref(),
        Some("Copy Contents works on files, not folders.")
    );
    assert_eq!(clipboard_text(cx).as_deref(), Some("before"));
}

#[gpui_kit::test]
fn two_text_files_are_joined_under_headers(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("one.txt"), "first\n").unwrap();
    std::fs::write(a.join("two.rs"), "second\n").unwrap();
    let (window, ws) = open(cx, &a, &b);
    mark_all(cx, window, &ws, &["one.txt", "two.rs"]);
    run_command(cx, window, "Copy Contents");
    assert_eq!(
        clipboard_text(cx).as_deref(),
        Some("==> one.txt <==\nfirst\n\n==> two.rs <==\nsecond\n")
    );
    assert_eq!(pane_notice(cx, &ws).as_deref(), Some("Copied 5 lines"));
}

#[gpui_kit::test]
fn nothing_under_the_cursor_is_refused(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::remove_file(a.join("notes.txt")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, "Copy Contents");
    assert_eq!(
        pane_notice(cx, &ws).as_deref(),
        Some("Select a file first.")
    );
}

#[gpui_kit::test]
fn inside_an_archive_it_is_refused(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    make_zip(&a.join("bundle.zip"));
    let (window, ws) = open(cx, &a, &b);
    double_click(cx, window, "row-bundle.zip");
    cursor_to(cx, &ws, "top.txt");
    run_command(cx, window, "Copy Contents");
    assert_eq!(
        pane_notice(cx, &ws).as_deref(),
        Some("Copy Contents works on files in local folders.")
    );
    assert_eq!(clipboard_text(cx), None);
}

#[gpui_kit::test]
fn the_context_menu_offers_copy_contents_on_files_only(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir(a.join("sub")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::OpenContextMenu);
    assert!(cx.update(|cx| ws.read(cx).menu_has("Copy Contents")));
    click(cx, window, "menu-Copy Contents");
    assert_eq!(clipboard_text(cx).as_deref(), Some("hello"));
    cursor_to(cx, &ws, "sub");
    send(cx, window, crate::actions::OpenContextMenu);
    assert!(!cx.update(|cx| ws.read(cx).menu_has("Copy Contents")));
}

#[gpui_kit::test]
fn an_svg_file_lands_on_the_clipboard_as_text(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("logo.svg"), "<svg>\n</svg>\n").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "logo.svg");
    run_command(cx, window, "Copy Contents");
    assert_eq!(clipboard_text(cx).as_deref(), Some("<svg>\n</svg>\n"));
    assert_eq!(pane_notice(cx, &ws).as_deref(), Some("Copied 2 lines"));
}
