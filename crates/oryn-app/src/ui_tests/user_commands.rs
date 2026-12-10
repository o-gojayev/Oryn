use super::*;
use crate::actions::{MarkAll, OpenPalette, OpenSettings, RunCommand, StopCommand, sec};
use crate::workspace::user_commands::POLL;
use oryn_core::user_commands::{UserCommand, UserCommands};

const MARKER: &str = "oryn-test-args";
const SLEEP: &str = "oryn-test-sleep";

#[test]
fn sleep_for_tests() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(at) = args.iter().position(|a| a == SLEEP) {
        std::thread::sleep(Duration::from_secs(args[at + 1].parse().unwrap()));
    }
}

fn sleep_command(name: &str, seconds: &str) -> UserCommand {
    let test = module_path!().split_once("::").unwrap().1;
    UserCommand {
        name: name.into(),
        program: std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        args: vec![
            "--exact".into(),
            format!("{test}::sleep_for_tests"),
            "--".into(),
            SLEEP.into(),
            seconds.into(),
        ],
    }
}

fn running(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> {
    cx.update(|cx| ws.read(cx).running_commands())
}

fn settle(cx: &mut TestAppContext, ws: &Entity<Workspace>) {
    let begun = std::time::Instant::now();
    loop {
        cx.executor().advance_clock(POLL);
        cx.run_until_parked();
        if running(cx, ws).is_empty() {
            return;
        }
        assert!(begun.elapsed() < Duration::from_secs(60), "still running");
        std::thread::sleep(Duration::from_millis(10));
    }
}
const BLOCKED: &str = "Commands can't run inside an archive or on a server.";

#[test]
fn write_args_for_tests() {
    let args: Vec<String> = std::env::args().collect();
    let Some(at) = args.iter().position(|a| a == MARKER) else {
        return;
    };
    let cwd = std::env::current_dir().unwrap();
    let mut seen = vec![cwd.to_string_lossy().into_owned()];
    seen.extend(args[at + 2..].iter().cloned());
    std::fs::write(&args[at + 1], serde_json::to_string(&seen).unwrap()).unwrap();
}

fn args_command(name: &str, out: &Path, rest: &[&str]) -> UserCommand {
    let test = module_path!().split_once("::").unwrap().1;
    let mut args = vec![
        "--exact".to_string(),
        format!("{test}::write_args_for_tests"),
        "--".into(),
        MARKER.into(),
        out.to_string_lossy().into_owned(),
    ];
    args.extend(rest.iter().map(|s| s.to_string()));
    UserCommand {
        name: name.into(),
        program: std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        args,
    }
}

fn save(list: Vec<UserCommand>) {
    UserCommands { list }
        .save_to(&data_dir().join("commands.json"))
        .unwrap();
}

fn saved() -> Vec<UserCommand> {
    UserCommands::load_from(&data_dir().join("commands.json"))
        .unwrap()
        .list
}

fn seen(out: &Path) -> Vec<String> {
    serde_json::from_str(&std::fs::read_to_string(out).unwrap()).unwrap()
}

fn same_folder(a: &str, b: &Path) -> bool {
    std::fs::canonicalize(a).unwrap() == std::fs::canonicalize(b).unwrap()
}

fn keymap() -> Vec<(String, Vec<String>)> {
    oryn_core::keymap::load_from(&data_dir().join("keymap.json"))
        .into_iter()
        .collect()
}

fn bound(key: &str, strokes: &[&str]) -> (String, Vec<String>) {
    (key.into(), strokes.iter().map(|s| s.to_string()).collect())
}

fn press(cx: &mut TestAppContext, window: AnyWindowHandle, keys: &str) {
    VisualTestContext::from_window(window, cx).simulate_keystrokes(keys);
    cx.run_until_parked();
}

fn type_into(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str, text: &str) {
    click(cx, window, sel);
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_input(text);
    v.run_until_parked();
}

fn palette(cx: &mut TestAppContext, window: AnyWindowHandle, query: &str) {
    send(cx, window, OpenPalette);
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_input(query);
    v.run_until_parked();
}

fn status(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String {
    cx.update(|cx| ws.read(cx).status_text(cx))
}

fn notice(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Option<String> {
    cx.update(|cx| {
        let pane = ws.read(cx).pane_at(0);
        pane.read(cx).notice.as_ref().map(|n| n.to_string())
    })
}

fn keys_row(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) {
    send(cx, window, OpenSettings);
    click(cx, window, "settings-search");
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_input(label);
    v.run_until_parked();
}

fn commands_page(cx: &mut TestAppContext, window: AnyWindowHandle) {
    send(cx, window, OpenSettings);
    click(cx, window, "section-commands");
}

fn shown(cx: &mut TestAppContext, window: AnyWindowHandle, sel: &'static str) -> bool {
    frame(cx, window);
    VisualTestContext::from_window(window, cx)
        .debug_bounds(sel)
        .is_some()
}

fn hostile_names() -> Vec<&'static str> {
    let mut names = vec![
        "two words.txt",
        "it's.txt",
        "semi;colon.txt",
        "$(touch pwned).txt",
        "`id`.txt",
        "a & b.txt",
        "100%d %s.txt",
        "-rf",
    ];
    names.extend(cfg!(unix).then_some("say \"hi\".txt"));
    names
}

#[gpui_kit::test]
fn a_command_added_in_settings_gets_each_selected_name_as_one_argument(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    for name in hostile_names() {
        std::fs::write(a.join(name), "").unwrap();
    }
    let out = tmp.path().join("args.json");
    let command = args_command("Show args", &out, &["%s"]);
    let (window, ws) = open(cx, &a, &b);
    commands_page(cx, window);
    click(cx, window, "commands-add");
    type_into(cx, window, "command-name", "Show args");
    type_into(cx, window, "command-line", &command.line());
    click(cx, window, "command-save");
    assert_eq!(saved(), [command]);
    assert!(!shown(cx, window, "command-name"));
    assert!(shown(cx, window, "command-edit-Show args"));
    press(cx, window, "escape");
    assert!(overlays(cx, &ws).is_empty());

    send(cx, window, MarkAll);
    palette(cx, window, "Run: Show args");
    let keys = cx.update(|cx| ws.read(cx).palette_keys(cx));
    assert_eq!(keys[0], ("Run: Show args".to_string(), String::new()));
    press(cx, window, "enter");
    settle(cx, &ws);

    let mut got = seen(&out);
    assert!(same_folder(&got.remove(0), &a));
    got.sort();
    let dir = pane_path(cx, &ws, 0);
    let mut want: Vec<String> = std::fs::read_dir(&a)
        .unwrap()
        .map(|e| {
            dir.join(e.unwrap().file_name())
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    want.sort();
    assert_eq!(got, want);
    assert!(!a.join("pwned").exists());
    assert_eq!(notice(cx, &ws), None);

    commands_page(cx, window);
    click(cx, window, "command-remove-Show args");
    assert_eq!(saved(), []);
}

#[cfg(unix)]
fn failing() -> UserCommand {
    UserCommand {
        name: "Fail".into(),
        program: "sh".into(),
        args: ["-c", "echo first >&2; echo last line >&2; exit 4"]
            .map(String::from)
            .to_vec(),
    }
}

#[cfg(windows)]
fn failing() -> UserCommand {
    UserCommand {
        name: "Fail".into(),
        program: "cmd".into(),
        args: ["/c", "echo first 1>&2 & echo last line 1>&2 & exit 4"]
            .map(String::from)
            .to_vec(),
    }
}

#[gpui_kit::test]
fn a_failing_command_shows_the_end_of_its_error_output(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let missing = UserCommand {
        name: "Missing".into(),
        program: "oryn-no-such-program".into(),
        args: Vec::new(),
    };
    save(vec![failing(), missing]);
    std::fs::write(
        data_dir().join("keymap.json"),
        r#"{"run:Fail": ["f12"], "run:Missing": ["shift-f12"]}"#,
    )
    .unwrap();
    let (window, ws) = open(cx, &a, &b);
    press(cx, window, "f12");
    settle(cx, &ws);
    assert_eq!(
        status(cx, &ws),
        "\u{201c}Fail\u{201d} ended with error 4: first / last line"
    );
    press(cx, window, "shift-f12");
    let text = status(cx, &ws);
    assert!(
        text.starts_with("Could not start \u{201c}oryn-no-such-program\u{201d}: "),
        "{text}"
    );
}

#[gpui_kit::test]
fn commands_are_disabled_inside_an_archive_and_say_why(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let zip = a.join("bundle.zip");
    make_zip(&zip);
    let out = tmp.path().join("args.json");
    save(vec![args_command("Args", &out, &["%d"])]);
    let (window, ws) = open(cx, &a, &b);
    double_click(cx, window, "row-bundle.zip");
    assert_eq!(pane_path(cx, &ws, 0), zip);
    palette(cx, window, "Run: Args");
    let keys = cx.update(|cx| ws.read(cx).palette_keys(cx));
    assert_eq!(keys[0], ("Run: Args".to_string(), BLOCKED.to_string()));
    press(cx, window, "enter");
    assert_eq!(status(cx, &ws), BLOCKED);
    assert!(!out.exists());
}

#[gpui_kit::test]
fn a_command_shortcut_follows_a_rename_and_goes_with_a_removal(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    let out = tmp.path().join("args.json");
    save(vec![args_command("Args", &out, &["%f", "%o"])]);
    let (window, ws) = open(cx, &a, &b);
    keys_row(cx, window, "Run: Args");
    click(cx, window, "keys-run:Args");
    press(cx, window, "f12");
    assert_eq!(keymap(), [bound("run:Args", &["f12"])]);
    press(cx, window, "escape");

    cursor_to(cx, &ws, "notes.txt");
    press(cx, window, "f12");
    settle(cx, &ws);
    let got = seen(&out);
    assert!(same_folder(&got[0], &a));
    let dir = pane_path(cx, &ws, 0);
    let other = pane_path(cx, &ws, 1);
    assert_eq!(
        got[1..],
        [
            dir.join("notes.txt").to_string_lossy().into_owned(),
            other.to_string_lossy().into_owned()
        ]
    );

    commands_page(cx, window);
    click(cx, window, "command-edit-Args");
    type_into(cx, window, "command-name", " two");
    press(cx, window, "enter");
    assert_eq!(saved()[0].name, "Args two");
    assert_eq!(keymap(), [bound("run:Args two", &["f12"])]);
    press(cx, window, "escape");
    assert!(overlays(cx, &ws).is_empty());
    std::fs::remove_file(&out).unwrap();
    press(cx, window, "f12");
    settle(cx, &ws);
    assert!(out.exists());

    commands_page(cx, window);
    click(cx, window, "command-remove-Args two");
    assert_eq!(saved(), []);
    assert_eq!(keymap(), []);
    press(cx, window, "escape");
    assert!(overlays(cx, &ws).is_empty());
    std::fs::remove_file(&out).unwrap();
    press(cx, window, "f12");
    send(cx, window, RunCommand("Args two".into()));
    settle(cx, &ws);
    assert!(!out.exists());
    assert_eq!(notice(cx, &ws), None);
}

#[gpui_kit::test]
fn keys_that_a_command_takes_from_another_ask_first_and_name_both(cx: &mut TestAppContext) {
    let _serial = serial();
    let (tmp, a, b) = dirs();
    save(vec![args_command(
        "Args",
        &tmp.path().join("args.json"),
        &[],
    )]);
    let (window, ws) = open(cx, &a, &b);
    keys_row(cx, window, "Run: Args");
    click(cx, window, "keys-run:Args");
    press(cx, window, sec("r"));
    assert_eq!(dialog_kind_of(cx, &ws), Some("key-clash"));
    let text = cx.update(|cx| ws.read(cx).dialog_subtitle());
    assert_eq!(
        text,
        "It runs \u{201c}Refresh\u{201d}. Replace it to run \u{201c}Run: Args\u{201d} instead."
    );
    click(cx, window, "dialog-Replace");
    assert_eq!(
        keymap(),
        [
            bound("oryn::RefreshPanes", &[]),
            bound("run:Args", &[sec("r")])
        ]
    );
}

#[gpui_kit::test]
fn the_editor_refuses_an_unknown_placeholder_and_cancel_keeps_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    commands_page(cx, window);
    click(cx, window, "commands-add");
    type_into(cx, window, "command-name", "Bad");
    type_into(cx, window, "command-line", "echo %x");
    click(cx, window, "command-save");
    assert!(shown(cx, window, "command-error"));
    assert_eq!(
        cx.update(|cx| ws.read(cx).command_error()),
        Some("\u{201c}%x\u{201d} is not a placeholder. Use %f, %s, %d, %o, or %% for a percent sign.".into())
    );
    assert!(!data_dir().join("commands.json").exists());
    click(cx, window, "command-cancel");
    assert!(!shown(cx, window, "command-name"));
    assert!(!data_dir().join("commands.json").exists());
    press(cx, window, "escape");
    assert!(overlays(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn a_broken_commands_file_is_set_aside_with_a_message(cx: &mut TestAppContext) {
    let _serial = serial();
    std::fs::write(data_dir().join("commands.json"), "{ not json").unwrap();
    let (_tmp, a, b) = dirs();
    let (_window, ws) = open(cx, &a, &b);
    assert_eq!(
        status(cx, &ws),
        "Your commands could not be read, so commands.json was kept as commands.json.bad."
    );
    assert!(data_dir().join("commands.json.bad").exists());
    assert!(!data_dir().join("commands.json").exists());
}

#[gpui_kit::test]
fn a_running_command_can_be_stopped_from_the_palette(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    save(vec![
        sleep_command("Wait", "120"),
        sleep_command("Other", "120"),
        sleep_command("Quick", "0"),
    ]);
    let (window, ws) = open(cx, &a, &b);
    palette(cx, window, "Stop: Wait");
    let labels = cx.update(|cx| ws.read(cx).palette_matches(cx));
    assert!(!labels.iter().any(|l| l.starts_with("Stop:")), "{labels:?}");
    press(cx, window, "escape");

    send(cx, window, RunCommand("Wait".into()));
    send(cx, window, RunCommand("Other".into()));
    send(cx, window, RunCommand("Wait".into()));
    send(cx, window, RunCommand("Quick".into()));
    let names = running(cx, &ws);
    assert!(
        names.starts_with(&["Wait".into(), "Other".into(), "Wait".into()]),
        "{names:?}"
    );

    palette(cx, window, "Stop: Wait");
    let keys = cx.update(|cx| ws.read(cx).palette_keys(cx));
    assert_eq!(keys[0], ("Stop: Wait (1)".to_string(), String::new()));
    assert_eq!(keys[1].0, "Stop: Wait (2)");
    press(cx, window, "down");
    frame(cx, window);
    press(cx, window, "enter");
    until(cx, &ws, |names| {
        names.iter().filter(|n| *n == "Wait").count() == 1
    });
    assert_eq!(status(cx, &ws), "Stopped \u{201c}Wait\u{201d}.");
    palette(cx, window, "Stop: Wait");
    let labels = cx.update(|cx| ws.read(cx).palette_matches(cx));
    assert_eq!(labels[0], "Stop: Wait");
    frame(cx, window);
    press(cx, window, "enter");
    until(cx, &ws, |names| !names.contains(&"Wait".to_string()));
    assert!(running(cx, &ws).contains(&"Other".to_string()));
    assert_eq!(status(cx, &ws), "Stopped \u{201c}Wait\u{201d}.");

    let other = cx.update(|cx| ws.read(cx).running_ids())[0];
    send(cx, window, StopCommand(other));
    settle(cx, &ws);
    assert_eq!(status(cx, &ws), "Stopped \u{201c}Other\u{201d}.");
}

fn until(cx: &mut TestAppContext, ws: &Entity<Workspace>, done: impl Fn(&[String]) -> bool) {
    let begun = std::time::Instant::now();
    while !done(&running(cx, ws)) {
        assert!(begun.elapsed() < Duration::from_secs(60), "timed out");
        cx.executor().advance_clock(POLL);
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[gpui_kit::test]
fn a_stop_row_that_ends_while_the_palette_is_open_stops_nothing_else(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    save(vec![
        sleep_command("First", "120"),
        sleep_command("Second", "120"),
    ]);
    let (window, ws) = open(cx, &a, &b);
    palette(cx, window, "Stop:");
    send(cx, window, RunCommand("First".into()));
    let labels = cx.update(|cx| ws.read(cx).palette_matches(cx));
    assert!(!labels.iter().any(|l| l.starts_with("Stop:")), "{labels:?}");
    press(cx, window, "escape");
    send(cx, window, RunCommand("Second".into()));
    let ids = cx.update(|cx| ws.read(cx).running_ids());

    palette(cx, window, "Stop:");
    let labels = cx.update(|cx| ws.read(cx).palette_matches(cx));
    assert_eq!(labels[..2], ["Stop: First", "Stop: Second"]);
    send(cx, window, StopCommand(ids[0]));
    until(cx, &ws, |names| names == ["Second"]);
    assert_eq!(status(cx, &ws), "Stopped \u{201c}First\u{201d}.");
    let labels = cx.update(|cx| ws.read(cx).palette_matches(cx));
    assert_eq!(labels[..2], ["Stop: First", "Stop: Second"]);

    press(cx, window, "enter");
    cx.executor().advance_clock(POLL * 3);
    cx.run_until_parked();
    assert_eq!(running(cx, &ws), ["Second"]);
    assert!(overlays(cx, &ws).is_empty());

    send(cx, window, StopCommand(ids[1]));
    settle(cx, &ws);
    assert_eq!(status(cx, &ws), "Stopped \u{201c}Second\u{201d}.");
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_commands_file_others_can_change_is_not_loaded(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let _serial = serial();
    let file = data_dir().join("commands.json");
    save(vec![sleep_command("Wait", "0")]);
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o666)).unwrap();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    assert_eq!(
        status(cx, &ws),
        "commands.json or its folder can be changed by other users, so your commands were not loaded. Make them writable only by you."
    );
    assert!(file.exists());
    palette(cx, window, "Run: Wait");
    let labels = cx.update(|cx| ws.read(cx).palette_matches(cx));
    assert!(!labels.iter().any(|l| l.starts_with("Run:")), "{labels:?}");
    press(cx, window, "escape");

    let before = std::fs::read(&file).unwrap();
    commands_page(cx, window);
    click(cx, window, "commands-add");
    type_into(cx, window, "command-name", "New");
    type_into(cx, window, "command-line", "echo %s");
    click(cx, window, "command-save");
    let error = cx.update(|cx| ws.read(cx).command_error()).unwrap();
    assert!(error.starts_with("commands.json or its folder"), "{error}");
    assert_eq!(std::fs::read(&file).unwrap(), before);
}

#[gpui_kit::test]
fn a_command_that_cannot_be_saved_says_so_and_keeps_the_old_list(cx: &mut TestAppContext) {
    let _serial = serial();
    save(vec![sleep_command("Wait", "0")]);
    let blocker = data_dir().join("commands.json.tmp");
    std::fs::create_dir(&blocker).unwrap();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    commands_page(cx, window);
    click(cx, window, "command-remove-Wait");
    let text = status(cx, &ws);
    assert!(
        text.starts_with("Your commands could not be saved: "),
        "{text}"
    );
    assert!(shown(cx, window, "command-edit-Wait"));

    click(cx, window, "commands-add");
    type_into(cx, window, "command-name", "New");
    type_into(cx, window, "command-line", "echo %s");
    click(cx, window, "command-save");
    let error = cx.update(|cx| ws.read(cx).command_error()).unwrap();
    assert!(
        error.starts_with("Your commands could not be saved: "),
        "{error}"
    );
    assert!(shown(cx, window, "command-name"));
    std::fs::remove_dir(&blocker).unwrap();
    assert_eq!(saved(), [sleep_command("Wait", "0")]);
    click(cx, window, "command-save");
    assert_eq!(saved().len(), 2);
}
