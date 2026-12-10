use std::fs;

use oryn_core::services::archive_format::{Codec, Format, Level, Packing};
use oryn_core::services::fs_archive::test_archives::{Item, seven_z, tar_as};

use super::*;

fn packing(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
) -> (Packing, Option<usize>) {
    cx.update_window(window, |_, w, cx| ws.read(cx).packing_for_test(w))
        .unwrap()
        .expect("the Compress As dialog is open")
}

fn keys(cx: &mut TestAppContext, window: AnyWindowHandle, keystrokes: &str) {
    VisualTestContext::from_window(window, cx).simulate_keystrokes(keystrokes);
    cx.run_until_parked();
}

fn docs(a: &Path) {
    fs::create_dir_all(a.join("docs/inner")).unwrap();
    fs::write(a.join("docs/plan.txt"), "the plan").unwrap();
    fs::write(a.join("docs/inner/deep.txt"), "deep").unwrap();
}

fn starts_with(path: &Path, magic: &[u8]) -> bool {
    fs::read(path).unwrap().starts_with(magic)
}

#[gpui_kit::test]
fn compress_as_makes_each_format_at_the_picked_level(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    docs(&a);
    let (window, ws) = open(cx, &a, &b);
    let made = [
        ("pack-zip", "docs.zip", &b"PK"[..]),
        ("pack-tar-gz", "docs.tar.gz", &[0x1f, 0x8b][..]),
        (
            "pack-tar-xz",
            "docs.tar.xz",
            &[0xfd, b'7', b'z', b'X', b'Z'][..],
        ),
        (
            "pack-tar-zst",
            "docs.tar.zst",
            &[0x28, 0xb5, 0x2f, 0xfd][..],
        ),
    ];
    for (choice, name, magic) in made {
        cursor_to(cx, &ws, "docs");
        send(cx, window, crate::actions::CompressAs);
        assert_eq!(dialog_kind_of(cx, &ws), Some("compress"));
        assert_eq!(packing(cx, window, &ws).0, Packing::default());
        click(cx, window, choice);
        click(cx, window, "pack-best");
        frame(cx, window);
        assert!(
            VisualTestContext::from_window(window, cx)
                .debug_bounds("pack-hint")
                .is_some()
        );
        assert_eq!(packing(cx, window, &ws).0.level, Level::Best);
        click(cx, window, "dialog-Compress");
        cx.run_until_parked();

        assert_eq!(dialog_kind_of(cx, &ws), None);
        let archive = a.join(name);
        assert!(starts_with(&archive, magic), "{name}");
        let out = a.join("out");
        oryn_core::services::fs_archive::extract_archive(&archive, &out).unwrap();
        assert_eq!(
            fs::read_to_string(out.join("docs/plan.txt")).unwrap(),
            "the plan"
        );
        fs::remove_dir_all(out).unwrap();
    }
}

#[gpui_kit::test]
fn the_format_and_level_are_picked_with_the_arrow_keys(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    docs(&a);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "docs");
    send(cx, window, crate::actions::CompressAs);
    assert_eq!(packing(cx, window, &ws).1, None);

    keys(cx, window, "tab");
    assert_eq!(packing(cx, window, &ws).1, Some(0));
    keys(cx, window, "left right right right right");
    assert_eq!(
        packing(cx, window, &ws),
        (
            Packing {
                format: Format::TarZst,
                level: Level::Normal
            },
            Some(3)
        )
    );
    keys(cx, window, "left");
    assert_eq!(packing(cx, window, &ws).0.format, Format::TarXz);
    keys(cx, window, "tab");
    assert_eq!(packing(cx, window, &ws).1, Some(5));
    keys(cx, window, "left left right");
    assert_eq!(
        packing(cx, window, &ws),
        (
            Packing {
                format: Format::TarXz,
                level: Level::Normal
            },
            Some(5)
        )
    );
    keys(cx, window, "right right");
    assert_eq!(packing(cx, window, &ws).0.level, Level::Best);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    assert!(starts_with(
        &a.join("docs.tar.xz"),
        &[0xfd, b'7', b'z', b'X', b'Z']
    ));
}

#[gpui_kit::test]
fn compress_as_cancelled_or_without_a_selection_makes_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::CompressAs);
    click(cx, window, "pack-tar-gz");
    send(cx, window, crate::actions::CancelPrompt);
    cx.run_until_parked();
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(
        cx.update_window(window, |_, w, cx| ws.read(cx).packing_for_test(w))
            .unwrap(),
        None
    );
    assert!(!a.join("notes.tar.gz").exists());

    send(cx, window, crate::actions::ExtractHere);
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Select a .zip, .7z, .tar, .tar.gz, .tar.bz2, .tar.xz or .tar.zst archive first.")
    );

    let seven = a.join("pack.7z");
    seven_z(&seven, &[Item::File("top.txt", b"top")]);
    cx.update(|cx| {
        let pane = ws.read(cx).pane_at(0);
        pane.update(cx, |p, cx| p.navigate(seven.clone(), cx));
    });
    cx.run_until_parked();
    cursor_to(cx, &ws, "top.txt");
    send(cx, window, crate::actions::CompressAs);
    assert_eq!(dialog_kind_of(cx, &ws), None);

    let (_tmp2, empty, other) = dirs();
    fs::remove_file(empty.join("notes.txt")).unwrap();
    let (window, ws) = open(cx, &empty, &other);
    send(cx, window, crate::actions::CompressAs);
    assert_eq!(dialog_kind_of(cx, &ws), None);
}

#[gpui_kit::test]
fn seven_z_and_each_tar_kind_open_like_folders_and_extract(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let items = [
        Item::Dir("docs/"),
        Item::File("docs/plan.txt", b"the plan"),
        Item::File("top.txt", b"top"),
    ];
    seven_z(&a.join("pack.7z"), &items);
    tar_as(&a.join("pack.tar.bz2"), Codec::Bzip2, &items);
    tar_as(&a.join("pack.tar.xz"), Codec::Xz, &items);
    tar_as(&a.join("pack.tar.zst"), Codec::Zstd, &items);
    let (window, ws) = open(cx, &a, &b);
    let rows: [(&'static str, &str); 4] = [
        ("row-pack.7z", "pack.7z"),
        ("row-pack.tar.bz2", "pack.tar.bz2"),
        ("row-pack.tar.xz", "pack.tar.xz"),
        ("row-pack.tar.zst", "pack.tar.zst"),
    ];
    for (row, name) in rows {
        double_click(cx, window, row);
        cx.run_until_parked();
        assert_eq!(pane_path(cx, &ws, 0), a.join(name));
        assert_eq!(row_names(cx, &ws), ["docs", "top.txt"], "{name}");
        double_click(cx, window, "row-docs");
        cx.run_until_parked();
        assert_eq!(row_names(cx, &ws), ["plan.txt"], "{name}");
        send(cx, window, crate::actions::GoBack);
        send(cx, window, crate::actions::GoBack);
        cx.run_until_parked();
        assert_eq!(pane_path(cx, &ws, 0), a);

        cursor_to(cx, &ws, name);
        send(cx, window, crate::actions::ExtractHere);
        cx.run_until_parked();
        assert_eq!(failed_lines(cx, &ws), None, "{name}");
        let out = a.join("pack");
        assert_eq!(
            fs::read_to_string(out.join("docs/plan.txt")).unwrap(),
            "the plan"
        );
        assert_eq!(fs::read_to_string(out.join("top.txt")).unwrap(), "top");
        fs::remove_dir_all(out).unwrap();
    }
}

#[gpui_kit::test]
fn a_malicious_7z_or_tar_xz_writes_nothing_outside_and_names_the_bad_items(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let items = [
        Item::File("../escape.txt", b"x"),
        Item::File("kept.txt", b"k"),
    ];
    seven_z(&a.join("evil.7z"), &items);
    tar_as(&a.join("evil.tar.xz"), Codec::Xz, &items);
    let (window, ws) = open(cx, &a, &b);
    for name in ["evil.7z", "evil.tar.xz"] {
        cursor_to(cx, &ws, name);
        send(cx, window, crate::actions::ExtractHere);
        cx.run_until_parked();
        let failed = failed_lines(cx, &ws)
            .expect("the bad item is named")
            .join("\n");
        assert!(
            failed.contains("../escape.txt (a name this disk cannot store)"),
            "{failed}"
        );
        assert!(!a.join("escape.txt").exists());
        assert!(!a.parent().unwrap().join("escape.txt").exists());
        assert_eq!(fs::read_to_string(a.join("evil/kept.txt")).unwrap(), "k");
        fs::remove_dir_all(a.join("evil")).unwrap();
        send(cx, window, crate::actions::CancelPrompt);
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_tar_zst_bomb_stops_and_leaves_no_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let zeros = a.join("zeros.bin");
    let file = fs::File::create(&zeros).unwrap();
    file.set_len(300 * 1024 * 1024).unwrap();
    drop(file);
    let packing = Packing {
        format: Format::TarZst,
        level: Level::Fast,
    };
    oryn_core::services::fs_archive::compress_as(
        std::slice::from_ref(&zeros),
        &a.join("bomb.tar.zst"),
        packing,
        &|| false,
    )
    .unwrap();
    fs::remove_file(zeros).unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "bomb.tar.zst");
    send(cx, window, crate::actions::ExtractHere);
    cx.run_until_parked();
    let failed = failed_lines(cx, &ws)
        .expect("the bomb is refused")
        .join("\n");
    assert!(
        failed.contains("Stopped: the archive unpacks to more than"),
        "{failed}"
    );
    assert!(!a.join("bomb").exists());
}
