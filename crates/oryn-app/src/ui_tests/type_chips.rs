use super::*;

pub(crate) fn show_type_row() {
    std::fs::write(
        super::data_dir().join("settings.json"),
        r#"{"typeChips": true}"#,
    )
    .unwrap();
}

pub(crate) fn mixed() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    for (name, bytes) in [
        ("cat.png", 300),
        ("dog.jpg", 100),
        ("clip.mp4", 50),
        ("song.mp3", 40),
        ("paper.pdf", 30),
        ("bundle.zip", 20),
        ("main.rs", 10),
        ("data.xyz", 5),
    ] {
        std::fs::write(a.join(name), vec![0u8; bytes]).unwrap();
    }
    std::fs::create_dir_all(a.join("sub")).unwrap();
    std::fs::write(a.join("sub").join("deep.gif"), vec![0u8; 7]).unwrap();
    (tmp, a, b)
}

pub(crate) fn sorted(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> {
    let mut all = row_names(cx, ws);
    all.sort();
    all
}

pub(crate) fn status(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String {
    cx.update(|cx| ws.read(cx).status_text(cx))
}

pub(crate) fn filter(cx: &mut TestAppContext, ws: &Entity<Workspace>, text: &str) {
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.set_filter(text, cx))
    });
}

pub(crate) const EVERYTHING: [&str; 10] = [
    "bundle.zip",
    "cat.png",
    "clip.mp4",
    "data.xyz",
    "dog.jpg",
    "main.rs",
    "notes.txt",
    "paper.pdf",
    "song.mp3",
    "sub",
];

#[gpui_kit::test]
fn images_shows_only_images_and_all_brings_everything_back(cx: &mut TestAppContext) {
    let _serial = serial();
    show_type_row();
    let (_tmp, a, b) = mixed();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    assert_eq!(sorted(cx, &ws), EVERYTHING);
    click(cx, window, "chip-images");
    assert_eq!(sorted(cx, &ws), ["cat.png", "dog.jpg"]);
    assert_eq!(status(cx, &ws), "2 of 10 items \u{2014} 400 B");
    click(cx, window, "chip-videos");
    assert_eq!(sorted(cx, &ws), ["cat.png", "clip.mp4", "dog.jpg"]);
    assert_eq!(status(cx, &ws), "3 of 10 items \u{2014} 450 B");
    click(cx, window, "chip-all");
    assert_eq!(sorted(cx, &ws), EVERYTHING);
    assert!(status(cx, &ws).starts_with("10 items"));
}

#[gpui_kit::test]
fn clicking_a_chip_again_turns_it_off(cx: &mut TestAppContext) {
    let _serial = serial();
    show_type_row();
    let (_tmp, a, b) = mixed();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    click(cx, window, "chip-audio");
    assert_eq!(sorted(cx, &ws), ["song.mp3"]);
    click(cx, window, "chip-audio");
    assert_eq!(sorted(cx, &ws), EVERYTHING);
}

#[gpui_kit::test]
fn every_chip_picks_its_own_kind_of_item(cx: &mut TestAppContext) {
    let _serial = serial();
    show_type_row();
    let (_tmp, a, b) = mixed();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    for (chip, expected) in [
        ("chip-folders", vec!["sub"]),
        ("chip-documents", vec!["notes.txt", "paper.pdf"]),
        ("chip-archives", vec!["bundle.zip"]),
        ("chip-code", vec!["main.rs"]),
    ] {
        click(cx, window, chip);
        assert_eq!(sorted(cx, &ws), expected);
        click(cx, window, chip);
    }
}

#[gpui_kit::test]
fn the_text_filter_narrows_inside_the_chip(cx: &mut TestAppContext) {
    let _serial = serial();
    show_type_row();
    let (_tmp, a, b) = mixed();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    click(cx, window, "chip-images");
    filter(cx, &ws, "dog");
    assert_eq!(sorted(cx, &ws), ["dog.jpg"]);
    assert_eq!(status(cx, &ws), "1 of 10 items \u{2014} 100 B");
    filter(cx, &ws, "song");
    assert!(sorted(cx, &ws).is_empty());
    filter(cx, &ws, "");
    assert_eq!(sorted(cx, &ws), ["cat.png", "dog.jpg"]);
}

#[gpui_kit::test]
fn sorting_by_size_still_applies_inside_the_chip(cx: &mut TestAppContext) {
    let _serial = serial();
    show_type_row();
    let (_tmp, a, b) = mixed();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    click(cx, window, "chip-images");
    click(cx, window, "sort-size");
    assert_eq!(row_names(cx, &ws), ["dog.jpg", "cat.png"]);
    click(cx, window, "sort-size");
    assert_eq!(row_names(cx, &ws), ["cat.png", "dog.jpg"]);
}

#[gpui_kit::test]
fn chips_work_in_flat_view_and_stay_on_when_navigating(cx: &mut TestAppContext) {
    let _serial = serial();
    show_type_row();
    let (_tmp, a, b) = mixed();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    click(cx, window, "chip-images");
    run_command(cx, window, "Flat View");
    cx.run_until_parked();
    let nested = PathBuf::from("sub")
        .join("deep.gif")
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        sorted(cx, &ws),
        ["cat.png".to_string(), "dog.jpg".into(), nested]
    );
    run_command(cx, window, "Flat View");
    cx.run_until_parked();
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.navigate(a.join("sub"), cx))
    });
    cx.run_until_parked();
    assert_eq!(sorted(cx, &ws), ["deep.gif"]);
}

#[gpui_kit::test]
fn a_chip_with_no_match_says_so(cx: &mut TestAppContext) {
    let _serial = serial();
    show_type_row();
    let (_tmp, a, b) = mixed();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.navigate(a.join("sub"), cx))
    });
    cx.run_until_parked();
    click(cx, window, "chip-videos");
    assert!(sorted(cx, &ws).is_empty());
    frame(cx, window);
}

#[gpui_kit::test]
fn turning_the_setting_off_hides_the_chips_and_keeps_the_type(cx: &mut TestAppContext) {
    let _serial = serial();
    show_type_row();
    let (_tmp, a, b) = mixed();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    click(cx, window, "chip-images");
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-files");
    click(cx, window, "settings-type-chips");
    click(cx, window, "btn-settings-done");
    assert_eq!(sorted(cx, &ws), ["cat.png", "dog.jpg"]);
    let mut v = VisualTestContext::from_window(window, cx);
    assert!(v.debug_bounds("chip-images").is_none());
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-files");
    click(cx, window, "settings-type-chips");
    click(cx, window, "btn-settings-done");
    assert_eq!(sorted(cx, &ws), ["cat.png", "dog.jpg"]);
    click(cx, window, "chip-images");
    assert_eq!(sorted(cx, &ws), EVERYTHING);
}
