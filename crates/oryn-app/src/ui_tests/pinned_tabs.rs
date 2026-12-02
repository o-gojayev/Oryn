use super::*;
use crate::actions::{
    BackToPinnedFolder, CloseOtherTabs, CloseTab, CloseTabsToTheRight, NewTab, PinTab, SwitchPane,
    UnpinTab,
};
use oryn_core::pinned_tabs::PinnedTabs;

const TABS: [&str; 6] = ["tab-0", "tab-1", "tab-2", "tab-3", "tab-4", "tab-5"];
const PINNED: [&str; 3] = ["tab-pinned-0", "tab-pinned-1", "tab-pinned-2"];

struct Tree {
    _tmp: tempfile::TempDir,
    a: PathBuf,
    b: PathBuf,
    f: [PathBuf; 5],
}

fn tree() -> Tree {
    let (tmp, a, b) = dirs();
    let f = [1, 2, 3, 4, 5].map(|n| tmp.path().join(format!("f{n}")));
    for dir in &f {
        std::fs::create_dir_all(dir).unwrap();
    }
    Tree { _tmp: tmp, a, b, f }
}

fn paths(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<PathBuf> {
    cx.update(|cx| ws.read(cx).tab_paths(0, cx))
}

fn pins(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<Option<PathBuf>> {
    cx.update(|cx| ws.read(cx).tab_pins(0, cx))
}

fn homes(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<PathBuf> {
    pins(cx, ws).into_iter().flatten().collect()
}

fn saved() -> PinnedTabs {
    PinnedTabs::load_from(&data_dir().join("pinned_tabs.json"))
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

fn right_click(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) {
    let at = bounds_of(cx, window, sel).center();
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    v.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    v.run_until_parked();
}

fn two_pinned_three_open(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    t: &Tree,
) {
    navigate_pane(cx, ws, 0, t.f[0].clone());
    send(cx, window, PinTab);
    new_tab_at(cx, window, ws, &t.f[1]);
    send(cx, window, PinTab);
    for dir in &t.f[2..] {
        new_tab_at(cx, window, ws, dir);
    }
    assert_eq!(
        paths(cx, ws),
        [
            t.f[0].clone(),
            t.f[1].clone(),
            t.f[2].clone(),
            t.f[3].clone(),
            t.f[4].clone()
        ]
    );
}

#[gpui_kit::test]
fn close_other_tabs_keeps_the_pinned_tabs_and_the_current_one_and_a_restart_brings_the_pins_back(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let t = tree();
    let (window, ws) = open(cx, &t.a, &t.b);
    two_pinned_three_open(cx, window, &ws, &t);
    click(cx, window, TABS[3]);

    run_command(cx, window, "Close Other Tabs");
    assert_eq!(
        paths(cx, &ws),
        [t.f[0].clone(), t.f[1].clone(), t.f[3].clone()]
    );
    assert_eq!(homes(cx, &ws), [t.f[0].clone(), t.f[1].clone()]);
    assert_eq!(cx.update(|cx| ws.read(cx).tab_index(0)), 2);

    drop(ws);
    let (_window, ws) = open(cx, &t.a, &t.b);
    assert_eq!(
        paths(cx, &ws),
        [t.f[0].clone(), t.f[1].clone(), t.a.clone()]
    );
    assert_eq!(homes(cx, &ws), [t.f[0].clone(), t.f[1].clone()]);
    assert_eq!(cx.update(|cx| ws.read(cx).tab_index(0)), 2);
}

#[gpui_kit::test]
fn a_pinned_tab_shows_a_short_name_and_no_close_button(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    let long = t.a.join("a_folder_with_a_long_name");
    std::fs::create_dir_all(&long).unwrap();
    let (window, ws) = open(cx, &t.a, &t.b);
    navigate_pane(cx, &ws, 0, long.clone());
    new_tab_at(cx, window, &ws, &t.f[0]);
    send(cx, window, PinTab);
    assert_eq!(pins(cx, &ws), [Some(t.f[0].clone()), None]);
    bounds_of(cx, window, PINNED[0]);
    bounds_of(cx, window, TABS[1]);
    click(cx, window, TABS[1]);
    send(cx, window, PinTab);
    assert_eq!(
        cx.update(|cx| ws.read(cx).tab_paths(0, cx)),
        [t.f[0].clone(), long]
    );
    bounds_of(cx, window, PINNED[1]);
}

#[gpui_kit::test]
fn pinning_moves_the_tab_behind_the_pinned_ones_and_keeps_the_current_tab(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    let (window, ws) = open(cx, &t.a, &t.b);
    new_tab_at(cx, window, &ws, &t.f[0]);
    new_tab_at(cx, window, &ws, &t.f[1]);
    send(cx, window, PinTab);
    assert_eq!(
        paths(cx, &ws),
        [t.f[1].clone(), t.a.clone(), t.f[0].clone()]
    );
    assert_eq!(cx.update(|cx| ws.read(cx).tab_index(0)), 0);

    click(cx, window, TABS[2]);
    send(cx, window, PinTab);
    assert_eq!(
        paths(cx, &ws),
        [t.f[1].clone(), t.f[0].clone(), t.a.clone()]
    );
    assert_eq!(cx.update(|cx| ws.read(cx).tab_index(0)), 1);
    assert_eq!(saved().left, [t.f[1].clone(), t.f[0].clone()]);
    assert!(saved().right.is_empty());

    send(cx, window, PinTab);
    assert_eq!(homes(cx, &ws).len(), 2);
}

#[gpui_kit::test]
fn close_tabs_to_the_right_skips_pinned_tabs(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    let (window, ws) = open(cx, &t.a, &t.b);
    two_pinned_three_open(cx, window, &ws, &t);

    click(cx, window, PINNED[0]);
    run_command(cx, window, "Close Tabs to the Right");
    assert_eq!(paths(cx, &ws), [t.f[0].clone(), t.f[1].clone()]);

    new_tab_at(cx, window, &ws, &t.f[2]);
    new_tab_at(cx, window, &ws, &t.f[3]);
    click(cx, window, TABS[2]);
    send(cx, window, CloseTabsToTheRight);
    assert_eq!(
        paths(cx, &ws),
        [t.f[0].clone(), t.f[1].clone(), t.f[2].clone()]
    );
}

#[gpui_kit::test]
fn close_tab_leaves_a_pinned_tab_alone_and_says_why(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    let (window, ws) = open(cx, &t.a, &t.b);
    new_tab_at(cx, window, &ws, &t.f[0]);
    send(cx, window, PinTab);

    send(cx, window, CloseTab);
    assert_eq!(paths(cx, &ws), [t.f[0].clone(), t.a.clone()]);
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Unpin the tab to close it.")
    );

    send(cx, window, CloseOtherTabs);
    assert_eq!(paths(cx, &ws), [t.f[0].clone()]);
    send(cx, window, CloseTab);
    assert_eq!(paths(cx, &ws), [t.f[0].clone()]);
}

#[gpui_kit::test]
fn unpin_puts_the_tab_in_the_first_unpinned_slot_and_forgets_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    let (window, ws) = open(cx, &t.a, &t.b);
    two_pinned_three_open(cx, window, &ws, &t);

    click(cx, window, PINNED[0]);
    run_command(cx, window, "Unpin Tab");
    assert_eq!(
        paths(cx, &ws),
        [
            t.f[1].clone(),
            t.f[0].clone(),
            t.f[2].clone(),
            t.f[3].clone(),
            t.f[4].clone(),
        ]
    );
    assert_eq!(pins(cx, &ws)[..3], [Some(t.f[1].clone()), None, None]);
    assert_eq!(cx.update(|cx| ws.read(cx).tab_index(0)), 1);
    assert_eq!(saved().left, [t.f[1].clone()]);

    send(cx, window, UnpinTab);
    assert_eq!(paths(cx, &ws).len(), 5);
    assert_eq!(homes(cx, &ws), [t.f[1].clone()]);

    drop(ws);
    let (_window, ws) = open(cx, &t.a, &t.b);
    assert_eq!(paths(cx, &ws), [t.f[1].clone(), t.a.clone()]);
}

#[gpui_kit::test]
fn a_deleted_pinned_folder_opens_its_parent_with_a_notice(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    let (window, ws) = open(cx, &t.a, &t.b);
    let deep = t.f[0].join("one").join("two");
    std::fs::create_dir_all(&deep).unwrap();
    navigate_pane(cx, &ws, 0, deep.clone());
    send(cx, window, PinTab);
    drop(ws);
    std::fs::remove_dir_all(&t.f[0]).unwrap();

    let (_window, ws) = open(cx, &t.a, &t.b);
    let parent = t.f[0].parent().unwrap().to_path_buf();
    assert_eq!(paths(cx, &ws), [parent.clone(), t.a.clone()]);
    assert_eq!(homes(cx, &ws), std::slice::from_ref(&parent));
    assert_eq!(saved().left, std::slice::from_ref(&parent));
    settle(cx, &ws, 0);
    cx.update(|cx| {
        let pane = ws.read(cx).tab_pane(0);
        assert_eq!(
            pane.read(cx).notice.as_deref(),
            Some(
                format!(
                    "\u{201c}{}\u{201d} is gone, opened \u{201c}{}\u{201d}.",
                    deep.display(),
                    parent.display()
                )
                .as_str()
            )
        );
    });
}

#[gpui_kit::test]
fn a_pinned_tab_browses_away_and_back_to_pinned_folder_returns(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    let (window, ws) = open(cx, &t.a, &t.b);
    send(cx, window, BackToPinnedFolder);
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("This tab is not pinned.")
    );

    navigate_pane(cx, &ws, 0, t.f[0].clone());
    run_command(cx, window, "Pin Tab");
    navigate_pane(cx, &ws, 0, t.f[1].clone());
    assert_eq!(homes(cx, &ws), [t.f[0].clone()]);
    assert_eq!(saved().left, [t.f[0].clone()]);

    run_command(cx, window, "Back to Pinned Folder");
    settle(cx, &ws, 0);
    assert_eq!(pane_path(cx, &ws, 0), t.f[0]);

    let back = cx.update(|cx| ws.read(cx).pane_at(0).read(cx).back_list());
    send(cx, window, BackToPinnedFolder);
    settle(cx, &ws, 0);
    assert_eq!(
        cx.update(|cx| ws.read(cx).pane_at(0).read(cx).back_list()),
        back
    );
}

#[gpui_kit::test]
fn the_tab_menu_pins_and_unpins(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    let (window, ws) = open(cx, &t.a, &t.b);
    new_tab_at(cx, window, &ws, &t.f[0]);

    right_click(cx, window, TABS[0]);
    assert_eq!(cx.update(|cx| ws.read(cx).tab_index(0)), 0);
    for label in [
        "Pin Tab",
        "Close Tab",
        "Close Other Tabs",
        "Close Tabs to the Right",
    ] {
        assert!(cx.update(|cx| ws.read(cx).menu_has(label)), "{label}");
    }
    assert!(!cx.update(|cx| ws.read(cx).menu_has("Unpin Tab")));
    click(cx, window, "menu-Pin Tab");
    assert_eq!(homes(cx, &ws), std::slice::from_ref(&t.a));

    right_click(cx, window, PINNED[0]);
    assert!(cx.update(|cx| ws.read(cx).menu_has("Unpin Tab")));
    assert!(!cx.update(|cx| ws.read(cx).menu_has("Pin Tab")));
    click(cx, window, "menu-Unpin Tab");
    assert!(homes(cx, &ws).is_empty());

    right_click(cx, window, TABS[1]);
    click(cx, window, "menu-Close Tabs to the Right");
    assert_eq!(paths(cx, &ws), [t.a.clone(), t.f[0].clone()]);
}

#[gpui_kit::test]
fn each_pane_keeps_its_own_pinned_tabs(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    let (window, ws) = open(cx, &t.a, &t.b);
    send(cx, window, PinTab);
    send(cx, window, SwitchPane);
    send(cx, window, PinTab);
    assert_eq!(saved().left, std::slice::from_ref(&t.a));
    assert_eq!(saved().right, std::slice::from_ref(&t.b));

    drop(ws);
    let (_window, ws) = open(cx, &t.a, &t.b);
    assert_eq!(paths(cx, &ws), [t.a.clone(), t.a.clone()]);
    let right = cx.update(|cx| ws.read(cx).tab_paths(1, cx));
    assert_eq!(right, [t.b.clone(), t.b.clone()]);
}

#[gpui_kit::test]
fn pinning_while_a_folder_loads_pins_where_the_tab_is_going(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    let (window, ws) = open(cx, &t.a, &t.b);
    let release = crate::pane::hold_listing(&t.f[1]);
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.navigate(t.f[1].clone(), cx))
    });
    send(cx, window, PinTab);
    assert_eq!(homes(cx, &ws), [t.f[1].clone()]);
    assert_eq!(saved().left, [t.f[1].clone()]);
    let _ = release.send(());
    settle(cx, &ws, 0);
    assert_eq!(pane_path(cx, &ws, 0), t.f[1]);
}

#[gpui_kit::test]
fn back_to_pinned_folder_replaces_a_navigation_still_loading(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    let (window, ws) = open(cx, &t.a, &t.b);
    navigate_pane(cx, &ws, 0, t.f[0].clone());
    send(cx, window, PinTab);
    let release = crate::pane::hold_listing(&t.f[1]);
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.navigate(t.f[1].clone(), cx))
    });
    send(cx, window, BackToPinnedFolder);
    let _ = release.send(());
    settle(cx, &ws, 0);
    assert_eq!(pane_path(cx, &ws, 0), t.f[0]);
}

#[gpui_kit::test]
fn folders_inside_archives_and_on_servers_cannot_be_pinned(cx: &mut TestAppContext) {
    let _serial = serial();
    let t = tree();
    make_zip(&t.a.join("bundle.zip"));
    let (window, ws) = open(cx, &t.a, &t.b);
    navigate_pane(cx, &ws, 0, t.a.join("bundle.zip").join("docs"));
    send(cx, window, PinTab);
    assert!(homes(cx, &ws).is_empty());
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Only folders on this computer can be pinned.")
    );

    navigate_pane(cx, &ws, 0, t.a.clone());
    cx.update(|cx| {
        ws.read(cx).pane_at(0).update(cx, |p, cx| {
            p.navigate(
                oryn_core::services::remote::mount::remote_path("gone", "/"),
                cx,
            )
        })
    });
    send(cx, window, PinTab);
    assert!(homes(cx, &ws).is_empty());
    assert!(saved().left.is_empty());
}
