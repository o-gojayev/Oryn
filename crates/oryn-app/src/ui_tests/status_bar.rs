use super::*;

fn status(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String {
    cx.update(|cx| ws.read(cx).status_text(cx))
}

fn resize(cx: &mut TestAppContext, window: AnyWindowHandle, width: f32) {
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(width), px(900.0)));
    frame(cx, window);
}

fn long_path_dir(a: &Path) -> PathBuf {
    let mut deep = a.to_path_buf();
    for _ in 0..8 {
        deep = deep.join("a-folder-with-a-long-name-for-the-status-bar");
    }
    std::fs::create_dir_all(&deep).unwrap();
    deep
}

#[gpui_kit::test]
fn one_item_in_a_folder_says_one_item(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (_window, ws) = open(cx, &a, &b);
    assert_eq!(status(cx, &ws), "1 item \u{2014} 5 B");
}

#[gpui_kit::test]
fn one_item_left_by_a_type_filter_says_one_item(cx: &mut TestAppContext) {
    let _serial = serial();
    super::type_chips::show_type_row();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::TogglePanes);
    click(cx, window, "chip-documents");
    assert_eq!(status(cx, &ws), "1 item \u{2014} 5 B");
}

#[gpui_kit::test]
fn a_long_message_is_cut_before_the_terminal_button_in_two_window_sizes(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let long = "Moving to Trash failed for a very long file name that keeps going. ".repeat(6);
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.report(long, cx))
    });
    for width in [1440.0, 900.0] {
        resize(cx, window, width);
        let left = bounds_of(cx, window, "status-left");
        let term = bounds_of(cx, window, "status-term");
        assert!(
            left.right() <= term.left(),
            "the message runs over the Terminal button at {width} px: {left:?} {term:?}"
        );
        assert!(
            term.right() <= px(width),
            "{term:?} is off screen at {width} px"
        );
    }
}

#[gpui_kit::test]
fn a_long_path_is_cut_and_the_terminal_button_keeps_its_size(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let deep = long_path_dir(&a);
    let (window, _ws) = open(cx, &deep, &b);
    let wide = bounds_of(cx, window, "status-term").size.width;
    resize(cx, window, 900.0);
    let term = bounds_of(cx, window, "status-term");
    let path = bounds_of(cx, window, "status-path");
    assert_eq!(
        term.size.width, wide,
        "the Terminal button changed its size"
    );
    assert!(
        term.right() <= path.left(),
        "the path runs over the Terminal button: {path:?} {term:?}"
    );
    assert!(
        path.right() <= px(900.0 - 18.0),
        "the path runs off the right edge: {path:?}"
    );
}

#[gpui_kit::test]
fn a_failed_copy_says_how_many_failed_and_the_reasons_stay_in_the_list(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    tree_of(&a, "tree", &["x.txt", "y.txt", "z.txt"]);
    std::fs::create_dir_all(b.join("tree/y.txt")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    start_copy(cx, window, &ws, "tree");
    cx.run_until_parked();
    assert_eq!(status(cx, &ws), "Copied 0 items. 1 failed.");
    assert_eq!(failed_lines(cx, &ws).map(|l| l.len()), Some(1));
}
