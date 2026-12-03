use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::pane::OutgoingDrag;
use gpui_kit::{ExternalPaths, FileDropEvent};
use oryn_core::drag_out::Outcome;

type Seen = Rc<RefCell<Vec<(Vec<PathBuf>, bool, bool)>>>;

const NOT_HANDED: &str = "Can't hand these files to another program.";

fn folder_with_files() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    std::fs::write(a.join("x.txt"), "x").unwrap();
    std::fs::write(a.join("y.txt"), "y").unwrap();
    std::fs::create_dir_all(a.join("docs")).unwrap();
    std::fs::write(b.join("other.txt"), "other").unwrap();
    (tmp, a, b)
}

fn outside() -> Point<gpui_kit::Pixels> {
    Point::new(px(-1.0), px(20.0))
}

fn grab_and_leave(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) {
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
    v.simulate_mouse_move(outside(), MouseButton::Left, Modifiers::none());
    v.run_until_parked();
}

fn grab_and_drop_on(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    sel: &'static str,
    onto: &'static str,
) {
    let from = bounds_of(cx, window, sel).center();
    let to = bounds_of(cx, window, onto).center();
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
    v.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    v.simulate_event(MouseUpEvent {
        position: to,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 1,
    });
    v.run_until_parked();
}

fn dragging(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| cx.has_active_drag())
}

fn own_drag(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| cx.has_global::<OutgoingDrag>())
}

fn set_view(cx: &mut TestAppContext, ws: &Entity<Workspace>, view: ViewMode) {
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.set_view(view, cx))
    });
    cx.run_until_parked();
}

pub(super) fn system_loop(
    cx: &mut TestAppContext,
    ws: &Entity<Workspace>,
    outcome: Outcome,
    during: impl Fn(&mut TestAppContext) + 'static,
) -> Seen {
    let seen: Seen = Rc::default();
    let record = seen.clone();
    let probe = cx.clone();
    cx.update(|cx| {
        ws.update(cx, |w, _| {
            w.drag_out = Some(Rc::new(move |paths: &[PathBuf]| {
                let mut cx = probe.clone();
                let own = own_drag(&mut cx);
                let held = dragging(&mut cx);
                record.borrow_mut().push((paths.to_vec(), own, held));
                during(&mut cx);
                outcome
            }));
        })
    });
    seen
}

fn drop_on_own_window(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    at: Point<gpui_kit::Pixels>,
    reported: PathBuf,
) {
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_event(FileDropEvent::Entered {
        position: at,
        paths: ExternalPaths([reported].into_iter().collect()),
    });
    v.simulate_event(FileDropEvent::Submit { position: at });
    v.run_until_parked();
}

fn carried(
    cx: &mut TestAppContext,
    ws: &Entity<Workspace>,
    window: AnyWindowHandle,
    sel: &'static str,
) -> Vec<PathBuf> {
    let seen = system_loop(cx, ws, Outcome::Dropped, |_| {});
    grab_and_leave(cx, window, sel);
    let calls = seen.borrow().clone();
    calls.into_iter().flat_map(|call| call.0).collect()
}

fn finish_jobs(cx: &mut TestAppContext, ws: &Entity<Workspace>) {
    let idle = (0..1000).any(|_| {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
        cx.update(|cx| ws.read(cx).running_for_test()) == 0
            && cx.update(|cx| ws.read(cx).waiting_for_test()).is_empty()
    });
    assert!(idle, "the job never finished");
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[gpui_kit::test]
fn a_list_row_carries_its_real_path_out_of_the_window(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    assert_eq!(
        carried(cx, &ws, window, "row-notes.txt"),
        [a.join("notes.txt")]
    );
    assert!(a.join("notes.txt").exists());
}

#[gpui_kit::test]
fn a_grid_tile_carries_its_real_path_out_of_the_window(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    set_view(cx, &ws, ViewMode::Grid);
    frame(cx, window);
    assert_eq!(
        carried(cx, &ws, window, "row-notes.txt"),
        [a.join("notes.txt")]
    );
}

#[gpui_kit::test]
fn a_column_row_carries_its_real_path_out_of_the_window(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    set_view(cx, &ws, ViewMode::Columns);
    let row = (0..8)
        .map(|ci| leak(format!("col-{ci}-notes.txt")))
        .find(|sel| {
            frame(cx, window);
            VisualTestContext::from_window(window, cx)
                .debug_bounds(sel)
                .is_some()
        })
        .expect("the column row is on screen");
    assert_eq!(carried(cx, &ws, window, row), [a.join("notes.txt")]);
}

#[gpui_kit::test]
fn a_row_in_the_selection_carries_the_whole_selection_out(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::ToggleMark);
    send(cx, window, crate::actions::ToggleMark);
    assert_eq!(marked(cx, &ws), ["notes.txt", "x.txt"]);
    assert_eq!(
        carried(cx, &ws, window, "row-x.txt"),
        [a.join("notes.txt"), a.join("x.txt")]
    );
}

#[gpui_kit::test]
fn a_row_outside_the_selection_carries_only_itself(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::ToggleMark);
    send(cx, window, crate::actions::ToggleMark);
    assert_eq!(carried(cx, &ws, window, "row-y.txt"), [a.join("y.txt")]);
}

#[gpui_kit::test]
fn the_parent_row_cannot_be_dragged_out(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, a.join("docs"));
    assert!(carried(cx, &ws, window, "row-..").is_empty());
    assert!(!dragging(cx));
}

#[gpui_kit::test]
fn a_local_file_and_a_folder_are_offered_to_the_system_as_they_are(_: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, _b) = folder_with_files();
    let offered = |path: PathBuf, is_dir: bool| {
        let gpui_kit::ExternalDragPayload::Files(files) =
            crate::pane::DragItem::of(&path, is_dir).offered().unwrap();
        files.entries().to_vec()
    };
    assert_eq!(
        offered(a.join("notes.txt"), false),
        [(a.join("notes.txt"), false)]
    );
    assert_eq!(offered(a.join("docs"), true), [(a.join("docs"), true)]);
}

#[gpui_kit::test]
fn a_member_of_an_archive_is_not_offered_to_the_system(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::CompressZip);
    finish_jobs(cx, &ws);
    let member = a.join("notes.zip").join("notes.txt");
    assert!(
        crate::pane::DragItem::of(&member, false)
            .offered()
            .is_none()
    );
}

fn release_outside(cx: &mut TestAppContext, window: AnyWindowHandle) {
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_event(MouseUpEvent {
        position: outside(),
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 1,
    });
    v.run_until_parked();
}

#[gpui_kit::test]
fn leaving_the_window_without_a_system_loop_of_our_own_leaves_the_drag_to_gpui(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    for view in [ViewMode::List, ViewMode::Grid, ViewMode::Columns] {
        set_view(cx, &ws, view);
        frame(cx, window);
        let row = (0..8)
            .flat_map(|ci| [leak(format!("col-{ci}-x.txt")), "row-x.txt"])
            .find(|sel| {
                frame(cx, window);
                VisualTestContext::from_window(window, cx)
                    .debug_bounds(sel)
                    .is_some()
            })
            .expect("the row is on screen");
        grab_and_leave(cx, window, row);
        assert!(dragging(cx));
        assert!(!own_drag(cx));
        release_outside(cx, window);
        assert!(!dragging(cx));
    }
    assert_eq!(pane_notice(cx, &ws), None);
}

#[gpui_kit::test]
fn dropping_back_on_a_grid_folder_during_the_system_drag_copies_into_that_folder(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    set_view(cx, &ws, ViewMode::Grid);
    frame(cx, window);
    let target = bounds_of(cx, window, "row-docs").center();
    let reported = b.join("notes.txt");
    system_loop(cx, &ws, Outcome::Dropped, move |cx| {
        drop_on_own_window(cx, window, target, reported.clone());
    });
    grab_and_leave(cx, window, "row-notes.txt");
    finish_jobs(cx, &ws);
    assert!(a.join("docs/notes.txt").exists());
    assert!(a.join("notes.txt").exists());
}

#[gpui_kit::test]
fn a_drag_that_stays_in_the_window_still_copies_onto_a_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    let seen = system_loop(cx, &ws, Outcome::Dropped, |_| {});
    grab_and_drop_on(cx, window, "row-notes.txt", "row-docs");
    finish_jobs(cx, &ws);
    assert!(seen.borrow().is_empty());
    assert!(a.join("docs/notes.txt").exists());
    assert!(a.join("notes.txt").exists());
}

#[gpui_kit::test]
fn leaving_the_window_runs_the_system_drag_with_the_real_paths_and_frees_the_gpui_drag(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    let seen = system_loop(cx, &ws, Outcome::Dropped, |_| {});
    grab_and_leave(cx, window, "row-notes.txt");
    assert_eq!(*seen.borrow(), [(vec![a.join("notes.txt")], true, false)]);
    assert!(!dragging(cx));
    assert!(!own_drag(cx));
    assert_eq!(pane_notice(cx, &ws), None);
}

#[gpui_kit::test]
fn the_system_drag_takes_the_whole_selection(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::ToggleMark);
    send(cx, window, crate::actions::ToggleMark);
    let seen = system_loop(cx, &ws, Outcome::Dropped, |_| {});
    grab_and_leave(cx, window, "row-notes.txt");
    assert_eq!(seen.borrow()[0].0, [a.join("notes.txt"), a.join("x.txt")]);
}

#[gpui_kit::test]
fn a_move_that_never_leaves_the_window_does_not_start_the_system_drag(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    let seen = system_loop(cx, &ws, Outcome::Dropped, |_| {});
    let from = bounds_of(cx, window, "row-notes.txt").center();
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
    v.simulate_mouse_move(outside(), None, Modifiers::none());
    v.run_until_parked();
    assert!(seen.borrow().is_empty());
    assert!(dragging(cx));
}

#[gpui_kit::test]
fn nothing_is_offered_from_inside_an_archive_and_the_drag_stays_with_gpui(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::CompressZip);
    finish_jobs(cx, &ws);
    navigate_pane(cx, &ws, 0, a.join("notes.zip"));
    let seen = system_loop(cx, &ws, Outcome::Dropped, |_| {});
    grab_and_leave(cx, window, "row-notes.txt");
    assert!(seen.borrow().is_empty());
    assert!(dragging(cx));
}

#[gpui_kit::test]
fn a_system_drag_that_cannot_start_says_so_and_leaves_nothing_dragged(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    let seen = system_loop(cx, &ws, Outcome::Refused, |_| {});
    grab_and_leave(cx, window, "row-notes.txt");
    assert_eq!(seen.borrow().len(), 1);
    assert_eq!(pane_notice(cx, &ws).as_deref(), Some(NOT_HANDED));
    assert!(!dragging(cx));
    assert!(!own_drag(cx));
}

#[gpui_kit::test]
fn dropping_back_on_a_folder_row_during_the_system_drag_copies_into_that_folder(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    let target = bounds_of(cx, window, "row-docs").center();
    let elsewhere = b.join("notes.txt");
    system_loop(cx, &ws, Outcome::Dropped, move |cx| {
        let window = window;
        drop_on_own_window(cx, window, target, elsewhere.clone());
    });
    grab_and_leave(cx, window, "row-notes.txt");
    finish_jobs(cx, &ws);
    assert_eq!(
        std::fs::read_to_string(a.join("docs/notes.txt")).unwrap(),
        "hello"
    );
    assert!(a.join("notes.txt").exists());
    assert_eq!(dialog_kind_of(cx, &ws), None);
}

#[gpui_kit::test]
fn dropping_back_in_the_folder_it_came_from_changes_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    let before = names_in(&a);
    let empty_space = bounds_of(cx, window, "row-y.txt").center() + Point::new(px(0.0), px(300.0));
    let reported = a.join("notes.txt");
    system_loop(cx, &ws, Outcome::Dropped, move |cx| {
        drop_on_own_window(cx, window, empty_space, reported.clone());
    });
    grab_and_leave(cx, window, "row-notes.txt");
    finish_jobs(cx, &ws);
    assert_eq!(names_in(&a), before);
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(pane_notice(cx, &ws), None);
}

#[gpui_kit::test]
fn dropping_back_on_the_shelf_during_the_system_drag_adds_the_offered_paths(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, "Show or Hide Shelf");
    let shelf = bounds_of(cx, window, "shelf-panel").center();
    system_loop(cx, &ws, Outcome::Dropped, move |cx| {
        drop_on_own_window(cx, window, shelf, PathBuf::from("/nowhere/notes.txt"));
    });
    grab_and_leave(cx, window, "row-notes.txt");
    let shelved = cx.update(|cx| ws.read(cx).shelf_items_for_test());
    assert_eq!(shelved, [a.join("notes.txt")]);
}

#[gpui_kit::test]
fn files_from_another_program_dropped_on_a_folder_row_land_in_that_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    let folder_row = bounds_of(cx, window, "row-docs").center();
    drop_on_own_window(cx, window, folder_row, b.join("other.txt"));
    finish_jobs(cx, &ws);
    assert_eq!(
        std::fs::read_to_string(a.join("docs/other.txt")).unwrap(),
        "other"
    );
    assert!(!a.join("other.txt").exists());
}

#[gpui_kit::test]
fn a_shelf_row_leaving_the_window_runs_the_system_drag_too(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = folder_with_files();
    let (window, ws) = open(cx, &a, &b);
    let shelved = b.join("other.txt");
    cx.update(|cx| ws.update(cx, |w, cx| w.shelf_add(vec![shelved.clone()], cx)));
    run_command(cx, window, "Show or Hide Shelf");
    let seen = system_loop(cx, &ws, Outcome::Dropped, |_| {});
    grab_and_leave(cx, window, "shelf-row-0");
    assert_eq!(*seen.borrow(), [(vec![shelved], true, false)]);
}
