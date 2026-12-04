use super::*;
use crate::actions::{MultiRename, ToggleMark};

fn rel(parts: &[&str]) -> String {
    parts
        .iter()
        .collect::<PathBuf>()
        .to_string_lossy()
        .into_owned()
}

fn tree() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    for parts in [
        vec!["photos", "2024", "05", "a.jpg"],
        vec!["photos", "2024", "05", "b.jpg"],
        vec!["docs", "c.txt"],
    ] {
        let file = parts.iter().fold(a.clone(), |p, part| p.join(part));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "x").unwrap();
    }
    (tmp, a, b)
}

fn dialog_open(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    frame(cx, window);
    VisualTestContext::from_window(window, cx)
        .debug_bounds("batch-dialog")
        .is_some()
}

fn mark_all(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    names: &[String],
) {
    for name in names {
        cursor_to(cx, ws, name);
        send(cx, window, ToggleMark);
    }
}

#[gpui_kit::test]
fn batch_rename_from_different_folders_says_so_and_changes_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, "Flat View");
    mark_all(
        cx,
        window,
        &ws,
        &[
            rel(&["photos", "2024", "05", "a.jpg"]),
            rel(&["docs", "c.txt"]),
        ],
    );
    send(cx, window, MultiRename);
    cx.run_until_parked();
    assert!(!dialog_open(cx, window));
    assert_eq!(
        pane_notice(cx, &ws).as_deref(),
        Some("Select files from one folder.")
    );
    assert!(a.join("photos/2024/05/a.jpg").is_file());
    assert!(a.join("photos/2024/05/b.jpg").is_file());
    assert!(a.join("docs/c.txt").is_file());
}

#[gpui_kit::test]
fn batch_rename_from_one_folder_in_flat_view_still_opens(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = tree();
    let (window, ws) = open(cx, &a, &b);
    run_command(cx, window, "Flat View");
    mark_all(
        cx,
        window,
        &ws,
        &[
            rel(&["photos", "2024", "05", "a.jpg"]),
            rel(&["photos", "2024", "05", "b.jpg"]),
        ],
    );
    send(cx, window, MultiRename);
    cx.run_until_parked();
    assert!(dialog_open(cx, window));
}

#[gpui_kit::test]
fn keep_both_on_many_files_with_one_name_numbers_them_in_order(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::remove_file(a.join("notes.txt")).unwrap();
    for i in 0..60 {
        let dir = a.join(format!("d{i:02}"));
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("same.txt"), format!("{i}")).unwrap();
    }
    std::fs::write(b.join("same.txt"), "old").unwrap();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ToggleFlatView);
    settle(cx, &ws, 0);
    send(cx, window, crate::actions::MarkAll);
    send(cx, window, crate::actions::CopyToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    click(cx, window, "dialog-Keep both");
    cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(b.join("same.txt")).unwrap(), "old");
    let mut copied: Vec<(String, String)> = std::fs::read_dir(&b)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap() != "same.txt")
        .map(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read_to_string(&p).unwrap())
        })
        .collect();
    copied.sort_by(|x, y| oryn_core::ui::arrange::natural_cmp(&x.0, &y.0));
    let want: Vec<(String, String)> = (0..60)
        .map(|i| (format!("same ({}).txt", i + 2), format!("{i}")))
        .collect();
    assert_eq!(copied, want);
}
