use super::*;
use oryn_core::services::fs_transfer::sink::ProgressSink;

fn open_copy_move_settings(cx: &mut TestAppContext, window: AnyWindowHandle) {
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(1800.0)));
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-copy-move");
}

fn mismatch_only(cx: &mut TestAppContext, ws: &Entity<Workspace>) {
    let lines = failed_lines(cx, ws).expect("the mismatch is reported");
    assert_eq!(lines.len(), 1);
    assert!(
        lines[0].ends_with("the copy does not match the original"),
        "{lines:?}"
    );
}

#[gpui_kit::test]
fn copy_and_verify_in_the_dialog_checks_that_job_and_its_retry_only(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    tree_of(&a, "tree", &["x.txt", "y.txt"]);
    let (window, ws) = open(cx, &a, &b);

    let release = crate::workspace::hold_next_job();
    cursor_to(cx, &ws, "tree");
    send(cx, window, crate::actions::CopyToOther);
    click(cx, window, "dialog-Copy and verify");
    corrupt_next_copy(cx, &ws, "y.txt");
    release.send(()).unwrap();
    cx.run_until_parked();

    mismatch_only(cx, &ws);
    assert_eq!(
        std::fs::read_to_string(b.join("tree/x.txt")).unwrap(),
        "contents of x.txt"
    );
    assert!(!b.join("tree/y.txt").exists());

    let release = crate::workspace::hold_next_job();
    click(cx, window, "job-retry");
    corrupt_next_copy(cx, &ws, "y.txt");
    release.send(()).unwrap();
    cx.run_until_parked();
    mismatch_only(cx, &ws);
    click(cx, window, "job-retry");
    cx.run_until_parked();
    assert_eq!(failed_lines(cx, &ws), None);
    assert_eq!(
        std::fs::read_to_string(b.join("tree/y.txt")).unwrap(),
        "contents of y.txt"
    );

    let release = crate::workspace::hold_next_job();
    click(cx, window, "row-notes.txt");
    send(cx, window, crate::actions::CopyToOther);
    click(cx, window, "dialog-Copy");
    corrupt_next_copy(cx, &ws, "notes.txt");
    release.send(()).unwrap();
    cx.run_until_parked();

    assert_eq!(failed_lines(cx, &ws), None);
    assert_eq!(
        std::fs::read_to_string(b.join("notes.txt")).unwrap(),
        "corrupted"
    );
}

#[gpui_kit::test]
fn the_verify_button_is_left_out_when_every_copy_is_verified(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::MoveToOther);
    bounds_of(cx, window, "dialog-Move and verify");
    send(cx, window, crate::actions::CancelPrompt);

    open_copy_move_settings(cx, window);
    click(cx, window, "settings-verify");
    click(cx, window, "btn-settings-done");
    send(cx, window, crate::actions::MoveToOther);
    bounds_of(cx, window, "dialog-Move");
    let mut v = VisualTestContext::from_window(window, cx);
    assert!(v.debug_bounds("dialog-Move and verify").is_none());
}

#[gpui_kit::test]
fn a_verified_move_keeps_the_source_of_a_bad_copy_after_the_replace_choice(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    tree_of(&a, "tree", &["x.txt", "y.txt"]);
    tree_of(&b, "tree", &["old.txt"]);
    let (window, ws) = open(cx, &a, &b);

    let release = crate::workspace::hold_next_job();
    cursor_to(cx, &ws, "tree");
    send(cx, window, crate::actions::MoveToOther);
    click(cx, window, "dialog-Move and verify");
    assert_eq!(cx.update(|cx| ws.read(cx).dialog_kind()), Some("transfer"));
    click(cx, window, "dialog-Replace");
    corrupt_next_copy(cx, &ws, "y.txt");
    release.send(()).unwrap();
    cx.run_until_parked();

    mismatch_only(cx, &ws);
    assert_eq!(
        std::fs::read_to_string(a.join("tree/y.txt")).unwrap(),
        "contents of y.txt"
    );
    assert!(!a.join("tree/x.txt").exists());
    assert_eq!(
        std::fs::read_to_string(b.join("tree/x.txt")).unwrap(),
        "contents of x.txt"
    );
    assert!(!b.join("tree/y.txt").exists());
    assert!(b.join("tree/old.txt").exists());
}

#[gpui_kit::test]
fn a_speed_limit_from_settings_slows_the_next_job(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let big: Vec<u8> = (0..3 << 20).map(|i| (i % 247) as u8).collect();
    std::fs::write(a.join("big.bin"), &big).unwrap();
    let (window, ws) = open(cx, &a, &b);
    open_copy_move_settings(cx, window);
    click(cx, window, "speed-limit-10");
    click(cx, window, "btn-settings-done");
    let saved = std::fs::read_to_string(data_dir().join("settings.json")).unwrap();
    assert!(saved.contains(r#""speedLimit": 10"#), "{saved}");

    let release = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "big.bin");
    let progress = job_progress(cx, &ws);
    progress.throttle(10 << 20);
    let held = std::time::Instant::now();
    progress.throttle(1 << 20);
    assert!(held.elapsed() >= Duration::from_millis(80));
    let copying = std::time::Instant::now();
    release.send(()).unwrap();
    cx.run_until_parked();

    assert_eq!(std::fs::read(b.join("big.bin")).unwrap(), big);
    if cfg!(not(target_os = "macos")) {
        assert!(copying.elapsed() >= Duration::from_millis(200));
    }
}

#[gpui_kit::test]
fn a_large_copy_paused_and_resumed_from_its_button_matches_byte_for_byte(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let big: Vec<u8> = (0..8 << 20).map(|i| (i % 251) as u8).collect();
    std::fs::write(a.join("big.bin"), &big).unwrap();
    let (window, ws) = open(cx, &a, &b);
    let release = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "big.bin");
    let progress = job_progress(cx, &ws);

    click(cx, window, "job-pause");
    assert!(progress.is_paused());
    assert_eq!(job_view(cx, &ws).title, "Paused");
    click(cx, window, "job-pause");
    assert!(!progress.is_paused());
    release.send(()).unwrap();
    cx.run_until_parked();

    assert_eq!(std::fs::read(b.join("big.bin")).unwrap(), big);
    assert_eq!(failed_lines(cx, &ws), None);
}

#[gpui_kit::test]
fn cancel_while_paused_stops_the_job_and_copies_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    tree_of(&a, "tree", &["x.txt", "y.txt", "z.txt"]);
    let (window, ws) = open(cx, &a, &b);
    let release = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "tree");
    let progress = job_progress(cx, &ws);

    click(cx, window, "job-pause");
    assert_eq!(job_view(cx, &ws).title, "Paused");
    click(cx, window, "job-cancel");
    assert!(progress.is_cancelled() && progress.is_paused());
    release.send(()).unwrap();
    cx.run_until_parked();

    assert!(cx.update(|cx| ws.read(cx).job_view_for_test()).is_none());
    assert!(!b.join("tree").exists());
    assert_eq!(failed_lines(cx, &ws), None);
}

#[gpui_kit::test]
fn verify_is_not_offered_for_files_inside_an_archive(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    make_zip(&a.join("bundle.zip"));
    let (window, ws) = open(cx, &a, &b);
    double_click(cx, window, "row-bundle.zip");
    cursor_to(cx, &ws, "top.txt");
    send(cx, window, crate::actions::CopyToOther);
    bounds_of(cx, window, "dialog-Copy");
    let mut v = VisualTestContext::from_window(window, cx);
    assert!(v.debug_bounds("dialog-Copy and verify").is_none());
}

#[gpui_kit::test]
fn copy_and_verify_to_a_server_folder_is_refused_and_copies_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::CopyToOther);
    let server = oryn_core::services::remote::mount::remote_path("gone", "/");
    cx.update_window(window, |_, w, cx| {
        ws.update(cx, |ws, cx| {
            ws.set_dialog_value(server.to_str().unwrap(), w, cx)
        })
    })
    .unwrap();
    click(cx, window, "dialog-Copy and verify");
    cx.run_until_parked();

    assert_eq!(
        cx.update(|cx| ws.read(cx).dialog_error()).as_deref(),
        Some("Verify works only between folders on this computer.")
    );
    assert_eq!(cx.update(|cx| ws.read(cx).dialog_kind()), Some("transfer"));
    bounds_of(cx, window, "dialog-Copy and verify");
    assert!(cx.update(|cx| ws.read(cx).job_view_for_test()).is_none());
}

#[gpui_kit::test]
fn copy_and_verify_keeps_its_choice_when_the_folder_is_wrong(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::CopyToOther);
    for (folder, error) in [
        (a.join("missing"), "That folder doesn't exist."),
        (a.clone(), "Pick a different folder, or use Duplicate."),
    ] {
        cx.update_window(window, |_, w, cx| {
            ws.update(cx, |ws, cx| {
                ws.set_dialog_value(folder.to_str().unwrap(), w, cx)
            })
        })
        .unwrap();
        click(cx, window, "dialog-Copy and verify");
        assert_eq!(
            cx.update(|cx| ws.read(cx).dialog_error()).as_deref(),
            Some(error)
        );
        bounds_of(cx, window, "dialog-Copy and verify");
    }
    assert!(cx.update(|cx| ws.read(cx).job_view_for_test()).is_none());
}
