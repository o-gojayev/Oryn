use super::*;

fn data(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 13 % 251) as u8).collect()
}

fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[gpui_kit::test]
fn a_file_split_into_the_other_pane_joins_back_to_the_same_bytes(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("data.bin"), data(2500)).unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "data.bin");
    send(cx, window, crate::actions::SplitFile);
    assert_eq!(dialog_kind_of(cx, &ws), Some("split"));
    type_into_dialog(cx, window, &ws, "1 KB");
    click(cx, window, "dialog-Split");
    cx.run_until_parked();

    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Split \u{201c}data.bin\u{201d} into 3 parts.")
    );
    assert_eq!(
        listing(&b),
        [
            "data.bin.001",
            "data.bin.002",
            "data.bin.003",
            "data.bin.sha256"
        ]
    );

    send(cx, window, crate::actions::SwitchPane);
    cursor_in(cx, &ws, 1, "data.bin.001");
    send(cx, window, crate::actions::JoinFiles);
    assert_eq!(dialog_kind_of(cx, &ws), Some("join-clash"));
    click(cx, window, "dialog-Keep Both");
    cx.run_until_parked();

    assert_eq!(
        notice_of(cx, &ws, 1).as_deref(),
        Some(
            "Joined 3 parts into \u{201c}data (2).bin\u{201d}. It matches \u{201c}data.bin.sha256\u{201d}."
        )
    );
    assert_eq!(std::fs::read(a.join("data (2).bin")).unwrap(), data(2500));
    assert_eq!(std::fs::read(a.join("data.bin")).unwrap(), data(2500));
}

#[gpui_kit::test]
fn a_missing_middle_part_is_named_and_nothing_is_joined(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    for name in ["data.bin.001", "data.bin.003"] {
        std::fs::write(b.join(name), "part").unwrap();
    }
    let (window, ws) = open(cx, &b, &a);
    cursor_to(cx, &ws, "data.bin.001");
    run_command(cx, window, "Join Files");

    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("\u{201c}data.bin.002\u{201d} is missing, so the parts can't be joined.")
    );
    assert_eq!(listing(&a), ["notes.txt"]);
}

#[gpui_kit::test]
fn the_split_dialog_checks_the_size_and_fills_in_a_preset(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(b.join("notes.txt.002"), "mine").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    run_command(cx, window, "Split File");
    assert_eq!(dialog_text(cx, &ws), "100 MB");

    type_into_dialog(cx, window, &ws, "0");
    click(cx, window, "dialog-Split");
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("A part must be at least 1 byte.")
    );
    type_into_dialog(cx, window, &ws, "1");
    click(cx, window, "dialog-Split");
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("\u{201c}notes.txt.002\u{201d} is already there.")
    );

    click(cx, window, "split-size-fat32");
    assert_eq!(dialog_text(cx, &ws), "FAT32");
    assert_eq!(dialog_error(cx, &ws), None);
    click(cx, window, "dialog-Split");
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(b.join("notes.txt.001")).unwrap(),
        "hello"
    );
    assert_eq!(
        std::fs::read_to_string(b.join("notes.txt.002")).unwrap(),
        "mine"
    );
}

#[gpui_kit::test]
fn split_and_join_need_one_file_outside_an_archive(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir(a.join("folder")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "folder");
    send(cx, window, crate::actions::SplitFile);
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Select one file to split.")
    );
    send(cx, window, crate::actions::JoinFiles);
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some(oryn_core::split_join::FIRST_PART)
    );
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::JoinFiles);
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some(oryn_core::split_join::FIRST_PART)
    );

    let zip = b.join("bundle.zip");
    make_zip(&zip);
    let (window, ws) = open(cx, &zip, &a);
    cursor_to(cx, &ws, "top.txt");
    send(cx, window, crate::actions::SplitFile);
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("This is inside an archive, so it can't be changed. Extract it first.")
    );
}

#[gpui_kit::test]
fn parts_stay_beside_the_file_when_the_other_pane_is_an_archive(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let zip = b.join("bundle.zip");
    make_zip(&zip);
    let (window, ws) = open(cx, &a, &zip);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::SplitFile);
    click(cx, window, "split-size-10-mb");
    click(cx, window, "dialog-Split");
    cx.run_until_parked();

    assert_eq!(
        listing(&a),
        ["notes.txt", "notes.txt.001", "notes.txt.sha256"]
    );
    assert_eq!(listing(&b), ["bundle.zip"]);
}

#[gpui_kit::test]
fn the_context_menu_splits_a_file_and_joins_a_first_part(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(b.join("old.txt.001"), "old").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::OpenContextMenu);
    assert!(!cx.update(|cx| ws.read(cx).menu_has("Join Files")));
    click(cx, window, "menu-Split File\u{2026}");
    assert_eq!(dialog_kind_of(cx, &ws), Some("split"));
    click(cx, window, "dialog-Cancel");

    let (window, ws) = open(cx, &b, &a);
    cursor_to(cx, &ws, "old.txt.001");
    send(cx, window, crate::actions::OpenContextMenu);
    click(cx, window, "menu-Join Files");
    cx.run_until_parked();
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some(
            "Joined 1 part into \u{201c}old.txt\u{201d}. There was no checksum to check it against, so a missing last part can't be noticed."
        )
    );
    assert_eq!(std::fs::read_to_string(a.join("old.txt")).unwrap(), "old");
}

#[gpui_kit::test]
fn cancel_leaves_no_parts_behind(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::SplitFile);
    type_into_dialog(cx, window, &ws, "2");
    let release = crate::workspace::hold_next_job();
    click(cx, window, "dialog-Split");
    click(cx, window, "job-cancel");
    release.send(()).unwrap();
    cx.run_until_parked();

    assert!(listing(&b).is_empty());
    assert_eq!(
        notice_of(cx, &ws, 1).as_deref(),
        Some("Cancelled. Nothing was kept.")
    );
}

#[gpui_kit::test]
fn joining_onto_a_file_that_is_there_asks_first(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(b.join("notes.txt.001"), "new").unwrap();
    let (window, ws) = open(cx, &b, &a);
    cursor_to(cx, &ws, "notes.txt.001");
    send(cx, window, crate::actions::JoinFiles);
    assert_eq!(dialog_kind_of(cx, &ws), Some("join-clash"));
    assert!(
        cx.update(|cx| ws.read(cx).dialog_subtitle())
            .starts_with("\u{201c}notes.txt\u{201d} is already in ")
    );
    click(cx, window, "dialog-Cancel");
    cx.run_until_parked();
    assert_eq!(listing(&a), ["notes.txt"]);
    assert_eq!(
        std::fs::read_to_string(a.join("notes.txt")).unwrap(),
        "hello"
    );

    send(cx, window, crate::actions::JoinFiles);
    click(cx, window, "dialog-Replace");
    cx.run_until_parked();
    assert_eq!(listing(&a), ["notes.txt"]);
    assert_eq!(std::fs::read_to_string(a.join("notes.txt")).unwrap(), "new");
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some(
            "Joined 1 part into \u{201c}notes.txt\u{201d}. There was no checksum to check it against, so a missing last part can't be noticed."
        )
    );
}
