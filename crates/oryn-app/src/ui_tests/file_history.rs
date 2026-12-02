use super::*;

#[gpui_kit::test]
fn file_history_of_an_empty_folder_asks_for_a_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &b, &a);
    send(cx, window, crate::actions::ShowFileHistory);
    let tool = file_history(cx, &ws);
    assert_eq!(
        cx.update(|cx| tool.read(cx).message().map(str::to_string)),
        Some("Select one file to see its history.".to_string())
    );
    bounds_of(cx, window, "file-history-problem");
}

#[gpui_kit::test]
fn a_staged_file_with_no_commit_has_an_empty_history(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    repo_with_first_commit(&a);
    std::fs::write(a.join("fresh.txt"), "new").unwrap();
    run_git(&a, &["add", "fresh.txt"]);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "fresh.txt");
    send(cx, window, crate::actions::ShowFileHistory);
    let tool = file_history(cx, &ws);
    assert_eq!(cx.update(|cx| tool.read(cx).commits().len()), 0);
    assert_eq!(
        cx.update(|cx| tool.read(cx).message().map(str::to_string)),
        None
    );
    bounds_of(cx, window, "file-history-empty");
}

#[gpui_kit::test]
fn an_untracked_file_has_no_blame(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    repo_with_first_commit(&a);
    std::fs::write(a.join("fresh.txt"), "new").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "fresh.txt");
    send(cx, window, crate::actions::ShowFileHistory);
    click(cx, window, "file-history-tab-blame");
    let tool = file_history(cx, &ws);
    assert_eq!(cx.update(|cx| tool.read(cx).tab()), Tab::Blame);
    assert_eq!(
        cx.update(|cx| tool.read(cx).message().map(str::to_string)),
        Some("This file is not in Git yet.".to_string())
    );
    assert!(cx.update(|cx| tool.read(cx).blame_lines().is_empty()));
}

#[gpui_kit::test]
fn a_committed_file_with_no_edits_matches_head(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    repo_with_first_commit(&a);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::ShowFileHistory);
    click(cx, window, "file-history-tab-changes");
    let tool = file_history(cx, &ws);
    assert_eq!(cx.update(|cx| tool.read(cx).tab()), Tab::Changes);
    assert!(cx.update(|cx| tool.read(cx).changes().is_empty()));
    assert_eq!(
        cx.update(|cx| tool.read(cx).message().map(str::to_string)),
        None
    );
    bounds_of(cx, window, "file-history-no-changes");
}

#[gpui_kit::test]
fn a_commit_that_can_no_longer_be_shown_says_so_in_the_diff_pane(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    repo_with_first_commit(&a);
    std::fs::write(a.join("notes.txt"), "hello\nmore\n").unwrap();
    run_git(&a, &["commit", "-q", "-am", "second"]);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::ShowFileHistory);
    let tool = file_history(cx, &ws);
    assert_eq!(cx.update(|cx| tool.read(cx).commits().len()), 2);
    bounds_of(cx, window, "file-history-diff");

    std::fs::remove_dir_all(a.join(".git")).unwrap();
    click(cx, window, "file-history-commit-1");

    bounds_of(cx, window, "file-history-diff-failed");
    assert!(cx.update(|cx| tool.read(cx).shown().is_empty()));
}
