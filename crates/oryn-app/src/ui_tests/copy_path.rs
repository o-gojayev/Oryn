use super::*;
use oryn_core::path_format::{PathFormat, format};
use oryn_core::tools::launch::Os;

#[cfg(unix)]
const AWKWARD: &str = "caf\u{e9} \u{fc}n\u{ef} 'it' \"q\".txt";
#[cfg(windows)]
const AWKWARD: &str = "caf\u{e9} \u{fc}n\u{ef} 'it' $q.txt";

fn clipboard(cx: &mut TestAppContext) -> String {
    cx.read_from_clipboard()
        .and_then(|c| c.text())
        .expect("the clipboard has text")
}

fn awkward_setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, a, b) = dirs();
    std::fs::write(a.join(AWKWARD), "x").unwrap();
    (tmp, a, b)
}

fn command_label(fmt: PathFormat) -> String {
    match fmt {
        PathFormat::Full => "Copy Path".to_string(),
        other => format!("Copy Path: {}", other.label()),
    }
}

#[gpui_kit::test]
fn every_format_puts_its_text_on_the_clipboard(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = awkward_setup();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, AWKWARD);
    let file = a.join(AWKWARD);
    for fmt in PathFormat::ALL {
        run_command(cx, window, &command_label(fmt));
        assert_eq!(
            clipboard(cx),
            format(&file, fmt, Os::current(), Some(&b)),
            "{fmt:?}"
        );
        assert_eq!(
            notice_of(cx, &ws, 0).as_deref(),
            Some("Copied 1 path"),
            "{fmt:?}"
        );
    }
}

#[gpui_kit::test]
fn the_simple_formats_copy_literal_text(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = awkward_setup();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, AWKWARD);
    run_command(cx, window, "Copy Path: Name");
    assert_eq!(clipboard(cx), AWKWARD);
    run_command(cx, window, "Copy Path: Name Without Extension");
    assert_eq!(clipboard(cx), AWKWARD.strip_suffix(".txt").unwrap());
    run_command(cx, window, "Copy Path: Parent Folder");
    assert_eq!(clipboard(cx), a.to_string_lossy());
    run_command(cx, window, "Copy Path: Path Relative to the Other Pane");
    let sep = std::path::MAIN_SEPARATOR;
    assert_eq!(clipboard(cx), format!("..{sep}a{sep}{AWKWARD}"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_shell_formats_copy_literal_posix_text(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = awkward_setup();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, AWKWARD);
    let dir = a.to_string_lossy().into_owned();
    run_command(cx, window, "Copy Path: Quoted Path");
    assert_eq!(
        clipboard(cx),
        format!("\"{dir}/caf\u{e9} \u{fc}n\u{ef} 'it' \\\"q\\\".txt\"")
    );
    run_command(cx, window, "Copy Path: Shell-Escaped Path");
    assert_eq!(
        clipboard(cx),
        format!("'{dir}/caf\u{e9} \u{fc}n\u{ef} '\\''it'\\'' \"q\".txt'")
    );
    run_command(cx, window, "Copy Path: File URL");
    assert_eq!(
        clipboard(cx),
        format!("file://{dir}/caf%C3%A9%20%C3%BCn%C3%AF%20%27it%27%20%22q%22.txt")
    );
    run_command(cx, window, "Copy Path: POSIX Path");
    assert_eq!(clipboard(cx), format!("{dir}/{AWKWARD}"));
}

#[gpui_kit::test]
fn marked_items_each_go_on_their_own_line(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = awkward_setup();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::ToggleMark);
    cursor_to(cx, &ws, AWKWARD);
    send(cx, window, crate::actions::ToggleMark);
    run_command(cx, window, "Copy Path: Name");
    let mut lines: Vec<String> = clipboard(cx).lines().map(str::to_string).collect();
    lines.sort();
    let mut expected = vec!["notes.txt".to_string(), AWKWARD.to_string()];
    expected.sort();
    assert_eq!(lines, expected);
    assert_eq!(notice_of(cx, &ws, 0).as_deref(), Some("Copied 2 paths"));
}

#[gpui_kit::test]
fn with_nothing_under_the_cursor_the_folder_is_copied(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 0, b.clone());
    run_command(cx, window, "Copy Path: Name");
    assert_eq!(clipboard(cx), "b");
}

#[gpui_kit::test]
fn the_context_menu_opens_the_palette_on_the_copy_path_commands(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::OpenContextMenu);
    assert!(cx.update(|cx| ws.read(cx).menu_has("Copy Path As\u{2026}")));
    click(cx, window, "menu-Copy Path As\u{2026}");
    let input = cx
        .update(|cx| ws.read(cx).palette_input())
        .expect("the palette is open");
    assert_eq!(
        cx.update(|cx| input.read(cx).value().to_string()),
        "Copy Path:"
    );
    let shown = cx.update(|cx| ws.read(cx).palette_matches(cx));
    for fmt in PathFormat::ALL.iter().filter(|f| **f != PathFormat::Full) {
        assert!(shown.contains(&command_label(*fmt)), "{fmt:?}");
    }
}
