use super::*;
use crate::media_store::READS;
use oryn_core::media_columns::MediaColumn;
use std::sync::atomic::Ordering;

fn write_png(path: &Path, width: u32, height: u32) {
    image::RgbImage::new(width, height).save(path).unwrap();
}

fn write_wav(path: &Path, seconds: u32) {
    let rate = 8000u32;
    let data = rate * seconds;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&8u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    bytes.extend(std::iter::repeat_n(128u8, data as usize));
    std::fs::write(path, bytes).unwrap();
}

fn media_folder() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    write_png(&a.join("mid.png"), 40, 30);
    write_png(&a.join("tiny.png"), 10, 10);
    write_png(&a.join("wide.png"), 200, 100);
    std::fs::write(a.join("broken.png"), b"this is not a picture").unwrap();
    write_wav(&a.join("short.wav"), 1);
    write_wav(&a.join("long.wav"), 3);
    (tmp, a, b)
}

fn reads() -> usize {
    READS.load(Ordering::SeqCst)
}

fn pane_do<R>(
    cx: &mut TestAppContext,
    ws: &Entity<Workspace>,
    f: impl FnOnce(&mut crate::pane::FilePane, &mut gpui_kit::Context<crate::pane::FilePane>) -> R,
) -> R {
    cx.update(|cx| ws.read(cx).pane_at(0).update(cx, f))
}

fn settled(cx: &mut TestAppContext, ws: &Entity<Workspace>) {
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| ws.read(cx).pane_at(0).read(cx).media_pending()),
        0,
        "the media values never arrived"
    );
}

fn cell(
    cx: &mut TestAppContext,
    ws: &Entity<Workspace>,
    name: &str,
    column: MediaColumn,
) -> String {
    cx.update(|cx| ws.read(cx).pane_at(0).read(cx).media_cell(name, column))
}

fn dims(cx: &mut TestAppContext, ws: &Entity<Workspace>, name: &str) -> String {
    cell(cx, ws, name, MediaColumn::Dimensions)
}

fn length(cx: &mut TestAppContext, ws: &Entity<Workspace>, name: &str) -> String {
    cell(cx, ws, name, MediaColumn::Length)
}

fn on_screen(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    frame(cx, window);
    VisualTestContext::from_window(window, cx)
        .debug_bounds(sel)
        .is_some()
}

fn right_click(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) {
    let at = bounds_of(cx, window, sel).center();
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    v.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    v.run_until_parked();
}

fn show_both(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>) {
    send(cx, window, crate::actions::TogglePanes);
    send(cx, window, crate::actions::ToggleDimensionsColumn);
    send(cx, window, crate::actions::ToggleLengthColumn);
    settled(cx, ws);
}

fn order(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> {
    row_names(cx, ws)
}

#[gpui_kit::test]
fn the_columns_are_hidden_and_nothing_is_read_until_they_are_turned_on(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = media_folder();
    let before = reads();
    let (window, ws) = open(cx, &a, &b);
    settled(cx, &ws);
    assert!(on_screen(cx, window, "sort-date"));
    assert!(!on_screen(cx, window, "sort-dims"));
    assert!(!on_screen(cx, window, "sort-length"));
    assert!(!on_screen(cx, window, "col-dims-mid.png"));
    assert_eq!(reads(), before);
}

#[gpui_kit::test]
fn the_header_menu_turns_the_columns_on_and_off(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = media_folder();
    let (window, ws) = open(cx, &a, &b);
    right_click(cx, window, "sort-name");
    click(cx, window, "menu-Dimensions");
    settled(cx, &ws);
    assert!(on_screen(cx, window, "sort-dims"));
    assert!(!on_screen(cx, window, "sort-length"));
    assert!(on_screen(cx, window, "col-dims-mid.png"));
    right_click(cx, window, "sort-name");
    click(cx, window, "menu-Length");
    settled(cx, &ws);
    assert!(on_screen(cx, window, "sort-length"));
    assert!(on_screen(cx, window, "col-length-long.wav"));
    right_click(cx, window, "sort-name");
    click(cx, window, "menu-Dimensions");
    assert!(!on_screen(cx, window, "sort-dims"));
    assert!(on_screen(cx, window, "sort-length"));
    let saved = std::fs::read_to_string(data_dir().join("settings.json")).unwrap();
    assert!(saved.contains(r#""showDimensions": false"#));
    assert!(saved.contains(r#""showLength": true"#));
}

#[gpui_kit::test]
fn settings_turn_the_columns_on_and_the_choice_is_saved(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = media_folder();
    let (window, ws) = open(cx, &a, &b);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(1800.0)));
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-files");
    click(cx, window, "settings-dimensions");
    click(cx, window, "settings-length");
    settled(cx, &ws);
    let saved = std::fs::read_to_string(data_dir().join("settings.json")).unwrap();
    assert!(saved.contains(r#""showDimensions": true"#));
    assert!(saved.contains(r#""showLength": true"#));
    assert_eq!(dims(cx, &ws, "mid.png"), "40\u{d7}30");
    assert_eq!(length(cx, &ws, "short.wav"), "0:01");
    click(cx, window, "settings-dimensions");
    assert!(!cx.update(|cx| ws.read(cx).pane_at(0).read(cx).show_dimensions));
    let (_tmp, a, b) = media_folder();
    let (_window, ws) = open(cx, &a, &b);
    settled(cx, &ws);
    assert!(!cx.update(|cx| ws.read(cx).pane_at(0).read(cx).show_dimensions));
    assert!(cx.update(|cx| ws.read(cx).pane_at(0).read(cx).show_length));
}

#[gpui_kit::test]
fn images_show_their_size_and_audio_its_length_and_unreadable_files_stay_empty(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = media_folder();
    let (window, ws) = open(cx, &a, &b);
    show_both(cx, window, &ws);
    assert_eq!(dims(cx, &ws, "mid.png"), "40\u{d7}30");
    assert_eq!(dims(cx, &ws, "tiny.png"), "10\u{d7}10");
    assert_eq!(dims(cx, &ws, "wide.png"), "200\u{d7}100");
    assert_eq!(length(cx, &ws, "short.wav"), "0:01");
    assert_eq!(length(cx, &ws, "long.wav"), "0:03");
    for name in ["broken.png", "notes.txt", "short.wav"] {
        assert_eq!(dims(cx, &ws, name), "", "{name}");
    }
    for name in ["broken.png", "notes.txt", "mid.png"] {
        assert_eq!(length(cx, &ws, name), "", "{name}");
    }
    assert!(on_screen(cx, window, "col-dims-mid.png"));
    assert!(on_screen(cx, window, "col-dims-broken.png"));
    assert!(on_screen(cx, window, "col-length-long.wav"));
}

#[gpui_kit::test]
fn sorting_by_dimensions_orders_by_pixel_count_and_puts_rows_without_a_value_last(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = media_folder();
    let (window, ws) = open(cx, &a, &b);
    show_both(cx, window, &ws);
    click(cx, window, "sort-dims");
    assert_eq!(
        order(cx, &ws),
        [
            "tiny.png",
            "mid.png",
            "wide.png",
            "broken.png",
            "long.wav",
            "notes.txt",
            "short.wav"
        ]
    );
    click(cx, window, "sort-dims");
    assert_eq!(
        order(cx, &ws),
        [
            "wide.png",
            "mid.png",
            "tiny.png",
            "short.wav",
            "notes.txt",
            "long.wav",
            "broken.png"
        ]
    );
}

#[gpui_kit::test]
fn sorting_by_length_orders_by_duration_and_puts_rows_without_a_value_last(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = media_folder();
    let (window, ws) = open(cx, &a, &b);
    show_both(cx, window, &ws);
    click(cx, window, "sort-length");
    assert_eq!(
        order(cx, &ws),
        [
            "short.wav",
            "long.wav",
            "broken.png",
            "mid.png",
            "notes.txt",
            "tiny.png",
            "wide.png"
        ]
    );
    click(cx, window, "sort-length");
    assert_eq!(
        order(cx, &ws),
        [
            "long.wav",
            "short.wav",
            "wide.png",
            "tiny.png",
            "notes.txt",
            "mid.png",
            "broken.png"
        ]
    );
}

#[gpui_kit::test]
fn turning_off_the_column_you_sort_by_goes_back_to_sorting_by_name(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = media_folder();
    let (window, ws) = open(cx, &a, &b);
    show_both(cx, window, &ws);
    click(cx, window, "sort-dims");
    assert_eq!(order(cx, &ws)[0], "tiny.png");
    send(cx, window, crate::actions::ToggleLengthColumn);
    assert_eq!(order(cx, &ws)[0], "tiny.png");
    send(cx, window, crate::actions::ToggleDimensionsColumn);
    assert_eq!(order(cx, &ws)[0], "broken.png");
    assert_eq!(pane_do(cx, &ws, |p, _| p.order.field), SortField::Name);
}

#[gpui_kit::test]
fn a_second_visit_comes_from_the_cache_until_the_file_changes(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = media_folder();
    let (window, ws) = open(cx, &a, &b);
    let start = reads();
    show_both(cx, window, &ws);
    assert_eq!(reads() - start, 6);
    pane_do(cx, &ws, |p, cx| p.navigate(b.clone(), cx));
    settled(cx, &ws);
    pane_do(cx, &ws, |p, cx| p.navigate(a.clone(), cx));
    settled(cx, &ws);
    assert_eq!(reads() - start, 6);
    assert_eq!(dims(cx, &ws, "wide.png"), "200\u{d7}100");
    assert_eq!(length(cx, &ws, "long.wav"), "0:03");
    assert_eq!(dims(cx, &ws, "broken.png"), "");
    write_wav(&a.join("long.wav"), 5);
    pane_do(cx, &ws, |p, cx| p.refresh(None, cx));
    settled(cx, &ws);
    assert_eq!(reads() - start, 7);
    assert_eq!(length(cx, &ws, "long.wav"), "0:05");
}

#[gpui_kit::test]
fn the_list_stays_usable_while_values_are_still_being_read(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = media_folder();
    let (window, ws) = open(cx, &a, &b);
    pane_do(cx, &ws, |p, cx| {
        p.set_media_column(MediaColumn::Dimensions, true, cx);
        assert!(p.media_pending() > 0);
        let waiting = p.media_pending();
        p.set_media_column(MediaColumn::Dimensions, true, cx);
        assert_eq!(p.media_pending(), waiting);
        assert_eq!(p.rows.len(), 7);
        assert_eq!(p.media_cell("mid.png", MediaColumn::Dimensions), "");
        p.sort_by(SortField::Size, cx);
    });
    assert_eq!(order(cx, &ws).len(), 7);
    settled(cx, &ws);
    assert_eq!(dims(cx, &ws, "mid.png"), "40\u{d7}30");
    send(cx, window, crate::actions::ToggleDimensionsColumn);
    assert_eq!(pane_do(cx, &ws, |p, _| p.media_pending()), 0);
}

#[gpui_kit::test]
fn leaving_the_folder_stops_reading_and_the_new_folder_gets_its_own_values(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = media_folder();
    write_png(&b.join("other.png"), 3, 2);
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ToggleDimensionsColumn);
    pane_do(cx, &ws, |p, cx| p.navigate(b.clone(), cx));
    settled(cx, &ws);
    assert_eq!(dims(cx, &ws, "other.png"), "3\u{d7}2");
    assert!(pane_do(cx, &ws, |p, _| p
        .rows
        .iter()
        .all(|r| r.name != "mid.png")));
}

#[gpui_kit::test]
fn flat_view_reads_files_in_subfolders(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = media_folder();
    std::fs::create_dir_all(a.join("deep")).unwrap();
    write_png(&a.join("deep").join("inner.png"), 7, 5);
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ToggleDimensionsColumn);
    send(cx, window, crate::actions::ToggleFlatView);
    settled(cx, &ws);
    let inner = Path::new("deep")
        .join("inner.png")
        .to_string_lossy()
        .into_owned();
    assert_eq!(dims(cx, &ws, &inner), "7\u{d7}5");
    assert_eq!(dims(cx, &ws, "mid.png"), "40\u{d7}30");
}

#[gpui_kit::test]
fn archives_are_never_read_for_media_values(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = media_folder();
    let zip = a.join("bundle.zip");
    make_zip(&zip);
    let (window, ws) = open(cx, &a, &b);
    show_both(cx, window, &ws);
    let start = reads();
    pane_do(cx, &ws, |p, cx| p.navigate(zip.clone(), cx));
    settled(cx, &ws);
    assert_eq!(reads(), start);
    assert_eq!(dims(cx, &ws, "top.txt"), "");
}

#[gpui_kit::test]
fn values_that_arrive_while_sorted_by_dimensions_move_their_rows(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = media_folder();
    let (_window, ws) = open(cx, &a, &b);
    pane_do(cx, &ws, |p, cx| {
        p.sort_by(SortField::Dimensions, cx);
        assert_eq!(p.rows[0].name.as_ref(), "broken.png");
        assert!(p.media_pending() > 0);
    });
    settled(cx, &ws);
    assert_eq!(order(cx, &ws)[..3], ["tiny.png", "mid.png", "wide.png"]);
}

#[gpui_kit::test]
fn names_keep_a_minimum_width_in_dual_pane_with_both_columns_on(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = media_folder();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ToggleDimensionsColumn);
    send(cx, window, crate::actions::ToggleLengthColumn);
    settled(cx, &ws);
    let head = bounds_of(cx, window, "head-name").size.width;
    let name = bounds_of(cx, window, "name-cell-mid.png").size.width;
    assert!(head >= px(120.0), "{head:?}");
    assert!(name >= px(120.0), "{name:?}");
}

#[gpui_kit::test]
fn every_column_lines_up_with_its_header_and_the_size_stays_visible_in_a_narrow_window(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = media_folder();
    std::fs::copy(a.join("mid.png"), b.join("mid.png")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    let lines_up = |cx: &mut TestAppContext, width: f32| {
        VisualTestContext::from_window(window, cx).simulate_resize(size(px(width), px(700.0)));
        let row = bounds_of(cx, window, "row-mid.png");
        for (head, cell) in [
            ("head-name", "name-cell-mid.png"),
            ("head-date", "cell-date-mid.png"),
            ("head-size", "cell-size-mid.png"),
        ] {
            let (head, cell) = (bounds_of(cx, window, head), bounds_of(cx, window, cell));
            assert_eq!(head.left(), cell.left(), "{width} {head:?} {cell:?}");
            assert_eq!(head.right(), cell.right(), "{width} {head:?} {cell:?}");
        }
        let size = bounds_of(cx, window, "cell-size-mid.png");
        assert!(size.size.width >= px(68.0), "{width} {size:?}");
        assert_eq!(size.right(), row.right() - px(16.0), "{width}");
    };
    for width in [900.0, 1020.0, 1440.0] {
        lines_up(cx, width);
    }
    show_both(cx, window, &ws);
    settled(cx, &ws);
    for width in [900.0, 1020.0, 1440.0] {
        lines_up(cx, width);
    }
}
