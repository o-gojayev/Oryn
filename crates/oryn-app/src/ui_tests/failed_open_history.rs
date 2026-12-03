use super::*;
use crate::actions::{GoBack, GoForward};

fn history(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> (Vec<PathBuf>, Vec<PathBuf>) {
    cx.update(|cx| {
        let pane = ws.read(cx).pane_at(0);
        let p = pane.read(cx);
        (p.back_list(), p.forward_list())
    })
}

#[gpui_kit::test]
fn a_folder_that_fails_to_open_leaves_back_and_forward_alone(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let missing = tmp.path().join("gone");
    let (window, ws) = open(cx, &a, &b);
    settle(cx, &ws, 0);
    navigate_pane(cx, &ws, 0, b.clone());
    send(cx, window, GoBack);
    settle(cx, &ws, 0);
    assert_eq!(history(cx, &ws), (vec![], vec![b.clone()]));
    navigate_pane(cx, &ws, 0, missing);
    assert_eq!(history(cx, &ws), (vec![], vec![b.clone()]));
    send(cx, window, GoForward);
    settle(cx, &ws, 0);
    assert_eq!(
        cx.update(|cx| ws.read(cx).pane_at(0).read(cx).path.clone()),
        b
    );
}

#[gpui_kit::test]
fn a_first_folder_that_is_missing_shows_its_error_with_no_history(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, _a, b) = dirs();
    let (_window, ws) = open(cx, &tmp.path().join("gone"), &b);
    settle(cx, &ws, 0);
    let error = cx.update(|cx| ws.read(cx).pane_at(0).read(cx).error.clone());
    assert!(error.is_some_and(|e| e.starts_with("Can't open this folder")));
    assert_eq!(history(cx, &ws), (vec![], vec![]));
}
