use oryn_core::picture_batch::samples::{bomb, exif_of, has_location_or_camera, photo};

use super::*;

fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn size_of(path: &Path) -> (u32, u32) {
    image::image_dimensions(path).unwrap()
}

fn ask(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>, name: &str) {
    cursor_to(cx, ws, name);
    run_command(cx, window, "Resize and Convert Pictures");
    assert_eq!(dialog_kind_of(cx, ws), Some("pictures"));
}

fn convert(cx: &mut TestAppContext, window: AnyWindowHandle) {
    click(cx, window, "dialog-Convert");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_picture_is_resized_into_the_other_pane_and_the_original_stays(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let original = photo(400, 200, 1);
    std::fs::write(a.join("photo.jpg"), &original).unwrap();
    let (window, ws) = open(cx, &a, &b);
    ask(cx, window, &ws, "photo.jpg");
    assert_eq!(
        cx.update(|cx| ws.read(cx).dialog_subtitle()),
        "1 picture. Type the largest width and height, like 1920 or 1920x1080, or leave it empty to keep the size. Smaller pictures are never enlarged."
    );
    type_into_dialog(cx, window, &ws, "100");
    convert(cx, window);

    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(notice_of(cx, &ws, 0).as_deref(), Some("Made 1 picture."));
    assert_eq!(listing(&b), ["photo.jpg"]);
    assert_eq!(size_of(&b.join("photo.jpg")), (100, 50));
    assert_eq!(std::fs::read(a.join("photo.jpg")).unwrap(), original);

    ask(cx, window, &ws, "photo.jpg");
    convert(cx, window);
    assert_eq!(dialog_kind_of(cx, &ws), Some("picture-clash"));
    assert_eq!(
        cx.update(|cx| ws.read(cx).dialog_subtitle()),
        "photo.jpg is already there."
    );
    click(cx, window, "dialog-Keep Both");
    cx.run_until_parked();
    assert_eq!(listing(&b), ["photo (2).jpg", "photo.jpg"]);
}

#[gpui_kit::test]
fn nothing_selected_or_inside_an_archive_is_refused(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    make_zip(&a.join("bundle.zip"));
    let (window, ws) = open(cx, &b, &a);
    send(cx, window, crate::actions::ConvertPictures);
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Select a file or folder first.")
    );
    std::fs::write(b.join("photo.jpg"), photo(8, 8, 1)).unwrap();
    send(cx, window, crate::actions::SwitchPane);
    double_click(cx, window, "row-bundle.zip");
    cursor_in(cx, &ws, 1, "top.txt");
    send(cx, window, crate::actions::ConvertPictures);
    assert!(
        notice_of(cx, &ws, 1)
            .unwrap()
            .starts_with("This is inside an archive")
    );

    send(cx, window, crate::actions::SwitchPane);
    send(cx, window, crate::actions::RefreshPanes);
    cx.run_until_parked();
    ask(cx, window, &ws, "photo.jpg");
    assert!(!on_screen(cx, window, "picture-other"));
    click(cx, window, "picture-format-png");
    convert(cx, window);
    assert_eq!(listing(&b), ["photo.jpg", "photo.png"]);
}

#[gpui_kit::test]
fn each_format_is_written_with_its_own_extension(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("photo.jpg"), photo(40, 30, 1)).unwrap();
    let (window, ws) = open(cx, &a, &b);
    for (chip, name, format) in [
        ("picture-format-png", "photo.png", image::ImageFormat::Png),
        (
            "picture-format-webp",
            "photo.webp",
            image::ImageFormat::WebP,
        ),
        ("picture-format-jpeg", "photo.jpg", image::ImageFormat::Jpeg),
    ] {
        ask(cx, window, &ws, "photo.jpg");
        click(cx, window, chip);
        click(cx, window, "picture-quality-60");
        click(cx, window, "picture-size-1280");
        assert_eq!(dialog_text(cx, &ws), "1280");
        convert(cx, window);
        let made = b.join(name);
        let bytes = std::fs::read(&made).unwrap();
        assert_eq!(image::guess_format(&bytes).unwrap(), format, "{name}");
        assert_eq!(size_of(&made), (40, 30), "{name}");
    }
    assert_eq!(listing(&b), ["photo.jpg", "photo.png", "photo.webp"]);
}

#[gpui_kit::test]
fn location_and_camera_data_are_removed_unless_kept(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let original = photo(60, 40, 6);
    std::fs::write(a.join("trip.jpg"), &original).unwrap();
    let (window, ws) = open(cx, &a, &b);
    ask(cx, window, &ws, "trip.jpg");
    click(cx, window, "picture-format-webp");
    convert(cx, window);
    let clean = std::fs::read(b.join("trip.webp")).unwrap();
    assert!(!has_location_or_camera(&clean));
    assert_eq!(exif_of(&clean), None);
    assert_eq!(size_of(&b.join("trip.webp")), (40, 60));
    assert!(has_location_or_camera(
        &std::fs::read(a.join("trip.jpg")).unwrap()
    ));

    ask(cx, window, &ws, "trip.jpg");
    click(cx, window, "picture-strip");
    click(cx, window, "picture-format-png");
    convert(cx, window);
    assert!(has_location_or_camera(
        &std::fs::read(b.join("trip.png")).unwrap()
    ));
}

#[gpui_kit::test]
fn next_to_the_originals_asks_before_it_writes_over_them(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let original = photo(300, 300, 1);
    std::fs::write(a.join("photo.jpg"), &original).unwrap();
    let (window, ws) = open(cx, &a, &b);
    ask(cx, window, &ws, "photo.jpg");
    click(cx, window, "picture-beside");
    type_into_dialog(cx, window, &ws, "50");
    convert(cx, window);
    assert_eq!(dialog_kind_of(cx, &ws), Some("picture-clash"));
    assert_eq!(
        cx.update(|cx| ws.read(cx).dialog_subtitle()),
        "photo.jpg is already there. Replace writes over the originals."
    );
    click(cx, window, "dialog-Keep Both");
    cx.run_until_parked();
    assert_eq!(listing(&a), ["notes.txt", "photo (2).jpg", "photo.jpg"]);
    assert_eq!(std::fs::read(a.join("photo.jpg")).unwrap(), original);
    assert_eq!(size_of(&a.join("photo (2).jpg")), (50, 50));

    ask(cx, window, &ws, "photo.jpg");
    click(cx, window, "picture-beside");
    convert(cx, window);
    click(cx, window, "dialog-Skip");
    cx.run_until_parked();
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Made 0 pictures. Skipped 1 picture already there.")
    );
    assert_eq!(std::fs::read(a.join("photo.jpg")).unwrap(), original);

    ask(cx, window, &ws, "photo.jpg");
    click(cx, window, "picture-beside");
    type_into_dialog(cx, window, &ws, "20x10");
    convert(cx, window);
    click(cx, window, "dialog-Replace");
    cx.run_until_parked();
    assert_eq!(size_of(&a.join("photo.jpg")), (10, 10));
    assert_eq!(listing(&a), ["notes.txt", "photo (2).jpg", "photo.jpg"]);
}

#[gpui_kit::test]
fn a_bomb_picture_is_refused_and_the_rest_are_made(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("bomb.png"), bomb(100_000, 100_000)).unwrap();
    std::fs::write(a.join("good.jpg"), photo(20, 20, 1)).unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "bomb.png");
    send(cx, window, crate::actions::MarkAll);
    send(cx, window, crate::actions::ConvertPictures);
    assert!(
        cx.update(|cx| ws.read(cx).dialog_subtitle())
            .starts_with("2 pictures.")
    );
    convert(cx, window);

    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Made 1 picture. 1 failed.")
    );
    let failed = cx
        .update(|cx| ws.read(cx).failed_lines_for_test())
        .unwrap()
        .join("\n");
    assert!(failed.contains("bomb.png"), "{failed}");
    assert!(failed.contains("too big to open safely"), "{failed}");
    assert_eq!(listing(&b), ["good.jpg"]);
}

#[gpui_kit::test]
fn cancel_keeps_nothing_half_written(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("photo.jpg"), photo(64, 64, 1)).unwrap();
    let (window, ws) = open(cx, &a, &b);
    ask(cx, window, &ws, "photo.jpg");
    let release = crate::workspace::hold_next_job();
    click(cx, window, "dialog-Convert");
    click(cx, window, "job-cancel");
    release.send(()).unwrap();
    cx.run_until_parked();

    assert!(listing(&b).is_empty());
    assert_eq!(
        notice_of(cx, &ws, 1).as_deref(),
        Some("Cancelled after 0 pictures. Nothing half-written was kept.")
    );
}

#[gpui_kit::test]
fn the_dialog_checks_the_size_and_needs_pictures(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("photo.jpg"), photo(8, 8, 1)).unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::ConvertPictures);
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Select PNG, JPEG, WebP, GIF or BMP pictures first.")
    );

    ask(cx, window, &ws, "photo.jpg");
    type_into_dialog(cx, window, &ws, "big");
    convert(cx, window);
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("Type the largest size like 1920 or 1920x1080, or leave it empty.")
    );
    click(cx, window, "picture-size-keep-size");
    assert_eq!(dialog_text(cx, &ws), "");
    assert_eq!(dialog_error(cx, &ws), None);
    click(cx, window, "picture-format-same");
    click(cx, window, "picture-other");
    convert(cx, window);
    assert_eq!(listing(&b), ["photo.jpg"]);
}

#[gpui_kit::test]
fn the_context_menu_offers_it_on_a_picture(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("photo.jpg"), photo(8, 8, 1)).unwrap();
    let (window, ws) = open(cx, &a, &b);
    let labels = |cx: &mut TestAppContext| -> Vec<String> {
        send(cx, window, crate::actions::OpenContextMenu);
        let labels = cx
            .update(|cx| ws.read(cx).menu_item_keys(cx))
            .into_iter()
            .map(|(label, _)| label)
            .collect();
        send(cx, window, crate::actions::CancelPrompt);
        labels
    };
    cursor_to(cx, &ws, "photo.jpg");
    assert!(labels(cx).contains(&"Resize and Convert Pictures\u{2026}".to_string()));
    cursor_to(cx, &ws, "notes.txt");
    assert!(!labels(cx).contains(&"Resize and Convert Pictures\u{2026}".to_string()));
}
