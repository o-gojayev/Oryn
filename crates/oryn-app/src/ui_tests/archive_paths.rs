use super::*;

fn row_list(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> {
    let mut names = row_names(cx, ws);
    names.sort();
    names
}

#[gpui_kit::test]
fn a_zip_under_a_folder_with_a_dotted_capital_i_opens_and_its_file_copies_out(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let trip = a.join("\u{130}stanbul");
    std::fs::create_dir(&trip).unwrap();
    make_zip(&trip.join("trip.zip"));
    let (window, ws) = open(cx, &trip, &b);

    double_click(cx, window, "row-trip.zip");
    assert_eq!(pane_path(cx, &ws, 0), trip.join("trip.zip"));
    assert_eq!(row_list(cx, &ws), ["docs", "top.txt"]);

    cursor_to(cx, &ws, "top.txt");
    send(cx, window, crate::actions::CopyToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(b.join("top.txt")).unwrap(), "top");
}

#[gpui_kit::test]
fn a_real_folder_named_like_a_zip_is_a_folder_and_its_files_copy(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let photos = a.join("photos.zip");
    std::fs::create_dir(&photos).unwrap();
    std::fs::write(photos.join("beach.txt"), "sand").unwrap();
    let (window, ws) = open(cx, &a, &b);

    double_click(cx, window, "row-photos.zip");
    assert_eq!(pane_path(cx, &ws, 0), photos);
    assert_eq!(row_list(cx, &ws), ["beach.txt"]);

    cursor_to(cx, &ws, "beach.txt");
    send(cx, window, crate::actions::CopyToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(b.join("beach.txt")).unwrap(),
        "sand"
    );
    assert_eq!(
        std::fs::read_to_string(photos.join("beach.txt")).unwrap(),
        "sand"
    );
}
