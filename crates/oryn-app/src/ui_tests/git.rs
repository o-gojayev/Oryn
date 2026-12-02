use super::*;

use crate::tools::git::{GitTool, diff_cut_text};
use oryn_core::tools::repo::LineKind;

fn git_tool(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Entity<GitTool> {
    cx.update(|cx| ws.read(cx).tool_view::<GitTool>())
        .expect("Git is open")
}

#[gpui_kit::test]
fn git_shows_the_selected_change_as_a_diff(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("notes.txt"), "hello\n").unwrap();
    repo_with_first_commit(&a);
    std::fs::write(a.join("notes.txt"), "changed\n").unwrap();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ShowGit);
    let tool = git_tool(cx, &ws);
    let diff = cx.update(|cx| tool.read(cx).diff().to_vec());
    assert!(
        diff.iter()
            .any(|l| l.kind == LineKind::Removed && l.text == "hello")
    );
    assert!(
        diff.iter()
            .any(|l| l.kind == LineKind::Added && l.text == "changed")
    );
    bounds_of(cx, window, "git-diff");
}

#[gpui_kit::test]
fn git_cuts_a_diff_longer_than_the_limit(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let before: String = (0..2100).map(|i| format!("old {i}\n")).collect();
    std::fs::write(a.join("notes.txt"), &before).unwrap();
    repo_with_first_commit(&a);
    let after: String = (0..2100).map(|i| format!("new {i}\n")).collect();
    std::fs::write(a.join("notes.txt"), &after).unwrap();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ShowGit);
    let tool = git_tool(cx, &ws);
    let total = cx.update(|cx| tool.read(cx).diff().len());
    assert!(total > 4000, "diff has {total} lines");
    bounds_of(cx, window, "diff-cut");
    assert_eq!(
        diff_cut_text(total),
        format!(
            "Showing the first 4000 of {total} lines. Open the file in an editor to see the rest."
        )
    );
}
