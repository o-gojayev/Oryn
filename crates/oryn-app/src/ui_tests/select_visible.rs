use super::*;

const INVOICES: [&str; 3] = ["invoice-01.pdf", "invoice-02.pdf", "invoice-03.pdf"];
const PHOTOS: [&str; 4] = [
    "photo-01.jpg",
    "photo-02.jpg",
    "photo-03.jpg",
    "photo-04.jpg",
];

fn files() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    for name in INVOICES
        .iter()
        .chain(PHOTOS.iter())
        .chain(["scan.jpg", "notes.txt"].iter())
    {
        std::fs::write(a.join(name), "x").unwrap();
    }
    (tmp, a, b)
}

fn filter(cx: &mut TestAppContext, ws: &Entity<Workspace>, text: &str) {
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.set_filter(text, cx))
    });
}

fn status(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String {
    cx.update(|cx| ws.read(cx).status_text(cx))
}

fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names
}

#[gpui_kit::test]
fn select_all_under_a_text_filter_marks_only_the_rows_shown(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = files();
    let (window, ws) = open(cx, &a, &b);
    filter(cx, &ws, "invoice");
    assert_eq!(row_names(cx, &ws), INVOICES);

    send(cx, window, crate::actions::MarkAll);
    assert_eq!(marked(cx, &ws), INVOICES);
    assert!(status(cx, &ws).starts_with("3 of 3 selected"));

    send(cx, window, crate::actions::MarkAll);
    assert!(marked(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn select_all_marks_every_row_and_a_second_press_clears_them_without_a_filter(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = files();
    let (window, ws) = open(cx, &a, &b);

    send(cx, window, crate::actions::MarkAll);
    assert_eq!(marked(cx, &ws).len(), 9);

    send(cx, window, crate::actions::MarkAll);
    assert!(marked(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn invert_under_a_filter_flips_only_the_rows_shown(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = files();
    let (window, ws) = open(cx, &a, &b);
    filter(cx, &ws, "invoice");

    send(cx, window, crate::actions::InvertSelection);
    assert_eq!(marked(cx, &ws), INVOICES);

    send(cx, window, crate::actions::InvertSelection);
    assert!(marked(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn select_by_mask_under_a_filter_marks_only_the_rows_shown(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = files();
    let (_window, ws) = open(cx, &a, &b);
    filter(cx, &ws, "invoice");

    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.apply_mask("*.jpg", true, cx))
    });
    assert!(marked(cx, &ws).is_empty());

    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .update(cx, |p, cx| p.apply_mask("*", true, cx))
    });
    assert_eq!(marked(cx, &ws), INVOICES);
}

#[gpui_kit::test]
fn select_by_extension_under_a_filter_marks_only_the_rows_shown(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = files();
    let (window, ws) = open(cx, &a, &b);
    filter(cx, &ws, "photo");
    assert_eq!(row_names(cx, &ws), PHOTOS);

    cursor_to(cx, &ws, "photo-01.jpg");
    send(cx, window, crate::actions::SelectByExtension);
    assert_eq!(marked(cx, &ws), PHOTOS);
}

#[gpui_kit::test]
fn marks_made_before_the_filter_stay_and_a_second_select_all_keeps_them(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = files();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "photo-02.jpg");
    send(cx, window, crate::actions::ToggleMark);
    filter(cx, &ws, "invoice");

    send(cx, window, crate::actions::MarkAll);
    assert_eq!(
        marked(cx, &ws),
        [
            "invoice-01.pdf",
            "invoice-02.pdf",
            "invoice-03.pdf",
            "photo-02.jpg"
        ]
    );

    send(cx, window, crate::actions::MarkAll);
    assert_eq!(marked(cx, &ws), ["photo-02.jpg"]);
}

#[gpui_kit::test]
fn select_all_in_flat_view_marks_only_the_rows_shown(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = files();
    std::fs::create_dir(a.join("archive")).unwrap();
    std::fs::write(a.join("archive").join("invoice-09.pdf"), "x").unwrap();
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, "Flat View");
    filter(cx, &ws, "invoice");

    send(cx, window, crate::actions::MarkAll);
    assert_eq!(
        sorted(marked(cx, &ws)),
        [
            "invoice-01.pdf",
            "invoice-02.pdf",
            "invoice-03.pdf",
            "invoice-09.pdf"
        ]
    );
}

#[gpui_kit::test]
fn select_all_in_the_first_column_marks_only_the_rows_shown(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = files();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ViewColumns);
    filter(cx, &ws, "invoice");
    frame(cx, window);

    send(cx, window, crate::actions::MarkAll);
    assert_eq!(marked(cx, &ws), INVOICES);

    send(cx, window, crate::actions::MarkAll);
    assert!(marked(cx, &ws).is_empty());
}

const ALL: [&str; 9] = [
    "invoice-01.pdf",
    "invoice-02.pdf",
    "invoice-03.pdf",
    "notes.txt",
    "photo-01.jpg",
    "photo-02.jpg",
    "photo-03.jpg",
    "photo-04.jpg",
    "scan.jpg",
];

const KEPT: [&str; 6] = [
    "notes.txt",
    "photo-01.jpg",
    "photo-02.jpg",
    "photo-03.jpg",
    "photo-04.jpg",
    "scan.jpg",
];

fn names_in(dir: &Path) -> Vec<String> {
    sorted(
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect(),
    )
}

fn finish(cx: &mut TestAppContext, ws: &Entity<Workspace>) {
    cx.run_until_parked();
    settle(cx, ws, 0);
    settle(cx, ws, 1);
}

#[gpui_kit::test]
fn copy_after_select_all_under_a_filter_copies_only_the_rows_shown(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = files();
    let (window, ws) = open(cx, &a, &b);
    filter(cx, &ws, "invoice");

    send(cx, window, crate::actions::MarkAll);
    send(cx, window, crate::actions::CopyToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    finish(cx, &ws);

    assert_eq!(names_in(&b), INVOICES);
    assert_eq!(names_in(&a), ALL);
}

#[gpui_kit::test]
fn move_after_select_all_under_a_filter_moves_only_the_rows_shown(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = files();
    let (window, ws) = open(cx, &a, &b);
    filter(cx, &ws, "invoice");

    send(cx, window, crate::actions::MarkAll);
    send(cx, window, crate::actions::MoveToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    finish(cx, &ws);

    assert_eq!(names_in(&b), INVOICES);
    assert_eq!(names_in(&a), KEPT);
}

#[gpui_kit::test]
fn delete_after_select_all_under_a_filter_deletes_only_the_rows_shown(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = files();
    let (window, ws) = open(cx, &a, &b);
    filter(cx, &ws, "invoice");

    send(cx, window, crate::actions::MarkAll);
    send(cx, window, crate::actions::DeletePermanently);
    assert!(overlays(cx, &ws).contains(&"dialog"));
    send(cx, window, crate::actions::ConfirmPrompt);
    finish(cx, &ws);

    assert_eq!(names_in(&a), KEPT);
    assert!(names_in(&b).is_empty());
}
