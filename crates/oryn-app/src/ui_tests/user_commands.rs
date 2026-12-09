use super::*;
use crate::actions::{OpenPalette, OpenSettings, sec};
use oryn_core::user_commands::{UserCommand, UserCommands};

const MARKER: &str = "oryn-test-args";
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

fn palette(cx: &mut TestAppContext, window: AnyWindowHandle, query: &str) {
    send(cx, window, OpenPalette);
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_input(query);
    v.run_until_parked();
}

fn status(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String {
    cx.update(|cx| ws.read(cx).status_text(cx))
}

fn keys_row(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) {
    send(cx, window, OpenSettings);
    click(cx, window, "settings-search");
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_input(label);
    v.run_until_parked();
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
