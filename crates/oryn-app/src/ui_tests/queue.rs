use super::*;

fn waiting(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> {
    cx.update(|cx| ws.read(cx).waiting_for_test())
}

fn running(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> usize {
    cx.update(|cx| ws.read(cx).running_for_test())
}

fn three_files(a: &Path) {
    std::fs::write(a.join("second.txt"), "second").unwrap();
    std::fs::write(a.join("third.txt"), "third").unwrap();
}

fn copy_line(name: &str, dest: &Path) -> String {
    format!("Copying {name} to {}", dest.display())
}

#[gpui_kit::test]
fn copies_to_one_folder_wait_for_each_other_and_run_in_the_queue_order(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    three_files(&a);
    let (window, ws) = open(cx, &a, &b);
    let first = crate::workspace::hold_next_job();
    let second_gate = crate::workspace::hold_next_job();
    let third_gate = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "notes.txt");
    start_copy(cx, window, &ws, "second.txt");
    start_copy(cx, window, &ws, "third.txt");

    assert_eq!(running(cx, &ws), 1);
    assert_eq!(
        waiting(cx, &ws),
        [copy_line("second.txt", &b), copy_line("third.txt", &b)]
    );
    assert!(!b.join("second.txt").exists());

    click(cx, window, "queue-up-1");
    assert_eq!(
        waiting(cx, &ws),
        [copy_line("third.txt", &b), copy_line("second.txt", &b)]
    );

    first.send(()).unwrap();
    cx.run_until_parked();
    assert!(b.join("notes.txt").exists());
    assert_eq!(running(cx, &ws), 1);
    assert_eq!(waiting(cx, &ws), [copy_line("second.txt", &b)]);
    assert!(!b.join("third.txt").exists());
    assert!(!b.join("second.txt").exists());

    second_gate.send(()).unwrap();
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(b.join("third.txt")).unwrap(),
        "third"
    );
    assert!(!b.join("second.txt").exists());
    assert_eq!(waiting(cx, &ws), Vec::<String>::new());

    third_gate.send(()).unwrap();
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(b.join("second.txt")).unwrap(),
        "second"
    );
    assert_eq!(running(cx, &ws), 0);
    assert_eq!(failed_lines(cx, &ws), None);
}

#[gpui_kit::test]
fn a_waiting_job_can_be_cancelled_and_never_copies(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    three_files(&a);
    let (window, ws) = open(cx, &a, &b);
    let first = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "notes.txt");
    start_copy(cx, window, &ws, "second.txt");
    start_copy(cx, window, &ws, "third.txt");
    frame(cx, window);
    for selector in ["queue-title", "queue-row-0", "queue-row-1"] {
        bounds_of(cx, window, selector);
    }

    click(cx, window, "queue-cancel-0");
    assert_eq!(waiting(cx, &ws), [copy_line("third.txt", &b)]);
    first.send(()).unwrap();
    cx.run_until_parked();

    assert!(b.join("notes.txt").exists());
    assert!(b.join("third.txt").exists());
    assert!(!b.join("second.txt").exists());
    assert!(cx.update(|cx| ws.read(cx).job_view_for_test()).is_none());
}

#[gpui_kit::test]
fn the_first_and_last_waiting_jobs_cannot_move_past_the_ends(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    three_files(&a);
    let (window, ws) = open(cx, &a, &b);
    let first = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "notes.txt");
    start_copy(cx, window, &ws, "second.txt");
    start_copy(cx, window, &ws, "third.txt");
    let in_order = [copy_line("second.txt", &b), copy_line("third.txt", &b)];
    frame(cx, window);

    click(cx, window, "queue-up-0");
    click(cx, window, "queue-down-1");
    assert_eq!(waiting(cx, &ws), in_order);

    click(cx, window, "queue-down-0");
    assert_eq!(waiting(cx, &ws), [in_order[1].clone(), in_order[0].clone()]);
    first.send(()).unwrap();
    cx.run_until_parked();
    assert!(b.join("second.txt").exists());
    assert!(b.join("third.txt").exists());
}

#[gpui_kit::test]
fn the_waiting_list_goes_away_when_the_queue_is_empty(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    three_files(&a);
    let (window, ws) = open(cx, &a, &b);
    let first = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "notes.txt");
    frame(cx, window);
    assert!(
        VisualTestContext::from_window(window, cx)
            .debug_bounds("queue-title")
            .is_none()
    );
    start_copy(cx, window, &ws, "second.txt");
    bounds_of(cx, window, "queue-title");
    first.send(()).unwrap();
    cx.run_until_parked();
    frame(cx, window);
    assert!(
        VisualTestContext::from_window(window, cx)
            .debug_bounds("queue-title")
            .is_none()
    );
}

#[gpui_kit::test]
fn a_delete_waits_for_a_copy_on_the_same_drive(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    three_files(&a);
    let (window, ws) = open(cx, &a, &b);
    let first = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "notes.txt");
    cx.update(|cx| {
        ws.update(cx, |ws, cx| {
            ws.start_batch_for_test(
                oryn_core::batch::BatchKind::Delete,
                vec![a.join("third.txt")],
                cx,
            )
        })
    });
    assert_eq!(waiting(cx, &ws), ["Deleting third.txt"]);
    assert!(a.join("third.txt").exists());
    first.send(()).unwrap();
    cx.run_until_parked();
    assert!(!a.join("third.txt").exists());
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn contents_of(dir: &Path) -> Vec<String> {
    let mut all: Vec<_> = names_in(dir)
        .iter()
        .map(|n| std::fs::read_to_string(dir.join(n)).unwrap())
        .collect();
    all.sort();
    all
}

#[gpui_kit::test]
fn a_queued_copy_keeps_both_files_when_the_name_appears_before_it_starts(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    three_files(&a);
    let (window, ws) = open(cx, &a, &b);
    let first = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "notes.txt");
    start_copy(cx, window, &ws, "second.txt");
    std::fs::write(b.join("second.txt"), "written meanwhile").unwrap();
    first.send(()).unwrap();
    cx.run_until_parked();

    assert_eq!(names_in(&b).len(), 3);
    assert_eq!(
        std::fs::read_to_string(b.join("second.txt")).unwrap(),
        "written meanwhile"
    );
    assert_eq!(contents_of(&b), ["hello", "second", "written meanwhile"]);
    assert!(a.join("second.txt").exists());
}

#[gpui_kit::test]
fn a_queued_move_never_loses_a_file_that_appears_before_it_starts(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    three_files(&a);
    let (window, ws) = open(cx, &a, &b);
    let first = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "notes.txt");
    cursor_to(cx, &ws, "second.txt");
    send(cx, window, crate::actions::MoveToOther);
    dispatch_now(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    std::fs::write(b.join("second.txt"), "written meanwhile").unwrap();
    first.send(()).unwrap();
    cx.run_until_parked();

    assert_eq!(contents_of(&b), ["hello", "second", "written meanwhile"]);
    assert!(!a.join("second.txt").exists());
}

#[gpui_kit::test]
fn a_replace_chosen_in_the_dialog_still_replaces(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    three_files(&a);
    std::fs::write(b.join("second.txt"), "old").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "second.txt");
    send(cx, window, crate::actions::CopyToOther);
    dispatch_now(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    click(cx, window, "dialog-Replace");
    cx.run_until_parked();
    assert_eq!(names_in(&b), ["second.txt"]);
    assert_eq!(contents_of(&b), ["second"]);
}
