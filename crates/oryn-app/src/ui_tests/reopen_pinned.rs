use super::*;
use crate::actions::{CloseTab, NewTab, PinTab, PrevTab, ReopenClosedTab, UnpinTab};

struct Setup {
    _tmp: tempfile::TempDir,
    a: PathBuf,
    pinned: PathBuf,
    window: AnyWindowHandle,
    ws: Entity<Workspace>,
}

fn pinned_in_front_of_a_closed_tab(cx: &mut TestAppContext) -> Setup {
    let (tmp, a, b) = dirs();
    let pinned = tmp.path().join("pinned");
    std::fs::create_dir_all(&pinned).unwrap();
    let (window, ws) = open(cx, &a, &b);
    settle(cx, &ws, 0);
    send(cx, window, NewTab);
    navigate_pane(cx, &ws, 0, pinned.clone());
    send(cx, window, PrevTab);
    send(cx, window, CloseTab);
    settle(cx, &ws, 0);
    send(cx, window, PinTab);
    settle(cx, &ws, 0);
    Setup {
        _tmp: tmp,
        a,
        pinned,
        window,
        ws,
    }
}

fn tab_paths(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<PathBuf> {
    cx.update(|cx| ws.read(cx).tab_paths(0, cx))
}

fn tab_pins(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<Option<PathBuf>> {
    cx.update(|cx| ws.read(cx).tab_pins(0, cx))
}

#[gpui_kit::test]
fn a_reopened_tab_goes_after_the_pinned_tabs(cx: &mut TestAppContext) {
    let _serial = serial();
    let s = pinned_in_front_of_a_closed_tab(cx);
    send(cx, s.window, ReopenClosedTab);
    settle(cx, &s.ws, 0);
    assert_eq!(tab_paths(cx, &s.ws)[..2], [s.pinned.clone(), s.a.clone()]);
    assert_eq!(tab_pins(cx, &s.ws)[..2], [Some(s.pinned.clone()), None]);
}

#[gpui_kit::test]
fn unpinning_a_tab_after_a_reopen_does_not_crash(cx: &mut TestAppContext) {
    let _serial = serial();
    let s = pinned_in_front_of_a_closed_tab(cx);
    send(cx, s.window, ReopenClosedTab);
    settle(cx, &s.ws, 0);
    send(cx, s.window, PrevTab);
    let active = cx.update(|cx| s.ws.read(cx).tab_index(0));
    assert!(
        tab_pins(cx, &s.ws)[active].is_some(),
        "the active tab is not the pinned one"
    );
    send(cx, s.window, UnpinTab);
    settle(cx, &s.ws, 0);
    assert!(tab_pins(cx, &s.ws).iter().all(Option::is_none));
    assert_eq!(tab_paths(cx, &s.ws)[0], s.pinned);
}
