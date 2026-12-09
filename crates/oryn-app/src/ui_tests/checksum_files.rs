use super::*;
use crate::tools::checksum::ChecksumTool;
use oryn_core::tools::checksum::{Algo, Status};

const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn shown(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    frame(cx, window);
    let mut v = VisualTestContext::from_window(window, cx);
    v.debug_bounds(sel).is_some()
}

fn checksums(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
) -> Entity<ChecksumTool> {
    send(cx, window, crate::actions::ShowChecksums);
    let tool = cx
        .update(|cx| ws.read(cx).tool_view::<ChecksumTool>())
        .unwrap();
    settle(cx, &tool);
    tool
}

fn settle(cx: &mut TestAppContext, tool: &Entity<ChecksumTool>) {
    let finished = (0..500).any(|_| {
        std::thread::sleep(Duration::from_millis(10));
        cx.run_until_parked();
        !cx.update(|cx| tool.read(cx).busy())
    });
    assert!(finished);
}

fn statuses(cx: &mut TestAppContext, tool: &Entity<ChecksumTool>) -> Vec<(String, Status)> {
    cx.update(|cx| tool.read(cx).checked())
}

#[gpui_kit::test]
fn a_checksum_file_for_a_folder_checks_out_then_flags_a_changed_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir_all(a.join("set/inner")).unwrap();
    std::fs::write(a.join("set/one.txt"), "abc").unwrap();
    std::fs::write(a.join("set/inner/two.txt"), "two").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "set");
    let tool = checksums(cx, window, &ws);
    click(cx, window, "checksum-algo-md5");
    click(cx, window, "checksum-algo-sha256");
    click(cx, window, "checksum-create");
    settle(cx, &tool);
    assert_eq!(
        cx.update(|cx| tool.read(cx).made()),
        Some(Ok("Saved set.sha256 with 2 files.".to_string()))
    );
    assert!(shown(cx, window, "checksum-made"));
    let text = std::fs::read_to_string(a.join("set.sha256")).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].ends_with("  set/inner/two.txt"));
    assert_eq!(lines[1], format!("{ABC}  set/one.txt"));

    cursor_to(cx, &ws, "set.sha256");
    let tool = checksums(cx, window, &ws);
    assert_eq!(
        statuses(cx, &tool),
        vec![
            ("set/inner/two.txt".to_string(), Status::Ok),
            ("set/one.txt".to_string(), Status::Ok),
        ]
    );
    assert!(shown(cx, window, "checksum-summary"));

    std::fs::write(a.join("set/one.txt"), "abd").unwrap();
    let tool = checksums(cx, window, &ws);
    assert_eq!(statuses(cx, &tool)[1].1, Status::Failed);
    assert!(shown(cx, window, "checksum-check-1"));
    assert!(shown(cx, window, "checksum-summary"));
}

#[gpui_kit::test]
fn a_checksum_list_marks_missing_files_folders_and_paths_that_leave_its_folder(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir_all(a.join("inner")).unwrap();
    std::fs::write(b.join("secret"), "abc").unwrap();
    let zeros = "0".repeat(40);
    std::fs::write(
        a.join("SHA1SUMS"),
        format!(
            "a9993e364706816aba3e25717850c26c9cd0d89d  ../b/secret\n\
             aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d  notes.txt\n\
             {zeros}  gone.txt\n{zeros}  inner\n"
        ),
    )
    .unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "SHA1SUMS");
    let tool = checksums(cx, window, &ws);
    let got: Vec<Status> = statuses(cx, &tool).into_iter().map(|(_, s)| s).collect();
    assert_eq!(got[..3], [Status::Invalid, Status::Ok, Status::Missing]);
    assert!(matches!(got[3], Status::Unreadable(_)));
    assert!(shown(cx, window, "checksum-check-3"));
    assert!(shown(cx, window, "checksum-summary"));
}

#[gpui_kit::test]
fn a_file_that_only_looks_like_a_list_is_hashed_instead(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("CHECKSUMS"), "hello\n").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "CHECKSUMS");
    let tool = checksums(cx, window, &ws);
    assert!(statuses(cx, &tool).is_empty());
    assert_eq!(
        cx.update(|cx| tool.read(cx).list_error()),
        Some("CHECKSUMS lists no checksums".to_string())
    );
    assert!(shown(cx, window, "checksum-list-error"));
    let outcomes = cx.update(|cx| tool.read(cx).outcomes());
    assert!(matches!(outcomes[0].1, Some(Ok(_))));
    assert!(!shown(cx, window, "checksum-summary"));
}

#[gpui_kit::test]
fn a_name_that_ends_in_sums_is_just_hashed(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("possums.jpg"), "abc").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "possums.jpg");
    let tool = checksums(cx, window, &ws);
    let outcomes = cx.update(|cx| tool.read(cx).outcomes());
    assert_eq!(outcomes[0].1, Some(Ok(ABC.to_string())));
    assert!(cx.update(|cx| tool.read(cx).list_error()).is_none());
    assert!(shown(cx, window, "checksum-create"));
}

#[gpui_kit::test]
fn md5_and_sha1_are_hashed_only_when_picked_or_pasted(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    let tool = checksums(cx, window, &ws);
    let hashed = |cx: &mut TestAppContext| cx.update(|cx| tool.read(cx).hashed());
    assert_eq!(hashed(cx), [Algo::Sha256, Algo::Sha512, Algo::Blake3]);
    click(cx, window, "checksum-algo-md5");
    settle(cx, &tool);
    assert_eq!(
        hashed(cx),
        [Algo::Sha256, Algo::Sha512, Algo::Blake3, Algo::Md5]
    );
    click(cx, window, "checksum-algo-sha256");
    click(cx, window, "checksum-field");
    VisualTestContext::from_window(window, cx)
        .simulate_input("aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d");
    settle(cx, &tool);
    assert_eq!(
        hashed(cx),
        [Algo::Sha256, Algo::Sha512, Algo::Blake3, Algo::Sha1]
    );
    assert!(shown(cx, window, "checksum-verdict"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn links_out_of_the_folder_and_pipes_are_flagged_without_hanging(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(b.join("secret"), "abc").unwrap();
    std::os::unix::fs::symlink(b.join("secret"), a.join("secret")).unwrap();
    std::os::unix::fs::symlink("/dev/zero", a.join("zero")).unwrap();
    let made = std::process::Command::new("mkfifo")
        .arg(a.join("pipe"))
        .status()
        .unwrap();
    assert!(made.success());
    std::fs::write(
        a.join("SHA256SUMS"),
        format!("{ABC}  secret\n{ABC}  zero\n{ABC}  pipe\n"),
    )
    .unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "SHA256SUMS");
    let tool = checksums(cx, window, &ws);
    let got: Vec<Status> = statuses(cx, &tool).into_iter().map(|(_, s)| s).collect();
    assert_eq!(
        got,
        [
            Status::Invalid,
            Status::Invalid,
            Status::Unreadable("Not a file".into())
        ]
    );
    assert!(shown(cx, window, "checksum-check-2"));
}

#[gpui_kit::test]
fn a_pasted_md5_matches_and_a_second_list_is_not_written_over(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    let tool = checksums(cx, window, &ws);
    click(cx, window, "checksum-field");
    VisualTestContext::from_window(window, cx).simulate_input("5d41402abc4b2a76b9719d911017c592");
    assert!(shown(cx, window, "checksum-verdict"));
    click(cx, window, "checksum-algo-b3");
    click(cx, window, "checksum-create");
    settle(cx, &tool);
    assert!(a.join("notes.txt.b3").exists());
    click(cx, window, "checksum-create");
    settle(cx, &tool);
    assert_eq!(
        cx.update(|cx| tool.read(cx).made()),
        Some(Err("notes.txt.b3 already exists".to_string()))
    );
    assert!(shown(cx, window, "checksum-made"));
}

#[gpui_kit::test]
fn with_nothing_selected_there_is_no_checksum_file_to_create(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &b, &a);
    checksums(cx, window, &ws);
    assert!(!shown(cx, window, "checksum-create"));
}
