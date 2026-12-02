use super::*;
use oryn_core::open_in::set_lookup;

fn word(_paths: &[&Path]) -> Vec<String> {
    vec!["Microsoft Word".to_string()]
}

struct Held;

impl Held {
    fn on() -> Self {
        set_lookup(Some(word));
        Held
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        set_lookup(None);
    }
}

fn type_over(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) {
    VisualTestContext::from_window(window, cx).simulate_input(text);
    cx.run_until_parked();
}

fn only_file(a: &Path, name: &str) {
    std::fs::remove_file(a.join("notes.txt")).unwrap();
    std::fs::write(a.join(name), "hello").unwrap();
}

#[gpui_kit::test]
fn a_copy_that_fails_names_the_program_holding_the_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let _held = Held::on();
    let (_tmp, a, b) = dirs();
    tree_of(&a, "tree", &["x.txt", "y.txt"]);
    std::fs::create_dir_all(b.join("tree/y.txt")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    start_copy(cx, window, &ws, "tree");
    cx.run_until_parked();

    let lines = failed_lines(cx, &ws).expect("the failed list is shown");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].ends_with("y.txt is open in Microsoft Word."),
        "{lines:?}"
    );
}

#[gpui_kit::test]
fn a_move_that_fails_names_the_program_holding_the_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let _held = Held::on();
    let (_tmp, a, b) = dirs();
    only_file(&a, "report.docx");
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "report.docx");
    std::fs::remove_file(a.join("report.docx")).unwrap();
    send(cx, window, crate::actions::MoveToOther);
    dispatch_now(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();

    let lines = failed_lines(cx, &ws).expect("the failed list is shown");
    assert!(
        lines
            .iter()
            .any(|l| l.ends_with("report.docx is open in Microsoft Word.")),
        "{lines:?}"
    );
}

#[gpui_kit::test]
fn a_delete_that_fails_names_the_program_holding_the_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let _held = Held::on();
    let (_tmp, a, b) = dirs();
    only_file(&a, "report.docx");
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "report.docx");
    std::fs::remove_file(a.join("report.docx")).unwrap();
    send(cx, window, crate::actions::DeleteItems);
    dispatch_now(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();

    let lines = failed_lines(cx, &ws).expect("the failed list is shown");
    assert!(
        lines
            .iter()
            .any(|l| l.ends_with("report.docx is open in Microsoft Word.")),
        "{lines:?}"
    );
}

#[gpui_kit::test]
fn a_rename_that_fails_names_the_program_holding_the_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let _held = Held::on();
    let (_tmp, a, b) = dirs();
    only_file(&a, "report.docx");
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "report.docx");
    send(cx, window, crate::actions::RenameItem);
    std::fs::remove_file(a.join("report.docx")).unwrap();
    type_over(cx, window, "summary");
    click(cx, window, "dialog-Rename");

    let error = dialog_error(cx, &ws).expect("the rename failure is shown");
    assert!(
        error.ends_with("report.docx is open in Microsoft Word."),
        "{error}"
    );
}

#[gpui_kit::test]
fn a_rename_that_fails_without_a_program_keeps_its_text(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    only_file(&a, "report.docx");
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "report.docx");
    send(cx, window, crate::actions::RenameItem);
    std::fs::remove_file(a.join("report.docx")).unwrap();
    type_over(cx, window, "summary");
    click(cx, window, "dialog-Rename");

    let error = dialog_error(cx, &ws).expect("the rename failure is shown");
    assert!(error.starts_with("Source file does not exist:"), "{error}");
    assert!(!error.contains("open in"), "{error}");
}

#[gpui_kit::test]
fn a_batch_rename_that_fails_names_the_program_holding_the_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let _held = Held::on();
    let (_tmp, a, b) = dirs();
    only_file(&a, "a1.txt");
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "a1.txt");
    send(cx, window, crate::actions::MultiRename);
    type_over(cx, window, "1");
    std::fs::remove_file(a.join("a1.txt")).unwrap();
    click(cx, window, "batch-apply");
    cx.run_until_parked();

    let error = cx
        .update(|cx| ws.read(cx).batch_error_for_test())
        .expect("the batch rename failure is shown");
    assert!(
        error.ends_with("a1.txt is open in Microsoft Word."),
        "{error}"
    );
}
