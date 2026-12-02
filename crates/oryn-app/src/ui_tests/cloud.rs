use super::*;
use crate::pane::PaneEvent;
use crate::tools::checksum::ChecksumTool;
use oryn_core::cloud::{CloudState, simulate};

const BIG: u64 = 1_288_490_189;

struct Simulated(Vec<PathBuf>);

impl Simulated {
    fn mark(path: &Path, state: CloudState) -> Self {
        simulate(path, Some(state));
        Self(vec![path.to_path_buf()])
    }

    fn and(mut self, path: &Path, state: CloudState) -> Self {
        simulate(path, Some(state));
        self.0.push(path.to_path_buf());
        self
    }
}

impl Drop for Simulated {
    fn drop(&mut self) {
        for path in &self.0 {
            simulate(path, None);
        }
    }
}

fn sparse(path: &Path, len: u64) {
    std::fs::File::create(path).unwrap().set_len(len).unwrap();
}

fn shown(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    frame(cx, window);
    let mut v = VisualTestContext::from_window(window, cx);
    v.debug_bounds(sel).is_some()
}

fn cloud_pair() -> (tempfile::TempDir, PathBuf, PathBuf, Simulated) {
    let (tmp, a, b) = dirs();
    std::fs::write(a.join("cloud.bin"), b"remote").unwrap();
    std::fs::write(a.join("kept.bin"), b"local").unwrap();
    let marks = Simulated::mark(&a.join("cloud.bin"), CloudState::Placeholder)
        .and(&a.join("kept.bin"), CloudState::Synced);
    (tmp, a, b, marks)
}

fn assert_badges(cx: &mut TestAppContext, window: AnyWindowHandle) {
    assert!(shown(cx, window, "cloud-badge-cloud.bin"));
    assert!(shown(cx, window, "cloud-local-kept.bin"));
    assert!(!shown(cx, window, "cloud-local-cloud.bin"));
    assert!(!shown(cx, window, "cloud-badge-kept.bin"));
    assert!(!shown(cx, window, "cloud-badge-notes.txt"));
    assert!(!shown(cx, window, "cloud-local-notes.txt"));
}

#[gpui_kit::test]
fn the_list_shows_a_cloud_for_placeholders_and_a_check_for_kept_files(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _marks) = cloud_pair();
    let (window, _ws) = open(cx, &a, &b);
    assert_badges(cx, window);
}

#[gpui_kit::test]
fn the_grid_shows_the_badges_and_never_reads_a_placeholder_for_a_thumbnail(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let remote = a.join("cloud.png");
    let kept = a.join("kept.png");
    solid_png(&remote, 64, 48, [255, 0, 0]);
    solid_png(&kept, 64, 48, [0, 0, 255]);
    let _marks = Simulated::mark(&remote, CloudState::Placeholder).and(&kept, CloudState::Synced);
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ViewGrid);
    frame(cx, window);
    cx.run_until_parked();
    frame(cx, window);

    assert_eq!(thumb_pixel(cx, &ws, &kept), Some([0, 0, 255, 255]));
    assert_eq!(thumb_pixel(cx, &ws, &remote), None);
    let key = grid_thumb_key(cx, &ws, &remote);
    let cache = oryn_core::thumbs::dir_under(data_dir());
    let store = oryn_core::thumbs::Cache::new(&cache, oryn_core::thumbs::CAP_BYTES);
    assert!(!store.path_of(&key).exists());
    assert!(store.path_of(&grid_thumb_key(cx, &ws, &kept)).exists());
    assert!(shown(cx, window, "cloud-badge-cloud.png"));
    assert!(shown(cx, window, "cloud-local-kept.png"));
}

#[gpui_kit::test]
fn columns_show_the_badges(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _marks) = cloud_pair();
    let (window, _ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ViewColumns);
    assert_badges(cx, window);
}

#[gpui_kit::test]
fn quick_view_of_a_placeholder_says_not_downloaded_and_reads_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let remote = a.join("remote.txt");
    std::fs::write(&remote, "secret words").unwrap();
    let _marks = Simulated::mark(&remote, CloudState::Placeholder);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "remote.txt");
    send(cx, window, crate::actions::QuickLook);
    let view = cx.update(|cx| ws.read(cx).quick_view()).unwrap();
    assert!(cx.update(|cx| view.read(cx).not_downloaded()));
    assert!(shown(cx, window, "quick-view-cloud"));
    assert!(!shown(cx, window, "qv-hex"));
    assert!(!shown(cx, window, "qv-edit"));
    assert!(!cx.update(|cx| view.read(cx).text_lines().is_some()));
}

#[gpui_kit::test]
fn quick_view_of_a_kept_file_still_shows_its_text(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let kept = a.join("kept.txt");
    std::fs::write(&kept, "kept words").unwrap();
    let _marks = Simulated::mark(&kept, CloudState::Synced);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "kept.txt");
    send(cx, window, crate::actions::QuickLook);
    let view = cx.update(|cx| ws.read(cx).quick_view()).unwrap();
    assert!(!cx.update(|cx| view.read(cx).not_downloaded()));
    assert!(!shown(cx, window, "quick-view-cloud"));
    assert!(cx.update(|cx| view.read(cx).text_lines().is_some()));
}

#[gpui_kit::test]
fn checksums_skip_a_placeholder_and_still_hash_a_kept_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _marks) = cloud_pair();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::MarkAll);
    send(cx, window, crate::actions::ShowChecksums);
    let tool = cx
        .update(|cx| ws.read(cx).tool_view::<ChecksumTool>())
        .unwrap();
    for _ in 0..500 {
        std::thread::sleep(Duration::from_millis(10));
        cx.run_until_parked();
        let done = cx.update(|cx| {
            tool.read(cx)
                .outcomes()
                .iter()
                .all(|(_, outcome)| outcome.is_some())
        });
        if done {
            break;
        }
    }
    let outcomes = cx.update(|cx| tool.read(cx).outcomes());
    let find = |name: &str| outcomes.iter().find(|(n, _)| n == name).unwrap().1.clone();
    assert_eq!(find("cloud.bin"), Some(Err("Not downloaded".to_string())));
    assert!(matches!(find("kept.bin"), Some(Ok(_))));
    assert!(matches!(find("notes.txt"), Some(Ok(_))));
}

fn ask_for_the_big_placeholder() -> (tempfile::TempDir, PathBuf, PathBuf, Simulated) {
    let (tmp, a, b) = dirs();
    sparse(&a.join("big.bin"), BIG);
    let marks = Simulated::mark(&a.join("big.bin"), CloudState::Placeholder);
    (tmp, a, b, marks)
}

#[gpui_kit::test]
fn copying_a_placeholder_asks_before_it_downloads(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _marks) = ask_for_the_big_placeholder();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "big.bin");
    send(cx, window, crate::actions::CopyToOther);
    assert_eq!(dialog_kind_of(cx, &ws), Some("download"));
    assert_eq!(
        cx.update(|cx| ws.read(cx).dialog_title()).as_deref(),
        Some("Download 1.20 GB from the cloud?")
    );
    assert!(shown(cx, window, "dialog-Download"));
    assert!(shown(cx, window, "dialog-Cancel"));
    assert!(!b.join("big.bin").exists());
}

#[gpui_kit::test]
fn moving_a_placeholder_asks_too(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _marks) = ask_for_the_big_placeholder();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "big.bin");
    send(cx, window, crate::actions::MoveToOther);
    assert_eq!(dialog_kind_of(cx, &ws), Some("download"));
}

#[gpui_kit::test]
fn the_prompt_adds_up_only_the_placeholders_of_a_selection(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    sparse(&a.join("one.bin"), 3 * 1024 * 1024);
    sparse(&a.join("two.bin"), 1024 * 1024);
    sparse(&a.join("kept.bin"), 50 * 1024 * 1024);
    let _marks = Simulated::mark(&a.join("one.bin"), CloudState::Placeholder)
        .and(&a.join("two.bin"), CloudState::Placeholder)
        .and(&a.join("kept.bin"), CloudState::Synced);
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::MarkAll);
    send(cx, window, crate::actions::CopyToOther);
    assert_eq!(
        cx.update(|cx| ws.read(cx).dialog_title()).as_deref(),
        Some("Download 4.0 MB from the cloud?")
    );
}

#[gpui_kit::test]
fn cancel_on_the_prompt_does_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _marks) = ask_for_the_big_placeholder();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "big.bin");
    send(cx, window, crate::actions::CopyToOther);
    click(cx, window, "dialog-Cancel");
    cx.run_until_parked();
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert!(!overlays(cx, &ws).contains(&"dialog"));
    assert!(!b.join("big.bin").exists());
    assert!(
        cx.update(|cx| ws.read(cx).job_progress_for_test())
            .is_none()
    );
}

#[gpui_kit::test]
fn download_on_the_prompt_goes_on_to_the_copy_dialog_and_copies(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _marks) = cloud_pair();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "cloud.bin");
    send(cx, window, crate::actions::CopyToOther);
    assert_eq!(dialog_kind_of(cx, &ws), Some("download"));
    click(cx, window, "dialog-Download");
    assert_eq!(dialog_kind_of(cx, &ws), Some("transfer"));
    assert_eq!(dialog_text(cx, &ws), b.to_string_lossy().into_owned());
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    assert_eq!(std::fs::read(b.join("cloud.bin")).unwrap(), b"remote");
}

#[gpui_kit::test]
fn a_kept_file_copies_without_any_prompt(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _marks) = cloud_pair();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "kept.bin");
    send(cx, window, crate::actions::CopyToOther);
    assert_eq!(dialog_kind_of(cx, &ws), Some("transfer"));
}

fn drop_onto_the_other_pane(
    cx: &mut TestAppContext,
    ws: &Entity<Workspace>,
    paths: Vec<PathBuf>,
    dir: PathBuf,
) {
    cx.update(|cx| {
        let pane = ws.read(cx).pane_at(1);
        pane.update(cx, |_, cx| cx.emit(PaneEvent::Drop { paths, dir }));
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn dropping_a_placeholder_asks_first_and_download_then_copies(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _marks) = cloud_pair();
    let (_window, ws) = open(cx, &a, &b);
    drop_onto_the_other_pane(cx, &ws, vec![a.join("cloud.bin")], b.clone());
    assert_eq!(dialog_kind_of(cx, &ws), Some("download"));
    assert!(!b.join("cloud.bin").exists());
    cx.update_window(_window, |_, w, cx| {
        w.dispatch_action(Box::new(crate::actions::ConfirmPrompt), cx)
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(std::fs::read(b.join("cloud.bin")).unwrap(), b"remote");
}

#[gpui_kit::test]
fn dropping_a_kept_file_copies_at_once(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b, _marks) = cloud_pair();
    let (_window, ws) = open(cx, &a, &b);
    drop_onto_the_other_pane(cx, &ws, vec![a.join("kept.bin")], b.clone());
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(std::fs::read(b.join("kept.bin")).unwrap(), b"local");
}
