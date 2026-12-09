use super::*;
use oryn_core::services::fs_transfer::sink::ProgressSink;

fn open_copy_move_settings(cx: &mut TestAppContext, window: AnyWindowHandle) {
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(1800.0)));
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-copy-move");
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
