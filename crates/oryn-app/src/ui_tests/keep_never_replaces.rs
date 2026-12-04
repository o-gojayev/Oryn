use super::*;

fn verify_copies(cx: &mut TestAppContext, window: AnyWindowHandle) {
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(1800.0)));
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-copy-move");
    click(cx, window, "settings-verify");
    click(cx, window, "btn-settings-done");
}

fn copy_with_a_late_file(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    name: &str,
    button: &'static str,
    late: PathBuf,
) {
    verify_copies(cx, window);
    let release = crate::workspace::hold_next_job();
    cursor_to(cx, ws, name);
    send(cx, window, crate::actions::CopyToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    click(cx, window, button);
    job_progress(cx, ws).on_copied(move |_| std::fs::write(&late, "other program").unwrap());
    release.send(()).unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn keep_both_never_replaces_a_file_that_appears_under_the_new_name_during_the_copy(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(b.join("notes.txt"), "old").unwrap();
    let (window, ws) = open(cx, &a, &b);

    let late = b.join("notes (2).txt");
    copy_with_a_late_file(
        cx,
        window,
        &ws,
        "notes.txt",
        "dialog-Keep both",
        late.clone(),
    );

    assert_eq!(std::fs::read_to_string(b.join("notes.txt")).unwrap(), "old");
    assert_eq!(std::fs::read_to_string(&late).unwrap(), "other program");
    assert_eq!(std::fs::read_dir(&b).unwrap().count(), 2);
    assert_eq!(
        std::fs::read_to_string(a.join("notes.txt")).unwrap(),
        "hello"
    );
}

#[gpui_kit::test]
fn keep_existing_never_replaces_a_file_that_appears_in_a_merged_folder_during_the_copy(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir_all(a.join("tree")).unwrap();
    std::fs::write(a.join("tree/new.txt"), "copy").unwrap();
    std::fs::create_dir_all(b.join("tree")).unwrap();
    std::fs::write(b.join("tree/old.txt"), "old").unwrap();
    let (window, ws) = open(cx, &a, &b);

    let late = b.join("tree/new.txt");
    copy_with_a_late_file(
        cx,
        window,
        &ws,
        "tree",
        "dialog-Keep existing",
        late.clone(),
    );

    assert_eq!(std::fs::read_to_string(&late).unwrap(), "other program");
    assert_eq!(
        std::fs::read_to_string(b.join("tree/old.txt")).unwrap(),
        "old"
    );
    assert_eq!(std::fs::read_dir(b.join("tree")).unwrap().count(), 2);
}
