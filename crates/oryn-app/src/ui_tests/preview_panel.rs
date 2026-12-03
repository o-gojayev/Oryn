use super::*;
use crate::media_store::{PreviewRead, READS};
use crate::pane::{FilePane, Preview, listing_is_local};
use oryn_core::cloud::{CloudState, simulate};
use oryn_core::media_columns::MediaValue;
use oryn_core::services::remote::mount;
use std::sync::atomic::Ordering;

fn write_png(path: &Path, width: u32, height: u32) {
    image::RgbImage::new(width, height).save(path).unwrap();
}

fn panel_on(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    frame(cx, window);
    VisualTestContext::from_window(window, cx)
        .debug_bounds("preview-panel")
        .is_some()
}

fn facts(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Preview {
    cx.update(|cx| ws.read(cx).pane_at(0).read(cx).preview_facts())
}

fn fact(cx: &mut TestAppContext, ws: &Entity<Workspace>, label: &str) -> Option<String> {
    let list = match facts(cx, ws) {
        Preview::File { facts, .. } | Preview::Folder { facts, .. } => facts,
        Preview::Several { .. } => Vec::new(),
    };
    list.into_iter().find(|(l, _)| *l == label).map(|(_, v)| v)
}

fn pane_do<R>(
    cx: &mut TestAppContext,
    ws: &Entity<Workspace>,
    side: usize,
    f: impl FnOnce(&mut FilePane, &mut gpui_kit::Context<FilePane>) -> R,
) -> R {
    cx.update(|cx| ws.read(cx).pane_at(side).update(cx, f))
}

fn move_cursor_in(cx: &mut TestAppContext, ws: &Entity<Workspace>, side: usize, name: &str) {
    pane_do(cx, ws, side, |p, cx| {
        p.cursor = p.rows.iter().position(|r| r.name.as_ref() == name).unwrap();
        cx.notify();
    });
}

fn move_cursor(cx: &mut TestAppContext, ws: &Entity<Workspace>, name: &str) {
    move_cursor_in(cx, ws, 0, name);
}

fn reads() -> usize {
    READS.load(Ordering::SeqCst)
}

fn picture_folder() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    write_png(&a.join("mid.png"), 40, 30);
    write_png(&a.join("tiny.png"), 10, 10);
    (tmp, a, b)
}

#[gpui_kit::test]
fn the_panel_is_off_until_the_toolbar_button_turns_it_on_and_saves_the_choice(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    assert!(!panel_on(cx, window));
    click(cx, window, "tool-preview-panel");
    assert!(panel_on(cx, window));
    let saved = std::fs::read_to_string(data_dir().join("settings.json")).unwrap();
    assert!(saved.contains(r#""previewPanel": true"#));
    click(cx, window, "tool-preview-panel");
    assert!(!panel_on(cx, window));
}

#[gpui_kit::test]
fn the_settings_toggle_turns_the_panel_on_and_off(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, _ws) = open(cx, &a, &b);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(1600.0)));
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-window");
    click(cx, window, "settings-preview");
    let saved = std::fs::read_to_string(data_dir().join("settings.json")).unwrap();
    assert!(saved.contains(r#""previewPanel": true"#));
    click(cx, window, "settings-preview");
    let saved = std::fs::read_to_string(data_dir().join("settings.json")).unwrap();
    assert!(saved.contains(r#""previewPanel": false"#));
}

#[gpui_kit::test]
fn a_picture_shows_its_name_kind_size_dimensions_and_date(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = picture_folder();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    move_cursor(cx, &ws, "mid.png");
    cx.run_until_parked();
    assert!(
        matches!(facts(cx, &ws), Preview::File { name, picture: true, .. } if name == "mid.png")
    );
    assert_eq!(fact(cx, &ws, "Kind").as_deref(), Some("PNG"));
    assert!(fact(cx, &ws, "Size").is_some());
    assert!(fact(cx, &ws, "Modified").is_some());
    assert_eq!(fact(cx, &ws, "Dimensions").as_deref(), Some("40\u{d7}30"));
}

#[gpui_kit::test]
fn a_changed_picture_is_read_again(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = picture_folder();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    move_cursor(cx, &ws, "mid.png");
    cx.run_until_parked();
    assert_eq!(fact(cx, &ws, "Dimensions").as_deref(), Some("40\u{d7}30"));
    write_png(&a.join("mid.png"), 80, 60);
    pane_do(cx, &ws, 0, |p, cx| p.refresh(None, cx));
    cx.run_until_parked();
    assert_eq!(fact(cx, &ws, "Dimensions").as_deref(), Some("80\u{d7}60"));
}

#[gpui_kit::test]
fn the_dimensions_follow_the_cursor_and_are_not_read_while_the_panel_is_hidden(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = picture_folder();
    let (window, ws) = open(cx, &a, &b);
    let before = reads();
    move_cursor(cx, &ws, "mid.png");
    cx.run_until_parked();
    assert_eq!(reads(), before);
    click(cx, window, "tool-preview-panel");
    move_cursor(cx, &ws, "tiny.png");
    cx.run_until_parked();
    assert_eq!(fact(cx, &ws, "Dimensions").as_deref(), Some("10\u{d7}10"));
}

#[gpui_kit::test]
fn nothing_is_read_while_the_window_is_too_narrow(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = picture_folder();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1099.0), px(700.0)));
    let before = reads();
    move_cursor(cx, &ws, "mid.png");
    cx.run_until_parked();
    assert_eq!(reads(), before);
}

#[gpui_kit::test]
fn nothing_is_read_for_the_pane_that_is_not_active(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = picture_folder();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    send(cx, window, crate::actions::SwitchPane);
    cx.run_until_parked();
    let before = reads();
    move_cursor_in(cx, &ws, 0, "mid.png");
    cx.run_until_parked();
    assert_eq!(reads(), before);
}

#[gpui_kit::test]
fn the_parent_row_shows_the_folder_and_its_item_count(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    move_cursor(cx, &ws, "..");
    cx.run_until_parked();
    assert!(matches!(
        facts(cx, &ws),
        Preview::Folder { name, summary, .. } if name == "a" && summary == "1 item"
    ));
}

#[gpui_kit::test]
fn an_empty_folder_says_0_items(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::remove_file(a.join("notes.txt")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    move_cursor(cx, &ws, "..");
    cx.run_until_parked();
    assert!(matches!(facts(cx, &ws), Preview::Folder { summary, .. } if summary == "0 items"));
}

#[gpui_kit::test]
fn one_marked_item_is_shown_when_the_cursor_is_on_another_item(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = picture_folder();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    move_cursor(cx, &ws, "mid.png");
    send(cx, window, crate::actions::ToggleMark);
    move_cursor(cx, &ws, "tiny.png");
    cx.run_until_parked();
    assert!(matches!(facts(cx, &ws), Preview::File { name, .. } if name == "mid.png"));
}

#[gpui_kit::test]
fn several_marked_items_show_their_count(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = picture_folder();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    send(cx, window, crate::actions::MarkAll);
    cx.run_until_parked();
    assert!(matches!(facts(cx, &ws), Preview::Several { count: 3, .. }));
    assert_eq!(fact(cx, &ws, "Size"), None);
}

#[gpui_kit::test]
fn a_file_and_a_folder_show_when_they_were_created_where_the_system_knows(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = picture_folder();
    let known = |path: &Path| std::fs::metadata(path).and_then(|m| m.created()).is_ok();
    let file_known = known(&a.join("mid.png"));
    let folder_known = known(&a);
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    move_cursor(cx, &ws, "mid.png");
    cx.run_until_parked();
    assert_eq!(fact(cx, &ws, "Created").is_some(), file_known);
    move_cursor(cx, &ws, "..");
    cx.run_until_parked();
    assert_eq!(fact(cx, &ws, "Created").is_some(), folder_known);
}

#[gpui_kit::test]
fn a_late_answer_for_an_old_file_is_dropped(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = picture_folder();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    move_cursor(cx, &ws, "mid.png");
    cx.run_until_parked();
    let late = PreviewRead {
        media: Some(MediaValue::Dimensions(1, 1)),
        created: Some("2020-01-01T00:00:00+00:00".into()),
        tags: Vec::new(),
    };
    let old = a.join("tiny.png");
    pane_do(cx, &ws, 0, |p, cx| p.finish_preview(&old, late, cx));
    assert_eq!(fact(cx, &ws, "Dimensions").as_deref(), Some("40\u{d7}30"));
    let current = PreviewRead {
        media: Some(MediaValue::Dimensions(1, 1)),
        created: None,
        tags: Vec::new(),
    };
    let now = a.join("mid.png");
    pane_do(cx, &ws, 0, |p, cx| p.finish_preview(&now, current, cx));
    assert_eq!(fact(cx, &ws, "Dimensions").as_deref(), Some("1\u{d7}1"));
}

#[gpui_kit::test]
fn an_archive_shows_name_kind_size_and_date_and_reads_nothing_from_the_disk(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let png = a.join("pic.png");
    write_png(&png, 40, 30);
    let zip = a.join("bundle.zip");
    {
        use std::io::Write;
        let file = std::fs::File::create(&zip).unwrap();
        let mut w = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        w.start_file("pic.png", opts).unwrap();
        w.write_all(&std::fs::read(&png).unwrap()).unwrap();
        w.finish().unwrap();
    }
    std::fs::remove_file(&png).unwrap();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    double_click(cx, window, "row-bundle.zip");
    cx.run_until_parked();
    let before = reads();
    move_cursor(cx, &ws, "pic.png");
    cx.run_until_parked();
    assert_eq!(reads(), before);
    let labels = |facts: &[(&'static str, String)]| facts.iter().map(|f| f.0).collect::<Vec<_>>();
    assert!(matches!(
        facts(cx, &ws),
        Preview::File { name, facts, picture: false, .. }
            if name == "pic.png" && labels(&facts) == ["Kind", "Size", "Modified"]
    ));
}

#[test]
fn only_a_local_folder_is_read_from_the_disk() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(listing_is_local(tmp.path()));
    assert!(!listing_is_local(&mount::remote_path("gone", "/")));
    let zip = tmp.path().join("bundle.zip");
    make_zip(&zip);
    assert!(!listing_is_local(&zip));
}

#[gpui_kit::test]
fn the_panel_hides_in_a_narrow_window_and_comes_back_when_the_window_grows(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = picture_folder();
    let (window, _ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1099.0), px(700.0)));
    assert!(!panel_on(cx, window));
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1100.0), px(700.0)));
    assert!(panel_on(cx, window));
}

#[gpui_kit::test]
fn the_panel_scrolls_when_the_window_is_short(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = picture_folder();
    let (window, _ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1200.0), px(260.0)));
    let panel = bounds_of(cx, window, "preview-panel");
    assert!(panel.bottom() <= px(260.0), "{panel:?}");
}

#[gpui_kit::test]
fn tags_of_the_cursor_file_are_listed(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = picture_folder();
    let mut tags = oryn_core::tools::tags::Tags::load();
    tags.toggle(&[a.join("mid.png")], "Red");
    tags.save();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    move_cursor(cx, &ws, "mid.png");
    cx.run_until_parked();
    assert!(matches!(facts(cx, &ws), Preview::File { tags, .. } if tags == ["Red"]));
}

#[gpui_kit::test]
fn a_folder_and_a_file_without_an_extension_say_what_they_are(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir(a.join("album")).unwrap();
    std::fs::write(a.join("LICENSE"), "x").unwrap();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    move_cursor(cx, &ws, "album");
    cx.run_until_parked();
    assert_eq!(fact(cx, &ws, "Kind").as_deref(), Some("Folder"));
    move_cursor(cx, &ws, "LICENSE");
    cx.run_until_parked();
    assert_eq!(fact(cx, &ws, "Kind").as_deref(), Some("File"));
}

#[gpui_kit::test]
fn the_columns_view_shows_the_file_of_the_column_with_the_cursor(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir(a.join("album")).unwrap();
    write_png(&a.join("album/deep.png"), 30, 20);
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    send(cx, window, crate::actions::ViewColumns);
    cx.run_until_parked();
    click(cx, window, "col-0-album");
    cx.run_until_parked();
    click(cx, window, "col-1-deep.png");
    cx.run_until_parked();
    frame(cx, window);
    cx.run_until_parked();
    assert!(matches!(facts(cx, &ws), Preview::File { name, .. } if name == "deep.png"));
    assert!(fact(cx, &ws, "Dimensions").is_some_and(|d| d.contains("30")));
}

fn open_columns_in_album(cx: &mut TestAppContext, window: AnyWindowHandle, file: &'static str) {
    click(cx, window, "tool-preview-panel");
    send(cx, window, crate::actions::ViewColumns);
    cx.run_until_parked();
    click(cx, window, "col-0-album");
    cx.run_until_parked();
    if !file.is_empty() {
        click(cx, window, file);
        cx.run_until_parked();
    }
    frame(cx, window);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_nested_file_shows_its_own_tags_not_those_of_a_root_file_with_the_same_name(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir(a.join("album")).unwrap();
    write_png(&a.join("album/same.png"), 30, 20);
    write_png(&a.join("same.png"), 30, 20);
    let mut tags = oryn_core::tools::tags::Tags::load();
    tags.toggle(&[a.join("same.png")], "Red");
    tags.toggle(&[a.join("album").join("same.png")], "Blue");
    tags.save();
    let (window, ws) = open(cx, &a, &b);
    open_columns_in_album(cx, window, "col-1-same.png");
    assert!(matches!(facts(cx, &ws), Preview::File { tags, .. } if tags == ["Blue"]));
}

#[gpui_kit::test]
fn a_nested_file_without_tags_shows_none_even_when_a_root_file_has_its_name(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir(a.join("album")).unwrap();
    write_png(&a.join("album/same.png"), 30, 20);
    write_png(&a.join("same.png"), 30, 20);
    let mut tags = oryn_core::tools::tags::Tags::load();
    tags.toggle(&[a.join("same.png")], "Red");
    tags.save();
    let (window, ws) = open(cx, &a, &b);
    open_columns_in_album(cx, window, "col-1-same.png");
    assert!(matches!(facts(cx, &ws), Preview::File { tags, .. } if tags.is_empty()));
}

#[gpui_kit::test]
fn a_root_file_in_the_columns_view_keeps_its_tags(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir(a.join("album")).unwrap();
    write_png(&a.join("same.png"), 30, 20);
    let mut tags = oryn_core::tools::tags::Tags::load();
    tags.toggle(&[a.join("same.png")], "Red");
    tags.save();
    let (window, ws) = open(cx, &a, &b);
    open_columns_in_album(cx, window, "");
    click(cx, window, "col-0-same.png");
    cx.run_until_parked();
    assert!(matches!(facts(cx, &ws), Preview::File { tags, .. } if tags == ["Red"]));
}

#[gpui_kit::test]
fn a_folder_target_in_a_nested_column_shows_that_columns_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir(a.join("album")).unwrap();
    for name in ["one.txt", "two.txt", "three.txt", "gone.txt"] {
        std::fs::write(a.join("album").join(name), "x").unwrap();
    }
    let (window, ws) = open(cx, &a, &b);
    open_columns_in_album(cx, window, "");
    click(cx, window, "col-1-gone.txt");
    cx.run_until_parked();
    std::fs::remove_file(a.join("album/gone.txt")).unwrap();
    pane_do(cx, &ws, 0, |p, cx| p.refresh(None, cx));
    cx.run_until_parked();
    frame(cx, window);
    cx.run_until_parked();
    assert!(matches!(
        facts(cx, &ws),
        Preview::Folder { name, summary, .. } if name == "album" && summary == "3 items"
    ));
    let known = std::fs::metadata(a.join("album"))
        .and_then(|m| m.created())
        .is_ok();
    assert_eq!(fact(cx, &ws, "Created").is_some(), known);
    let loaded = pane_do(cx, &ws, 0, |p, _| p.preview_path());
    assert_eq!(loaded, Some(a.join("album")));
}

#[gpui_kit::test]
fn a_cloud_placeholder_picture_has_its_dimensions_never_read(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = picture_folder();
    simulate(&a.join("mid.png"), Some(CloudState::Placeholder));
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    move_cursor(cx, &ws, "mid.png");
    cx.run_until_parked();
    assert_eq!(fact(cx, &ws, "Dimensions"), None);
    assert!(matches!(
        facts(cx, &ws),
        Preview::File { picture: false, .. }
    ));
    assert!(fact(cx, &ws, "Modified").is_some());
    move_cursor(cx, &ws, "tiny.png");
    cx.run_until_parked();
    assert_eq!(fact(cx, &ws, "Dimensions").as_deref(), Some("10\u{d7}10"));
    simulate(&a.join("mid.png"), None);
}

fn tab_pane(cx: &mut TestAppContext, ws: &Entity<Workspace>, ix: usize) -> Entity<FilePane> {
    cx.update(|cx| ws.read(cx).tab_pane_at(0, ix))
}

fn idle(cx: &mut TestAppContext, pane: &Entity<FilePane>) -> bool {
    cx.update(|cx| pane.read(cx).preview_is_idle())
}

#[gpui_kit::test]
fn a_tab_that_stops_being_shown_drops_its_preview_and_loads_it_again_on_return(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = picture_folder();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    move_cursor(cx, &ws, "mid.png");
    cx.run_until_parked();
    let first = tab_pane(cx, &ws, 0);
    assert!(!idle(cx, &first));
    send(cx, window, crate::actions::NewTab);
    cx.run_until_parked();
    frame(cx, window);
    cx.run_until_parked();
    assert!(idle(cx, &first));
    send(cx, window, crate::actions::PrevTab);
    cx.run_until_parked();
    frame(cx, window);
    cx.run_until_parked();
    assert!(!idle(cx, &first));
    assert_eq!(fact(cx, &ws, "Dimensions").as_deref(), Some("40\u{d7}30"));
}

#[gpui_kit::test]
fn going_back_to_the_first_tab_clears_the_second_tab(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = picture_folder();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    send(cx, window, crate::actions::NewTab);
    cx.run_until_parked();
    frame(cx, window);
    let second = tab_pane(cx, &ws, 1);
    move_cursor(cx, &ws, "mid.png");
    cx.run_until_parked();
    assert!(!idle(cx, &second));
    send(cx, window, crate::actions::PrevTab);
    cx.run_until_parked();
    frame(cx, window);
    cx.run_until_parked();
    assert!(idle(cx, &second));
}

#[gpui_kit::test]
fn hiding_the_panel_while_another_tab_is_current_clears_every_tab(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = picture_folder();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    move_cursor(cx, &ws, "mid.png");
    cx.run_until_parked();
    let first = tab_pane(cx, &ws, 0);
    send(cx, window, crate::actions::NewTab);
    cx.run_until_parked();
    frame(cx, window);
    click(cx, window, "tool-preview-panel");
    cx.run_until_parked();
    frame(cx, window);
    assert!(idle(cx, &first));
    let second = tab_pane(cx, &ws, 1);
    assert!(idle(cx, &second));
}

#[gpui_kit::test]
fn a_nested_file_gets_its_tags_from_the_background_read_not_from_the_frame(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir(a.join("album")).unwrap();
    write_png(&a.join("album/same.png"), 30, 20);
    let mut tags = oryn_core::tools::tags::Tags::load();
    tags.toggle(&[a.join("album").join("same.png")], "Blue");
    tags.save();
    let (window, ws) = open(cx, &a, &b);
    open_columns_in_album(cx, window, "col-1-same.png");
    pane_do(cx, &ws, 0, |p, cx| {
        p.set_preview_shown(false, cx);
        p.set_preview_shown(true, cx);
    });
    assert!(matches!(facts(cx, &ws), Preview::File { tags, .. } if tags.is_empty()));
    cx.run_until_parked();
    assert!(matches!(facts(cx, &ws), Preview::File { tags, .. } if tags == ["Blue"]));
}

#[gpui_kit::test]
fn a_refresh_reads_the_folder_dates_again_and_a_plain_frame_does_not(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = picture_folder();
    std::fs::create_dir(a.join("album")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    for name in ["..", "album"] {
        move_cursor(cx, &ws, name);
        cx.run_until_parked();
        let before = reads();
        frame(cx, window);
        frame(cx, window);
        assert_eq!(reads(), before);
        send(cx, window, crate::actions::RefreshPanes);
        cx.run_until_parked();
        frame(cx, window);
        assert_eq!(reads(), before + 1, "{name}");
    }
}

#[gpui_kit::test]
fn the_panel_picture_loads_in_grid_and_columns_even_with_a_crowd_of_tiles(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = picture_folder();
    for n in 0..30 {
        write_png(&a.join(format!("extra{n:02}.png")), 12, 12);
    }
    let (window, ws) = open(cx, &a, &b);
    click(cx, window, "tool-preview-panel");
    for (view, name) in [
        (crate::actions::ViewGrid.boxed_clone(), "mid.png"),
        (crate::actions::ViewColumns.boxed_clone(), "tiny.png"),
    ] {
        cx.update_window(window, |_, w, cx| w.dispatch_action(view, cx))
            .unwrap();
        let render = |cx: &mut TestAppContext| {
            cx.update_window(window, |_, w, cx| w.render_frame(cx))
                .unwrap()
        };
        render(cx);
        move_cursor(cx, &ws, name);
        render(cx);
        cx.run_until_parked();
        assert!(pane_do(cx, &ws, 0, |p, _| p.panel_thumb_ready()));
    }
}
