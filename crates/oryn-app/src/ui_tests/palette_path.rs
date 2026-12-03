use super::*;
use crate::actions::OpenPalette;

fn enter_in_palette(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    text: &str,
) {
    send(cx, window, OpenPalette);
    VisualTestContext::from_window(window, cx).simulate_input(text);
    cx.update_window(window, |_, w, cx| {
        ws.update(cx, |ws, cx| ws.run_palette_for_test(w, cx))
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn enter_on_a_missing_path_in_the_palette_says_the_folder_does_not_exist(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let missing = tmp.path().join("missing");
    let (window, ws) = open(cx, &a, &b);
    enter_in_palette(cx, window, &ws, &missing.to_string_lossy());
    assert_eq!(pane_path(cx, &ws, 0), a);
    assert_eq!(
        pane_notice(cx, &ws).as_deref(),
        Some("That folder doesn't exist.")
    );
}

#[gpui_kit::test]
fn enter_on_a_file_path_in_the_palette_reveals_the_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let sub = a.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("target.txt"), "t").unwrap();
    let (window, ws) = open(cx, &a, &b);
    enter_in_palette(cx, window, &ws, &sub.join("target.txt").to_string_lossy());
    assert_eq!(pane_path(cx, &ws, 0), sub);
    assert_eq!(cursor_name(cx, &ws), "target.txt");
}
