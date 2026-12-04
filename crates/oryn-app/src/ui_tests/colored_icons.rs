use super::*;
use crate::icons::{band_text, place_color};
use crate::theme::contrast;
use oryn_core::icons::{BAND_FALLBACK, band_color, icon_key};

fn shown(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    frame(cx, window);
    VisualTestContext::from_window(window, cx)
        .debug_bounds(sel)
        .is_some()
}

fn files(a: &Path) {
    for name in [
        "budget.xlsx",
        "plan.pdf",
        "a.tar.gz",
        "notes",
        ".gitignore",
        "song.flac",
    ] {
        std::fs::write(a.join(name), "x").unwrap();
    }
    std::fs::create_dir(a.join("folder")).unwrap();
}

fn grid(cx: &mut TestAppContext) -> (tempfile::TempDir, AnyWindowHandle, Entity<Workspace>) {
    let (tmp, a, b) = dirs();
    files(&a);
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ViewGrid);
    frame(cx, window);
    (tmp, window, ws)
}

#[gpui_kit::test]
fn home_trash_and_the_user_folders_in_the_sidebar_get_a_coloured_tile(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let _home = HomeGuard::new();
    let home = crate::workspace::home_dir();
    let names = [
        "Desktop",
        "Documents",
        "Downloads",
        "Pictures",
        "Music",
        "Movies",
        "Videos",
        "Projects",
    ];
    oryn_core::favorites::Favorites {
        paths: names.iter().map(|n| home.join(n)).collect(),
    }
    .save_to(&data_dir().join("favorites.json"))
    .unwrap();
    let (window, _ws) = open(cx, &a, &b);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1000.0), px(1400.0)));
    let found = [
        shown(cx, window, "place-icon-home"),
        shown(cx, window, "place-icon-trash"),
        shown(cx, window, "place-icon-desktop"),
        shown(cx, window, "place-icon-documents"),
        shown(cx, window, "place-icon-downloads"),
        shown(cx, window, "place-icon-pictures"),
        shown(cx, window, "place-icon-music"),
        shown(cx, window, "place-icon-movies"),
        shown(cx, window, "place-icon-videos"),
        shown(cx, window, "place-icon-projects"),
    ];
    assert_eq!(found, [true; 10]);
    let tile = bounds_of(cx, window, "place-icon-documents");
    assert_eq!(tile.size.width, px(22.0));
    assert_eq!(tile.size.height, px(22.0));
}

#[gpui_kit::test]
fn drives_in_the_sidebar_get_the_same_coloured_tile_as_places(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let volumes =
        [("Disk", false), ("Stick", true)].map(|(name, removable)| oryn_core::stats::Volume {
            name: name.into(),
            mount: a.join(name),
            total: 100,
            free: 40,
            removable,
            network: false,
        });
    let os = oryn_core::tools::launch::Os::current();
    let tiles = volumes.clone().map(|v| {
        leak(format!(
            "place-icon-{}",
            oryn_core::stats::volume_label(&v, os).to_lowercase()
        ))
    });
    cx.update(|cx| ws.update(cx, |w, cx| w.set_volumes_for_test(volumes.into(), cx)));
    for (tile, row) in [(tiles[0], "drive-0"), (tiles[1], "drive-1")] {
        assert!(shown(cx, window, tile), "{tile}");
        let tile = bounds_of(cx, window, tile);
        let row = bounds_of(cx, window, row);
        assert_eq!(tile.size.width, px(22.0));
        assert!(row.contains(&tile.center()), "{tile:?} outside {row:?}");
    }
}

#[test]
fn the_white_icon_on_every_place_tile_has_a_contrast_of_three_or_more() {
    for icon in [
        "house",
        "trash",
        "monitor",
        "file-text",
        "download",
        "image",
        "music",
        "play",
        "hard-drive",
        "usb",
        "folder",
    ] {
        let ratio = contrast(0xffffff, place_color(icon));
        assert!(ratio >= 3.0, "{icon} {ratio}");
    }
}

const SAMPLES: [&str; 49] = [
    "a.swift",
    "a.go",
    "a.c",
    "a.cpp",
    "a.cs",
    "a.java",
    "a.kt",
    "a.php",
    "a.rb",
    "a.dart",
    "a.vue",
    "a.svelte",
    "a.lua",
    "a.gql",
    "a.sol",
    "a.rs",
    "a.py",
    "a.js",
    "a.ts",
    "a.tsx",
    "a.sh",
    "a.hs",
    "a.md",
    "a.yml",
    "a.json",
    "a.css",
    "a.html",
    "a.toml",
    "a.sql",
    "a.png",
    "a.mp4",
    "a.ttf",
    "a.zip",
    "a.bak",
    "a.pdf",
    "a.xlsx",
    "a.docx",
    "a.pptx",
    "a.txt",
    "a.epub",
    "a.csv",
    "a.zzz",
    "Dockerfile",
    "package.json",
    "vite.config.ts",
    ".gitignore",
    "LICENSE",
    "a.mp3",
    "a.rtf",
];

#[test]
fn the_band_text_reads_on_every_band_colour_with_a_contrast_of_four_and_a_half() {
    let mut keys = std::collections::BTreeSet::new();
    for name in SAMPLES {
        keys.insert(icon_key(name, false));
        let band = band_color(name);
        let ratio = contrast(band_text(band), band);
        assert!(ratio >= 4.5, "{name} {ratio}");
    }
    assert!(contrast(band_text(BAND_FALLBACK), BAND_FALLBACK) >= 4.5);
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons/oryn");
    for entry in std::fs::read_dir(assets).unwrap() {
        let file = entry.unwrap().file_name().into_string().unwrap();
        if let Some(key) = file
            .strip_prefix("file-")
            .and_then(|f| f.strip_suffix(".svg"))
            && key != "folder"
        {
            assert!(keys.contains(key), "no sample for {key}");
        }
    }
}

#[gpui_kit::test]
fn grid_files_show_their_type_letters_and_names_without_an_extension_keep_the_icon(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, window, _ws) = grid(cx);
    for sel in [
        "type-letters-budget.xlsx",
        "type-letters-plan.pdf",
        "type-letters-a.tar.gz",
        "type-letters-a.tar.gz",
    ] {
        assert!(shown(cx, window, sel), "{sel}");
    }
    for sel in [
        "type-letters-notes",
        "type-letters-.gitignore",
        "type-letters-folder",
    ] {
        assert!(!shown(cx, window, sel), "{sel}");
    }
}

#[gpui_kit::test]
fn the_list_rows_do_not_show_type_letters(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    files(&a);
    let (window, _ws) = open(cx, &a, &b);
    assert!(!shown(cx, window, "type-letters-plan.pdf"));
}

#[gpui_kit::test]
fn the_letter_band_stays_inside_its_tile_at_every_zoom_and_interface_scale(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let solo = a.join("solo");
    std::fs::create_dir(&solo).unwrap();
    std::fs::write(solo.join("one.pdf"), "x").unwrap();
    let (window, _ws) = open(cx, &solo, &b);
    send(cx, window, crate::actions::ViewGrid);
    let mut widths = vec![];
    send(cx, window, crate::actions::ZoomOut);
    send(cx, window, crate::actions::ZoomOut);
    for _ in 0..7 {
        let band = bounds_of(cx, window, "type-letters-one.pdf");
        let tile = bounds_of(cx, window, "row-one.pdf");
        assert!(band.left() >= tile.left() && band.right() <= tile.right());
        assert!(band.top() >= tile.top() && band.bottom() <= tile.bottom());
        widths.push(band.size.width);
        send(cx, window, crate::actions::ZoomIn);
    }
    assert!(widths.last() > widths.first());

    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "settings-scale-150");
    click(cx, window, "btn-settings-done");
    let band = bounds_of(cx, window, "type-letters-one.pdf");
    let tile = bounds_of(cx, window, "row-one.pdf");
    assert!(band.left() >= tile.left() && band.right() <= tile.right());
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "settings-scale-100");
}

#[gpui_kit::test]
fn a_picture_with_a_thumbnail_shows_the_picture_and_not_the_letters(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    solid_png(&a.join("pic.png"), 64, 48, [0, 0, 255]);
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ViewGrid);
    for _ in 0..3 {
        frame(cx, window);
        cx.run_until_parked();
    }
    assert_eq!(
        thumb_pixel(cx, &ws, &a.join("pic.png")),
        Some([0, 0, 255, 255])
    );
    assert!(!shown(cx, window, "type-letters-pic.png"));
}

#[gpui_kit::test]
fn grid_folders_are_drawn_in_two_tones(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window, _ws) = grid(cx);
    assert!(shown(cx, window, "grid-folder-folder"));
    let folder = bounds_of(cx, window, "grid-folder-folder");
    let tile = bounds_of(cx, window, "row-folder");
    assert!(folder.left() >= tile.left() && folder.right() <= tile.right());
    let drawn = crate::icons::DRAWN.lock().unwrap().clone();
    for name in [
        "oryn/folder-back",
        "oryn/folder-front",
        "oryn/sheet-body",
        "oryn/sheet-fold",
        "oryn/sheet-edge",
    ] {
        assert!(drawn.contains(name), "{name}");
    }
}
