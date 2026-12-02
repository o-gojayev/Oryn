use super::*;
use crate::actions::{CloseTab, NewTab, ReopenClosedTab};
use oryn_core::ui::arrange::ViewMode;

struct Tree {
    _tmp: tempfile::TempDir,
    a: PathBuf,
    b: PathBuf,
    f1: PathBuf,
    f2: PathBuf,
    sub: PathBuf,
    f3: PathBuf,
}

fn tree() -> Tree {
    let (tmp, a, b) = dirs();
    let f1 = tmp.path().join("f1");
    let f2 = tmp.path().join("f2");
    let sub = f2.join("sub");
    let f3 = tmp.path().join("f3");
    for dir in [&f1, &sub, &f3] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(sub.join("x.txt"), "x").unwrap();
    std::fs::write(sub.join("y.txt"), "y").unwrap();
    Tree {
        _tmp: tmp,
        a,
        b,
        f1,
        f2,
        sub,
        f3,
    }
}

fn paths(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<PathBuf> {
    cx.update(|cx| ws.read(cx).tab_paths(0, cx))
}

fn tab_index(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> usize {
    cx.update(|cx| ws.read(cx).tab_index(0))
}

fn new_tab_at(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    path: &Path,
) {
    send(cx, window, NewTab);
    navigate_pane(cx, ws, 0, path.to_path_buf());
}

fn three_tabs(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>, t: &Tree) {
    navigate_pane(cx, ws, 0, t.f1.clone());
    new_tab_at(cx, window, ws, &t.f2);
    navigate_pane(cx, ws, 0, t.sub.clone());
    cursor_to(cx, ws, "y.txt");
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.set_view(ViewMode::Grid, cx))
    });
    new_tab_at(cx, window, ws, &t.f3);
    assert_eq!(paths(cx, ws), [t.f1.clone(), t.sub.clone(), t.f3.clone()]);
}

fn reopen(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>) {
    run_command(cx, window, "Reopen Closed Tab");
    settle(cx, ws, 0);
}

#[gpui_kit::test]
fn two_closed_tabs_come_back_newest_first_in_their_old_places(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    let (window, ws) = open(cx, &t.a, &t.b);
    three_tabs(cx, window, &ws, &t);

    send(cx, window, CloseTab);
    send(cx, window, CloseTab);
    assert_eq!(paths(cx, &ws), std::slice::from_ref(&t.f1));

    reopen(cx, window, &ws);
    assert_eq!(paths(cx, &ws), [t.f1.clone(), t.sub.clone()]);
    assert_eq!(tab_index(cx, &ws), 1);
    reopen(cx, window, &ws);
    assert_eq!(paths(cx, &ws), [t.f1.clone(), t.sub.clone(), t.f3.clone()]);
    assert_eq!(tab_index(cx, &ws), 2);
}

#[gpui_kit::test]
fn a_reopened_tab_keeps_its_history_view_and_cursor(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    let (window, ws) = open(cx, &t.a, &t.b);
    three_tabs(cx, window, &ws, &t);
    send(cx, window, CloseTab);
    send(cx, window, CloseTab);
    reopen(cx, window, &ws);

    let pane = cx.update(|cx| ws.read(cx).pane_at(0));
    cx.update(|cx| {
        let p = pane.read(cx);
        assert_eq!(p.view, ViewMode::Grid);
        assert_eq!(p.cursor_entry().unwrap().0, "y.txt");
        assert!(p.can_go_back());
        assert!(!p.can_go_forward());
    });
    cx.update(|cx| pane.update(cx, |p, cx| p.go_back(cx)));
    settle(cx, &ws, 0);
    assert_eq!(pane_path(cx, &ws, 0), t.f2);
    cx.update(|cx| pane.update(cx, |p, cx| p.go_back(cx)));
    settle(cx, &ws, 0);
    assert_eq!(pane_path(cx, &ws, 0), t.f1);
}

#[gpui_kit::test]
fn a_tab_whose_folder_is_gone_reopens_at_the_nearest_parent(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    let (window, ws) = open(cx, &t.a, &t.b);
    let gone = t.f3.join("one").join("two");
    std::fs::create_dir_all(&gone).unwrap();
    new_tab_at(cx, window, &ws, &gone);
    send(cx, window, CloseTab);
    std::fs::remove_dir_all(&t.f3).unwrap();

    reopen(cx, window, &ws);
    assert_eq!(paths(cx, &ws), [t.a.clone(), t.f3.parent().unwrap().into()]);
}

#[gpui_kit::test]
fn reopening_with_nothing_closed_does_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    let (window, ws) = open(cx, &t.a, &t.b);
    send(cx, window, ReopenClosedTab);
    assert_eq!(paths(cx, &ws), std::slice::from_ref(&t.a));
}

#[gpui_kit::test]
fn the_shortcut_reopens_a_closed_tab(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    let (window, ws) = open(cx, &t.a, &t.b);
    new_tab_at(cx, window, &ws, &t.f1);
    send(cx, window, CloseTab);
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_keystrokes(crate::actions::sec("shift-t"));
    settle(cx, &ws, 0);
    assert_eq!(paths(cx, &ws), [t.a.clone(), t.f1.clone()]);
}

#[gpui_kit::test]
fn a_full_list_keeps_twenty_tabs_and_drops_the_oldest(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    let (window, ws) = open(cx, &t.a, &t.b);
    for _ in 0..22 {
        send(cx, window, NewTab);
        send(cx, window, CloseTab);
    }
    let saved = oryn_core::closed_tabs::ClosedTabs::load_from(&data_dir().join("closed_tabs.json"));
    assert_eq!(saved.left.len(), 20);
    assert!(saved.right.is_empty());
    assert_eq!(saved.left[0].index, 1);
    for _ in 0..20 {
        send(cx, window, ReopenClosedTab);
    }
    cx.run_until_parked();
    assert_eq!(paths(cx, &ws).len(), 21);
    send(cx, window, ReopenClosedTab);
    assert_eq!(paths(cx, &ws).len(), 21);
}

#[gpui_kit::test]
fn the_closed_list_survives_a_restart(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    let (window, ws) = open(cx, &t.a, &t.b);
    three_tabs(cx, window, &ws, &t);
    send(cx, window, CloseTab);
    send(cx, window, CloseTab);
    drop(ws);

    let (window, ws) = open(cx, &t.a, &t.b);
    reopen(cx, window, &ws);
    reopen(cx, window, &ws);
    assert_eq!(paths(cx, &ws), [t.a.clone(), t.sub.clone(), t.f3.clone()]);
}

#[gpui_kit::test]
fn each_pane_reopens_only_its_own_tabs(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    let (window, ws) = open(cx, &t.a, &t.b);
    send(cx, window, crate::actions::SwitchPane);
    send(cx, window, NewTab);
    navigate_pane(cx, &ws, 1, t.f1.clone());
    send(cx, window, CloseTab);
    send(cx, window, crate::actions::SwitchPane);
    send(cx, window, ReopenClosedTab);
    assert_eq!(paths(cx, &ws), std::slice::from_ref(&t.a));

    send(cx, window, crate::actions::SwitchPane);
    reopen(cx, window, &ws);
    let right = cx.update(|cx| ws.read(cx).tab_paths(1, cx));
    assert_eq!(right, [t.b.clone(), t.f1.clone()]);
}
