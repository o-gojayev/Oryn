use super::*;

#[gpui_kit::test]
fn a_failure_that_lands_while_the_next_job_runs_does_not_overlap_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    tree_of(&a, "tree", &["x.txt", "y.txt"]);
    std::fs::create_dir_all(b.join("tree/y.txt")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    let release_first = crate::workspace::hold_next_job();
    let release_next = crate::workspace::hold_next_job();
    start_copy(cx, window, &ws, "tree");
    start_copy(cx, window, &ws, "notes.txt");
    release_first.send(()).unwrap();
    cx.run_until_parked();
    frame(cx, window);

    let running = bounds_of(cx, window, "job");
    let failed = bounds_of(cx, window, "job-failed");
    assert!(
        running.bottom() <= failed.top() || failed.bottom() <= running.top(),
        "running {running:?} overlaps failed {failed:?}"
    );
    release_next.send(()).unwrap();
    cx.run_until_parked();
}
