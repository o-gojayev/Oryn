use super::*;
use std::time::Duration;

fn visit_folders(
    cx: &mut TestAppContext,
    ws: &Entity<Workspace>,
    a: &Path,
    count: usize,
) -> Vec<PathBuf> {
    let folders: Vec<PathBuf> = (1..=count).map(|i| a.join(format!("f{i}"))).collect();
    for dir in &folders {
        std::fs::create_dir_all(dir).unwrap();
        navigate_pane(cx, ws, 0, dir.clone());
    }
    folders
}

fn right_click(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) {
    let at = bounds_of(cx, window, sel).center();
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    v.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    v.run_until_parked();
}

fn menu_rows(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<(String, String, bool)> {
    cx.update(|cx| ws.read(cx).menu_folders())
}

fn names(rows: &[(String, String, bool)]) -> Vec<&str> {
    rows.iter().map(|r| r.0.as_str()).collect()
}

fn lists(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> (Vec<PathBuf>, Vec<PathBuf>) {
    cx.update(|cx| {
        let pane = ws.read(cx).pane_at(0);
        let pane = pane.read(cx);
        (pane.back_list(), pane.forward_list())
    })
}

fn picker(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<(PathBuf, bool)> {
    cx.update(|cx| ws.read(cx).history_picker())
        .expect("the history picker is open")
}

fn keys(cx: &mut TestAppContext, window: AnyWindowHandle, keystrokes: &str) {
    VisualTestContext::from_window(window, cx).simulate_keystrokes(keystrokes);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_back_list_shows_folders_newest_first_and_choosing_one_jumps_there(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let f = visit_folders(cx, &ws, &a, 5);

    right_click(cx, window, "tool-back");
    let rows = menu_rows(cx, &ws);
    assert_eq!(
        names(&rows),
        [
            "f4",
            "f3",
            "f2",
            "f1",
            a.file_name().unwrap().to_str().unwrap()
        ]
    );
    assert_eq!(rows[0].1, a.display().to_string());
    assert!(rows.iter().all(|r| !r.2));
    bounds_of(cx, window, "history-row-4");

    click(cx, window, "history-row-2");
    assert!(overlays(cx, &ws).is_empty());
    assert_eq!(pane_path(cx, &ws, 0), f[1]);
    let (back, forward) = lists(cx, &ws);
    assert_eq!(back, [f[0].clone(), a.clone()]);
    assert_eq!(forward, [f[2].clone(), f[3].clone(), f[4].clone()]);
}

#[gpui_kit::test]
fn the_forward_list_shows_the_skipped_folders_and_choosing_one_moves_forward(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let f = visit_folders(cx, &ws, &a, 5);
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.go_back_steps(3, cx))
    });
    cx.run_until_parked();
    assert_eq!(pane_path(cx, &ws, 0), f[1]);

    right_click(cx, window, "tool-forward");
    assert_eq!(names(&menu_rows(cx, &ws)), ["f3", "f4", "f5"]);
    click(cx, window, "history-row-1");
    assert_eq!(pane_path(cx, &ws, 0), f[3]);
    let (back, forward) = lists(cx, &ws);
    assert_eq!(back[..3], [f[2].clone(), f[1].clone(), f[0].clone()]);
    assert_eq!(forward, [f[4].clone()]);
}

#[gpui_kit::test]
fn a_folder_deleted_on_disk_is_dimmed_and_cannot_be_chosen(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let f = visit_folders(cx, &ws, &a, 4);
    std::fs::remove_dir(&f[1]).unwrap();

    right_click(cx, window, "tool-back");
    let flags: Vec<bool> = menu_rows(cx, &ws).iter().map(|r| r.2).collect();
    assert_eq!(flags, [false, true, false, false]);
    bounds_of(cx, window, "history-row-0");
    bounds_of(cx, window, "history-missing-1");

    click(cx, window, "history-missing-1");
    assert_eq!(overlays(cx, &ws), ["menu"]);
    assert_eq!(pane_path(cx, &ws, 0), f[3]);

    keys(cx, window, "down down");
    assert_eq!(cx.update(|cx| ws.read(cx).menu_selected()), Some(2));
    keys(cx, window, "enter");
    assert_eq!(pane_path(cx, &ws, 0), f[0]);
}

#[gpui_kit::test]
fn a_menu_row_can_be_picked_with_the_keyboard_and_the_menu_lists_at_most_15(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let f = visit_folders(cx, &ws, &a, 17);

    right_click(cx, window, "tool-back");
    let rows = menu_rows(cx, &ws);
    assert_eq!(rows.len(), 15);
    assert_eq!(rows[0].0, "f16");
    assert_eq!(rows[14].0, "f2");
    keys(cx, window, "down down enter");
    assert_eq!(pane_path(cx, &ws, 0), f[14]);
}

#[gpui_kit::test]
fn right_clicking_a_button_with_no_history_opens_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    right_click(cx, window, "tool-back");
    right_click(cx, window, "tool-forward");
    assert!(overlays(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn holding_the_button_opens_the_list_and_a_short_click_still_goes_back(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let f = visit_folders(cx, &ws, &a, 3);
    let at = bounds_of(cx, window, "tool-back").center();

    {
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        v.executor().advance_clock(Duration::from_millis(600));
        v.run_until_parked();
    }
    assert_eq!(overlays(cx, &ws), ["menu"]);
    assert_eq!(
        names(&menu_rows(cx, &ws)),
        ["f2", "f1", a.file_name().unwrap().to_str().unwrap()]
    );
    VisualTestContext::from_window(window, cx).simulate_mouse_up(
        at,
        MouseButton::Left,
        Modifiers::none(),
    );
    keys(cx, window, "escape");
    assert!(overlays(cx, &ws).is_empty());
    assert_eq!(pane_path(cx, &ws, 0), f[2]);

    click(cx, window, "tool-back");
    cx.executor().advance_clock(Duration::from_millis(600));
    cx.run_until_parked();
    assert!(overlays(cx, &ws).is_empty());
    assert_eq!(pane_path(cx, &ws, 0), f[1]);

    {
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        v.simulate_mouse_up(
            gpui_kit::point(gpui_kit::px(1.0), gpui_kit::px(1.0)),
            MouseButton::Left,
            Modifiers::none(),
        );
        v.executor().advance_clock(Duration::from_millis(600));
        v.run_until_parked();
    }
    assert!(overlays(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn the_palette_lists_the_same_back_and_forward_folders_and_goes_there(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let f = visit_folders(cx, &ws, &a, 5);

    run_command(cx, window, "Go Back To\u{2026}");
    assert_eq!(overlays(cx, &ws), ["palette"]);
    let rows = picker(cx, &ws);
    assert_eq!(
        rows,
        [
            (f[3].clone(), false),
            (f[2].clone(), false),
            (f[1].clone(), false),
            (f[0].clone(), false),
            (a.clone(), false)
        ]
    );
    bounds_of(cx, window, "history-row-4");
    keys(cx, window, "down down enter");
    assert!(overlays(cx, &ws).is_empty());
    assert_eq!(pane_path(cx, &ws, 0), f[1]);

    run_command(cx, window, "Go Forward To\u{2026}");
    assert_eq!(
        picker(cx, &ws),
        [
            (f[2].clone(), false),
            (f[3].clone(), false),
            (f[4].clone(), false)
        ]
    );
    click(cx, window, "history-row-2");
    assert_eq!(pane_path(cx, &ws, 0), f[4]);
}

#[gpui_kit::test]
fn the_palette_marks_a_missing_folder_and_will_not_choose_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let f = visit_folders(cx, &ws, &a, 3);
    std::fs::remove_dir(&f[0]).unwrap();

    run_command(cx, window, "Go Back To\u{2026}");
    assert_eq!(picker(cx, &ws)[1], (f[0].clone(), true));
    bounds_of(cx, window, "history-missing-1");
    keys(cx, window, "down enter");
    assert_eq!(overlays(cx, &ws), ["palette"]);
    assert_eq!(pane_path(cx, &ws, 0), f[2]);
    click(cx, window, "history-missing-1");
    assert_eq!(overlays(cx, &ws), ["palette"]);
    assert_eq!(pane_path(cx, &ws, 0), f[2]);
}

#[gpui_kit::test]
fn the_palette_with_no_history_shows_an_empty_list_and_enter_does_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);

    run_command(cx, window, "Go Forward To\u{2026}");
    assert!(picker(cx, &ws).is_empty());
    keys(cx, window, "down enter");
    assert_eq!(overlays(cx, &ws), ["palette"]);
    keys(cx, window, "x");
    assert!(picker(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn the_palette_list_is_capped_at_15(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let f = visit_folders(cx, &ws, &a, 18);

    run_command(cx, window, "Go Back To\u{2026}");
    let rows = picker(cx, &ws);
    assert_eq!(rows.len(), 15);
    assert_eq!(rows[0].0, f[16]);
    assert_eq!(rows[14].0, f[2]);
}

#[gpui_kit::test]
fn the_forward_button_steps_forward_and_out_of_range_steps_do_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let f = visit_folders(cx, &ws, &a, 3);
    click(cx, window, "tool-back");
    click(cx, window, "tool-back");
    assert_eq!(pane_path(cx, &ws, 0), f[0]);
    click(cx, window, "tool-forward");
    assert_eq!(pane_path(cx, &ws, 0), f[1]);

    cx.update(|cx| {
        ws.read(cx).pane_at(0).update(cx, |p, cx| {
            p.go_back_steps(9, cx);
            p.go_forward_steps(0, cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(pane_path(cx, &ws, 0), f[1]);
    let (back, forward) = lists(cx, &ws);
    assert_eq!(back, [f[0].clone(), a.clone()]);
    assert_eq!(forward, [f[2].clone()]);
}

#[gpui_kit::test]
fn hovering_a_row_selects_it_and_a_missing_row_is_not_selected(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let f = visit_folders(cx, &ws, &a, 4);
    std::fs::remove_dir(&f[1]).unwrap();

    send(cx, window, crate::actions::OpenContextMenu);
    assert!(menu_rows(cx, &ws).is_empty());
    keys(cx, window, "escape");

    right_click(cx, window, "tool-back");
    for sel in ["history-row-2", "history-row-2", "history-missing-1"] {
        let at = bounds_of(cx, window, sel).center();
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_move(at, None, Modifiers::none());
        v.run_until_parked();
    }
    assert_eq!(cx.update(|cx| ws.read(cx).menu_selected()), Some(2));
}

#[gpui_kit::test]
fn the_context_menu_writes_shift_the_way_the_system_does(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    right_click(cx, window, "row-notes.txt");
    let keys = cx.update(|cx| ws.read(cx).menu_item_keys(cx));
    let shift = ["Shift+", "\u{21e7}"][cfg!(target_os = "macos") as usize];
    for (label, key) in [
        ("Duplicate", "F5"),
        ("Delete Permanently", "Del"),
        ("New File", "F7"),
    ] {
        let want = (label.to_string(), format!("{shift}{key}"));
        assert!(keys.contains(&want), "{want:?} in {keys:?}");
    }
}
