use super::*;
use oryn_core::open_in::{Need, set_lookup};

fn word(_path: &Path, _need: Need) -> Vec<String> {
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

fn set_batch_rule(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    find: &str,
    replace: &str,
) {
    cx.update_window(window, |_, w, cx| {
        ws.update(cx, |ws, cx| {
            ws.set_batch_rule_for_test(find, replace, false, w, cx)
        })
    })
    .unwrap();
    cx.run_until_parked();
}

fn batch_new_names(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> {
    cx.update(|cx| ws.read(cx).batch_new_names_for_test(cx))
}

fn type_over(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) {
    VisualTestContext::from_window(window, cx).simulate_input(text);
    cx.run_until_parked();
}

#[cfg(unix)]
fn set_mode(dir: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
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

#[cfg(unix)]
#[gpui_kit::test]
fn a_rename_the_system_refuses_names_the_program_holding_the_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let _held = Held::on();
    let (_tmp, a, b) = dirs();
    only_file(&a, "report.docx");
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "report.docx");
    send(cx, window, crate::actions::RenameItem);
    set_mode(&a, 0o555);
    type_over(cx, window, "summary");
    click(cx, window, "dialog-Rename");
    set_mode(&a, 0o755);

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
    set_batch_rule(cx, window, &ws, "1", "");
    assert_eq!(batch_new_names(cx, &ws), ["a.txt"]);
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

#[gpui_kit::test]
fn a_rename_refused_because_the_name_is_taken_keeps_its_text(cx: &mut TestAppContext) {
    let _serial = serial();
    let _held = Held::on();
    let (_tmp, a, b) = dirs();
    only_file(&a, "report.docx");
    std::fs::write(a.join("summary.docx"), "other").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "report.docx");
    send(cx, window, crate::actions::RenameItem);
    type_over(cx, window, "summary");
    click(cx, window, "dialog-Rename");

    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("\u{201c}summary.docx\u{201d} already exists.")
    );
}

#[cfg(windows)]
struct Holder {
    child: std::process::Child,
}

#[cfg(windows)]
impl Holder {
    fn hold(path: &Path) -> Self {
        use std::io::BufRead;
        let quoted = path.display().to_string().replace('\'', "''");
        let script = format!(
            "$f = [System.IO.File]::Open('{quoted}', 'Open', 'ReadWrite', 'None'); \
             Write-Output ready; [Console]::In.ReadLine() | Out-Null; $f.Close()"
        );
        let mut child = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &script])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut ready = String::new();
        std::io::BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut ready)
            .unwrap();
        assert_eq!(ready.trim(), "ready");
        Self { child }
    }
}

#[cfg(windows)]
impl Drop for Holder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(windows)]
#[gpui_kit::test]
fn a_delete_refused_by_a_running_program_names_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    only_file(&a, "report.txt");
    let _holder = Holder::hold(&a.join("report.txt"));
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "report.txt");
    send(cx, window, crate::actions::DeleteItems);
    dispatch_now(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();

    let lines = failed_lines(cx, &ws).expect("the failed list is shown");
    assert!(
        lines
            .iter()
            .any(|l| l.contains("open in") && l.contains("PowerShell")),
        "{lines:?}"
    );
    assert!(a.join("report.txt").exists());
}

#[cfg(windows)]
#[gpui_kit::test]
fn a_rename_refused_by_a_running_program_names_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    only_file(&a, "report.txt");
    let _holder = Holder::hold(&a.join("report.txt"));
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "report.txt");
    send(cx, window, crate::actions::RenameItem);
    type_over(cx, window, "summary");
    click(cx, window, "dialog-Rename");

    let error = dialog_error(cx, &ws).expect("the rename failure is shown");
    assert!(
        error.contains("open in") && error.contains("PowerShell"),
        "{error}"
    );
    assert!(a.join("report.txt").exists());
}
