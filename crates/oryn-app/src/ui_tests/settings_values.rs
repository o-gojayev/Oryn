use super::*;

fn settings_file() -> PathBuf {
    data_dir().join("settings.json")
}

fn backup_file() -> PathBuf {
    data_dir().join("settings.json.bad")
}

#[gpui_kit::test]
fn a_value_that_cannot_be_read_resets_only_its_own_setting(cx: &mut TestAppContext) {
    let _serial = serial();
    std::fs::write(settings_file(), r#"{"view": 3, "showLength": true}"#).unwrap();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    assert!(cx.update(|cx| ws.read(cx).pane_at(0).read(cx).show_length));
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(1800.0)));
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-files");
    click(cx, window, "settings-dimensions");
    let saved = std::fs::read_to_string(settings_file()).unwrap();
    assert!(saved.contains(r#""showDimensions": true"#));
    assert!(saved.contains(r#""showLength": true"#));
    assert!(saved.contains(r#""view": "list""#));
}

#[gpui_kit::test]
fn a_file_that_is_not_json_opens_with_defaults_and_is_kept_as_bad(cx: &mut TestAppContext) {
    let _serial = serial();
    std::fs::write(settings_file(), "{ not json").unwrap();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    assert!(!cx.update(|cx| ws.read(cx).pane_at(0).read(cx).show_length));
    assert_eq!(
        std::fs::read_to_string(backup_file()).unwrap(),
        "{ not json"
    );
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1440.0), px(1800.0)));
    send(cx, window, crate::actions::OpenSettings);
    click(cx, window, "section-files");
    click(cx, window, "settings-length");
    let saved = std::fs::read_to_string(settings_file()).unwrap();
    assert!(saved.contains(r#""showLength": true"#));
    assert_eq!(
        std::fs::read_to_string(backup_file()).unwrap(),
        "{ not json"
    );
}

#[gpui_kit::test]
fn a_readable_or_missing_settings_file_makes_no_backup(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let _ = open(cx, &a, &b);
    assert!(!backup_file().exists());
    std::fs::write(settings_file(), r#"{"tray": 1}"#).unwrap();
    let _ = open(cx, &a, &b);
    assert!(!backup_file().exists());
}
