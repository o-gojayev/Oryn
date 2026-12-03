use super::*;
use gpui_kit::{ExternalPaths, FileDropEvent};
use oryn_core::stats::Volume;

fn setup() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    let c = tmp.path().join("c");
    std::fs::create_dir_all(&c).unwrap();
    std::fs::create_dir_all(a.join("docs")).unwrap();
    std::fs::write(a.join("x.txt"), "x").unwrap();
    std::fs::write(b.join("other.txt"), "other").unwrap();
    std::fs::write(b.join("second.txt"), "second").unwrap();
    (tmp, a, b, c)
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn hover(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    at: Point<gpui_kit::Pixels>,
    p: &[PathBuf],
) {
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_event(FileDropEvent::Entered {
        position: at,
        paths: ExternalPaths(p.iter().cloned().collect()),
    });
    v.run_until_parked();
}

fn drop_at(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    at: Point<gpui_kit::Pixels>,
    p: &[PathBuf],
) {
    hover(cx, window, at, p);
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_event(FileDropEvent::Submit { position: at });
    v.run_until_parked();
}

fn drop_on(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str, p: &[PathBuf]) {
    let at = bounds_of(cx, window, sel).center();
    drop_at(cx, window, at, p);
}

fn finish(cx: &mut TestAppContext, ws: &Entity<Workspace>) {
    let idle = (0..1000).any(|_| {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
        cx.update(|cx| ws.read(cx).running_for_test()) == 0
            && cx.update(|cx| ws.read(cx).waiting_for_test()).is_empty()
    });
    assert!(idle, "the job never finished");
}

fn columns_with_docs_open(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
) {
    cursor_to(cx, ws, "docs");
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.set_view(ViewMode::Columns, cx))
    });
    send(cx, window, crate::actions::MoveRight);
    frame(cx, window);
}

fn column_of(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) -> &'static str {
    (0..8)
        .map(|ci| leak(format!("col-{ci}-{name}")))
        .find(|sel| {
            frame(cx, window);
            VisualTestContext::from_window(window, cx)
                .debug_bounds(sel)
                .is_some()
        })
        .expect("the column row is on screen")
}

#[gpui_kit::test]
fn a_file_from_another_program_dropped_on_a_list_folder_lands_in_that_folder(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b, _c) = setup();
    let (window, ws) = open(cx, &a, &b);
    drop_on(cx, window, "row-docs", &[b.join("other.txt")]);
    finish(cx, &ws);
    assert_eq!(names_in(&a.join("docs")), ["other.txt"]);
    assert_eq!(names_in(&a), ["docs", "notes.txt", "x.txt"]);
}

#[gpui_kit::test]
fn a_file_dropped_on_a_folder_with_shift_held_is_moved_there(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _c) = setup();
    let (window, ws) = open(cx, &a, &b);
    VisualTestContext::from_window(window, cx).simulate_modifiers_change(gpui_kit::Modifiers {
        shift: true,
        ..Default::default()
    });
    drop_on(cx, window, "row-docs", &[b.join("other.txt")]);
    finish(cx, &ws);
    assert_eq!(names_in(&a.join("docs")), ["other.txt"]);
    assert_eq!(names_in(&b), ["second.txt"]);
}

#[gpui_kit::test]
fn several_files_dropped_on_a_folder_all_land_in_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _c) = setup();
    let (window, ws) = open(cx, &a, &b);
    drop_on(
        cx,
        window,
        "row-docs",
        &[b.join("other.txt"), b.join("second.txt")],
    );
    finish(cx, &ws);
    assert_eq!(names_in(&a.join("docs")), ["other.txt", "second.txt"]);
    assert_eq!(names_in(&a), ["docs", "notes.txt", "x.txt"]);
}

#[gpui_kit::test]
fn a_file_from_another_program_dropped_on_a_grid_folder_lands_in_that_folder(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b, _c) = setup();
    let (window, ws) = open(cx, &a, &b);
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.set_view(ViewMode::Grid, cx))
    });
    frame(cx, window);
    drop_on(cx, window, "row-docs", &[b.join("other.txt")]);
    finish(cx, &ws);
    assert_eq!(names_in(&a.join("docs")), ["other.txt"]);
    assert_eq!(names_in(&a), ["docs", "notes.txt", "x.txt"]);
}

#[gpui_kit::test]
fn a_file_dropped_on_a_folder_in_the_columns_view_lands_in_that_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _c) = setup();
    std::fs::create_dir(a.join("docs").join("deep")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    columns_with_docs_open(cx, window, &ws);
    let docs_row = column_of(cx, window, "deep");
    drop_on(cx, window, docs_row, &[b.join("other.txt")]);
    finish(cx, &ws);
    assert_eq!(names_in(&a.join("docs").join("deep")), ["other.txt"]);
    assert_eq!(names_in(&a.join("docs")), ["deep"]);
}

#[gpui_kit::test]
fn a_file_dropped_on_a_file_in_the_columns_view_lands_in_the_folder_of_that_column(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b, _c) = setup();
    let (window, ws) = open(cx, &a, &b);
    columns_with_docs_open(cx, window, &ws);
    let file_row = column_of(cx, window, "x.txt");
    drop_on(cx, window, file_row, &[b.join("other.txt")]);
    finish(cx, &ws);
    assert_eq!(names_in(&a), ["docs", "notes.txt", "other.txt", "x.txt"]);
    assert!(names_in(&a.join("docs")).is_empty());
}

fn grab(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) {
    let from = bounds_of(cx, window, sel).center();
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_move(from, None, Modifiers::none());
    v.simulate_event(MouseDownEvent {
        position: from,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 1,
        first_mouse: false,
    });
    v.simulate_mouse_move(
        from + Point::new(px(6.0), px(0.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    v.run_until_parked();
}

fn carry(cx: &mut TestAppContext, window: AnyWindowHandle, to: Point<gpui_kit::Pixels>) {
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    v.run_until_parked();
}

fn let_go(cx: &mut TestAppContext, window: AnyWindowHandle, to: Point<gpui_kit::Pixels>) {
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_event(MouseUpEvent {
        position: to,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 1,
    });
    v.run_until_parked();
}

fn drag_row(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    sel: &'static str,
    to: Point<gpui_kit::Pixels>,
) {
    grab(cx, window, sel);
    carry(cx, window, to);
    let_go(cx, window, to);
}

#[gpui_kit::test]
fn a_file_dragged_inside_the_columns_view_lands_in_the_folder_under_the_pointer(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b, _c) = setup();
    std::fs::create_dir(a.join("docs").join("deep")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    columns_with_docs_open(cx, window, &ws);
    let file_row = column_of(cx, window, "x.txt");
    let deep_row = column_of(cx, window, "deep");
    let to = bounds_of(cx, window, deep_row).center();
    drag_row(cx, window, file_row, to);
    finish(cx, &ws);
    assert_eq!(names_in(&a.join("docs").join("deep")), ["x.txt"]);
    assert_eq!(names_in(&a.join("docs")), ["deep"]);
}

#[gpui_kit::test]
fn a_file_dragged_to_the_empty_space_of_another_column_lands_in_its_folder(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b, _c) = setup();
    std::fs::write(a.join("docs").join("inner.txt"), "inner").unwrap();
    let (window, ws) = open(cx, &a, &b);
    columns_with_docs_open(cx, window, &ws);
    for (dragged, beside) in [("x.txt", "inner.txt"), ("inner.txt", "x.txt")] {
        let row = column_of(cx, window, dragged);
        let last = column_of(cx, window, beside);
        let last = bounds_of(cx, window, last);
        let to = Point::new(last.center().x, last.bottom() + px(150.0));
        drag_row(cx, window, row, to);
        finish(cx, &ws);
    }
    assert_eq!(names_in(&a), ["docs", "inner.txt", "notes.txt", "x.txt"]);
    assert_eq!(names_in(&a.join("docs")), ["inner.txt", "x.txt"]);
}

#[gpui_kit::test]
fn a_file_dragged_a_little_inside_its_own_column_is_copied_nowhere(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _c) = setup();
    let (window, ws) = open(cx, &a, &b);
    columns_with_docs_open(cx, window, &ws);
    let x = column_of(cx, window, "x.txt");
    let to = bounds_of(cx, window, x).center() + Point::new(px(12.0), px(0.0));
    drag_row(cx, window, x, to);
    finish(cx, &ws);
    assert_eq!(names_in(&a), ["docs", "notes.txt", "x.txt"]);
    assert!(names_in(&a.join("docs")).is_empty());
}

#[gpui_kit::test]
fn a_folder_row_in_the_columns_view_is_highlighted_below_a_dragged_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _c) = setup();
    let (window, ws) = open(cx, &a, &b);
    columns_with_docs_open(cx, window, &ws);
    let file_row = column_of(cx, window, "x.txt");
    let notes_row = column_of(cx, window, "notes.txt");
    let docs_row = column_of(cx, window, "docs");
    grab(cx, window, file_row);
    for (row, highlighted) in [(docs_row, true), (notes_row, false)] {
        let at = bounds_of(cx, window, row).center();
        carry(cx, window, at);
        assert_eq!(is_highlighted(cx, window, row), highlighted, "{row}");
    }
    let_go(cx, window, Point::new(px(-1.0), px(20.0)));
}

fn is_highlighted(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    let row = bounds_of(cx, window, sel);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let color = crate::theme::palette(cx).accent;
        let color = gpui_kit::Background::from(crate::theme::with_alpha(color, 0.35));
        let scale = window.scale_factor();
        window.painted_quads().iter().any(|q| {
            q.background == color
                && (q.bounds.origin.y.0 / scale - row.origin.y.as_f32()).abs() < 1.0
                && (q.bounds.size.height.0 / scale - row.size.height.as_f32()).abs() < 1.0
        })
    })
    .unwrap()
}

#[gpui_kit::test]
fn only_a_folder_row_in_the_columns_view_is_highlighted_as_the_place_of_a_drop(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b, _c) = setup();
    let (window, ws) = open(cx, &a, &b);
    columns_with_docs_open(cx, window, &ws);
    for (name, highlighted) in [("docs", true), ("x.txt", false)] {
        let row = column_of(cx, window, name);
        let at = bounds_of(cx, window, row).center();
        hover(cx, window, at, &[b.join("other.txt")]);
        assert_eq!(is_highlighted(cx, window, row), highlighted, "{name}");
    }
}

#[gpui_kit::test]
fn a_file_dropped_on_a_file_row_lands_in_the_folder_of_the_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _c) = setup();
    let (window, ws) = open(cx, &a, &b);
    drop_on(cx, window, "row-x.txt", &[b.join("other.txt")]);
    finish(cx, &ws);
    assert_eq!(names_in(&a), ["docs", "notes.txt", "other.txt", "x.txt"]);
    assert!(names_in(&a.join("docs")).is_empty());
}

#[gpui_kit::test]
fn a_file_dropped_on_empty_space_lands_in_the_folder_of_the_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _c) = setup();
    let (window, ws) = open(cx, &a, &b);
    let last = bounds_of(cx, window, "row-x.txt");
    let at = Point::new(last.center().x, last.bottom() + px(150.0));
    drop_at(cx, window, at, &[b.join("other.txt")]);
    finish(cx, &ws);
    assert_eq!(names_in(&a), ["docs", "notes.txt", "other.txt", "x.txt"]);
    assert!(names_in(&a.join("docs")).is_empty());
}

#[gpui_kit::test]
fn a_file_dropped_on_the_header_lands_in_the_folder_of_the_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _c) = setup();
    let (window, ws) = open(cx, &a, &b);
    let row = bounds_of(cx, window, "row-x.txt");
    let head = bounds_of(cx, window, "head-name");
    let at = Point::new(row.center().x, head.center().y);
    drop_at(cx, window, at, &[b.join("other.txt")]);
    finish(cx, &ws);
    assert_eq!(names_in(&a), ["docs", "notes.txt", "other.txt", "x.txt"]);
    assert!(names_in(&a.join("docs")).is_empty());
}

#[gpui_kit::test]
fn a_file_already_in_the_folder_is_not_copied_onto_itself(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _c) = setup();
    std::fs::write(a.join("docs").join("inner.txt"), "inner").unwrap();
    let (window, ws) = open(cx, &a, &b);
    drop_on(cx, window, "row-docs", &[a.join("docs").join("inner.txt")]);
    finish(cx, &ws);
    assert_eq!(names_in(&a.join("docs")), ["inner.txt"]);
    assert_eq!(names_in(&a), ["docs", "notes.txt", "x.txt"]);
}

#[gpui_kit::test]
fn a_folder_dropped_on_itself_does_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _c) = setup();
    let (window, ws) = open(cx, &a, &b);
    drop_on(cx, window, "row-docs", &[a.join("docs")]);
    finish(cx, &ws);
    assert!(names_in(&a.join("docs")).is_empty());
    assert_eq!(names_in(&a), ["docs", "notes.txt", "x.txt"]);
}

#[gpui_kit::test]
fn the_folder_under_the_pointer_is_lit_while_a_file_is_over_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _c) = setup();
    let (window, _ws) = open(cx, &a, &b);
    let at = bounds_of(cx, window, "row-docs").center();
    hover(cx, window, at, &[b.join("other.txt")]);
    frame(cx, window);
    assert!(cx.update(|cx| cx.has_active_drag()));
}

#[gpui_kit::test]
fn a_file_dropped_on_a_favourite_lands_in_that_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, c) = setup();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, c.clone());
    click(cx, window, "favorites-add");
    navigate_pane(cx, &ws, 0, a.clone());
    let ix = favorites(cx, &ws).iter().position(|p| p == &c).unwrap();
    drop_on(
        cx,
        window,
        leak(format!("fav-{ix}")),
        &[b.join("other.txt")],
    );
    finish(cx, &ws);
    assert_eq!(names_in(&c), ["other.txt"]);
    assert_eq!(names_in(&a), ["docs", "notes.txt", "x.txt"]);
}

fn save_bookmarks(list: &[(&str, &Path, Option<&str>)]) {
    let mut bookmarks = oryn_core::bookmarks::Bookmarks::default();
    for (name, dir, item) in list {
        bookmarks.add(name, dir, *item).unwrap();
    }
    bookmarks
        .save_to(&data_dir().join("bookmarks.json"))
        .unwrap();
}

#[gpui_kit::test]
fn a_file_dropped_on_a_folder_bookmark_lands_in_that_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, a, b, c) = setup();
    save_bookmarks(&[("Place", &c, None)]);
    let (window, ws) = open(cx, &a, &b);
    drop_on(cx, window, "bookmark-0", &[b.join("other.txt")]);
    finish(cx, &ws);
    assert_eq!(names_in(&c), ["other.txt"]);
    assert_eq!(names_in(&a), ["docs", "notes.txt", "x.txt"]);
}

#[gpui_kit::test]
fn a_file_dropped_on_a_bookmark_of_a_file_goes_nowhere(cx: &mut TestAppContext) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, a, b, c) = setup();
    save_bookmarks(&[("Notes", &a, Some("notes.txt"))]);
    let (window, ws) = open(cx, &a, &b);
    drop_on(cx, window, "bookmark-0", &[b.join("other.txt")]);
    finish(cx, &ws);
    assert_eq!(
        std::fs::read_to_string(a.join("notes.txt")).unwrap(),
        "hello"
    );
    assert_eq!(cx.update(|cx| ws.read(cx).dialog_kind()), None);
    assert!(names_in(&c).is_empty());
    assert_eq!(names_in(&a), ["docs", "notes.txt", "x.txt"]);
    assert_eq!(names_in(&b), ["other.txt", "second.txt"]);
}

#[gpui_kit::test]
fn a_file_dropped_on_a_bookmark_of_a_folder_made_from_a_row_lands_in_that_folder(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    show_every_section_and_button();
    let (_tmp, a, b, _c) = setup();
    save_bookmarks(&[("Docs", &a, Some("docs"))]);
    let (window, ws) = open(cx, &a, &b);
    drop_on(cx, window, "bookmark-0", &[b.join("other.txt")]);
    finish(cx, &ws);
    assert_eq!(names_in(&a.join("docs")), ["other.txt"]);
    assert_eq!(names_in(&a), ["docs", "notes.txt", "x.txt"]);
}

#[gpui_kit::test]
fn a_file_dropped_on_a_favourite_whose_folder_is_gone_creates_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, c) = setup();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, c.clone());
    click(cx, window, "favorites-add");
    navigate_pane(cx, &ws, 0, a.clone());
    let ix = favorites(cx, &ws).iter().position(|p| p == &c).unwrap();
    std::fs::remove_dir(&c).unwrap();
    frame(cx, window);
    drop_on(
        cx,
        window,
        leak(format!("fav-{ix}")),
        &[b.join("other.txt")],
    );
    finish(cx, &ws);
    assert!(!c.exists());
    assert_eq!(cx.update(|cx| ws.read(cx).dialog_kind()), None);
    assert_eq!(names_in(&a), ["docs", "notes.txt", "x.txt"]);
    assert_eq!(names_in(&b), ["other.txt", "second.txt"]);
}

#[gpui_kit::test]
fn a_file_dropped_on_a_drive_lands_in_the_root_of_the_drive(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, c) = setup();
    let (window, ws) = open(cx, &a, &b);
    let volume = Volume {
        name: "Scratch".into(),
        mount: c.clone(),
        total: 1 << 32,
        free: 1 << 30,
        removable: false,
        network: false,
    };
    cx.update(|cx| ws.update(cx, |w, cx| w.set_volumes_for_test(vec![volume], cx)));
    drop_on(cx, window, "drive-0", &[b.join("other.txt")]);
    finish(cx, &ws);
    assert_eq!(names_in(&c), ["other.txt"]);
    assert_eq!(names_in(&a), ["docs", "notes.txt", "x.txt"]);
}

#[gpui_kit::test]
fn a_drag_that_left_the_window_and_came_back_lands_in_the_folder_under_the_pointer(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b, _c) = setup();
    let (window, ws) = open(cx, &a, &b);
    let target = bounds_of(cx, window, "row-docs").center();
    cx.update(|cx| cx.set_global(crate::pane::OutgoingDrag(vec![a.join("notes.txt")])));
    drop_at(cx, window, target, &[PathBuf::from("/nowhere/notes.txt")]);
    cx.update(|cx| cx.remove_global::<crate::pane::OutgoingDrag>());
    finish(cx, &ws);
    assert_eq!(names_in(&a.join("docs")), ["notes.txt"]);
    assert_eq!(names_in(&a), ["docs", "notes.txt", "x.txt"]);
}

#[gpui_kit::test]
fn a_file_dropped_on_the_empty_space_of_a_column_lands_in_the_folder_of_that_column(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b, _c) = setup();
    let (window, ws) = open(cx, &a, &b);
    columns_with_docs_open(cx, window, &ws);
    let below = |cx: &mut TestAppContext, ci: usize| {
        let sel = leak(format!("column-{ci}"));
        let col = bounds_of(cx, window, sel);
        Point::new(col.center().x, col.bottom() - px(40.0))
    };
    let first = below(cx, 0);
    drop_at(cx, window, first, &[b.join("other.txt")]);
    finish(cx, &ws);
    assert_eq!(names_in(&a), ["docs", "notes.txt", "other.txt", "x.txt"]);
    assert!(names_in(&a.join("docs")).is_empty());
    let second = below(cx, 1);
    drop_at(cx, window, second, &[b.join("second.txt")]);
    finish(cx, &ws);
    assert_eq!(names_in(&a.join("docs")), ["second.txt"]);
}
