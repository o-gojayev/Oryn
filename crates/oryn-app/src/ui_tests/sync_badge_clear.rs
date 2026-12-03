use super::*;

fn trees() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let (tmp, a, b) = dirs();
    std::fs::create_dir_all(a.join("x")).unwrap();
    std::fs::create_dir_all(b.join("x")).unwrap();
    (tmp, a, b)
}

#[gpui_kit::test]
fn the_synced_pill_sits_below_the_column_headers(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = trees();
    let (window, _ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ToggleSyncBrowsing);
    let pill = bounds_of(cx, window, "sync-badge-0");
    let header = bounds_of(cx, window, "head-size");
    assert!(
        pill.top() >= header.bottom(),
        "pill {pill:?} covers the header {header:?}"
    );
}
