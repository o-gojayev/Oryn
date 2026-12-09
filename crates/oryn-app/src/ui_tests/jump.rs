use super::*;

const OPEN_JUMP: &str = if cfg!(target_os = "macos") {
    "cmd-j"
} else {
    "ctrl-j"
};

struct Folders {
    big: PathBuf,
    small: PathBuf,
    other: PathBuf,
}

fn keys(cx: &mut TestAppContext, window: AnyWindowHandle, keystrokes: &str) {
    VisualTestContext::from_window(window, cx).simulate_keystrokes(keystrokes);
    cx.run_until_parked();
}

fn visit(cx: &mut TestAppContext, ws: &Entity<Workspace>, a: &Path, folder: &Path, times: usize) {
    for _ in 0..times {
        navigate_pane(cx, ws, 0, folder.to_path_buf());
        navigate_pane(cx, ws, 0, a.to_path_buf());
    }
}

fn habits(cx: &mut TestAppContext, ws: &Entity<Workspace>, a: &Path) -> Folders {
    let folders = Folders {
        big: a.join("proj-big"),
        small: a.join("proj-small"),
        other: a.join("other"),
    };
    for dir in [&folders.big, &folders.small, &folders.other] {
        std::fs::create_dir_all(dir).unwrap();
    }
    visit(cx, ws, a, &folders.big, 3);
    visit(cx, ws, a, &folders.small, 1);
    visit(cx, ws, a, &folders.other, 1);
    folders
}

fn jump_list(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<PathBuf> {
    cx.update(|cx| ws.read(cx).jump_list())
        .expect("jump is open")
}

fn goto_list(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<PathBuf> {
    cx.update(|cx| ws.read(cx).goto_list())
}

fn jump_to(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>, text: &str) {
    keys(cx, window, OPEN_JUMP);
    keys(cx, window, &typed(text));
    let input = cx.update(|cx| ws.read(cx).palette_input().expect("the box is open"));
    assert_eq!(cx.update(|cx| input.read(cx).value().to_string()), text);
}

fn typed(text: &str) -> String {
    text.chars().map(String::from).collect::<Vec<_>>().join(" ")
}

#[gpui_kit::test]
fn jumping_by_part_of_a_name_lands_in_the_most_visited_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let f = habits(cx, &ws, &a);

    jump_to(cx, window, &ws, "proj");
    assert_eq!(overlays(cx, &ws), ["palette"]);
    assert_eq!(jump_list(cx, &ws), [f.big.clone(), f.small.clone()]);
    bounds_of(cx, window, "jump-input");
    bounds_of(cx, window, "jump-row-1");

    keys(cx, window, "enter");
    assert!(overlays(cx, &ws).is_empty());
    assert_eq!(pane_path(cx, &ws, 0), f.big);
}

#[gpui_kit::test]
fn the_box_lists_every_folder_by_frecency_before_you_type(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let f = habits(cx, &ws, &a);

    jump_to(cx, window, &ws, "");
    let listed = jump_list(cx, &ws);
    assert_eq!(listed[0], a);
    assert!(listed.contains(&f.other));
    keys(cx, window, "escape");
    assert!(overlays(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn up_and_down_pick_the_row_and_a_click_goes_there(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let f = habits(cx, &ws, &a);

    jump_to(cx, window, &ws, "proj");
    keys(cx, window, "down enter");
    assert_eq!(pane_path(cx, &ws, 0), f.small);

    navigate_pane(cx, &ws, 0, a.clone());
    jump_to(cx, window, &ws, "proj");
    keys(cx, window, "down up up enter");
    assert_eq!(pane_path(cx, &ws, 0), f.small);

    navigate_pane(cx, &ws, 0, a.clone());
    jump_to(cx, window, &ws, "proj");
    click(cx, window, "jump-row-1");
    assert_eq!(pane_path(cx, &ws, 0), f.small);
}

#[gpui_kit::test]
fn a_folder_deleted_on_disk_is_not_listed(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let f = habits(cx, &ws, &a);
    std::fs::remove_dir(&f.big).unwrap();

    jump_to(cx, window, &ws, "proj");
    assert_eq!(jump_list(cx, &ws), [f.small]);
}

#[gpui_kit::test]
fn one_entry_can_be_removed_and_the_removal_is_saved(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let f = habits(cx, &ws, &a);

    jump_to(cx, window, &ws, "proj");
    keys(cx, window, "down");
    click(cx, window, "jump-remove-0");
    assert_eq!(jump_list(cx, &ws), std::slice::from_ref(&f.small));
    assert_eq!(pane_path(cx, &ws, 0), a);
    click(cx, window, "jump-remove-0");
    assert!(jump_list(cx, &ws).is_empty());
    keys(cx, window, "enter");
    assert_eq!(overlays(cx, &ws), ["palette"]);
    assert_eq!(pane_path(cx, &ws, 0), a);

    let saved = oryn_core::frecency::Frecency::load_from(&data_dir().join("frecency.json"));
    assert!(
        saved
            .query("proj", oryn_core::recent::now_ms(), 5)
            .is_empty()
    );
    assert!(
        !saved
            .query("other", oryn_core::recent::now_ms(), 5)
            .is_empty()
    );
}

#[gpui_kit::test]
fn clear_history_empties_the_list(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    habits(cx, &ws, &a);

    run_command(cx, window, "Clear Folder History");
    assert_eq!(
        pane_notice(cx, &ws).as_deref(),
        Some("Folder history cleared.")
    );
    jump_to(cx, window, &ws, "");
    assert!(jump_list(cx, &ws).is_empty());
    keys(cx, window, "down enter");
    assert_eq!(pane_path(cx, &ws, 0), a);
    keys(cx, window, "escape");

    let saved = oryn_core::frecency::Frecency::load_from(&data_dir().join("frecency.json"));
    assert!(saved.is_empty());
}

#[gpui_kit::test]
fn the_history_survives_a_restart(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (first, ws) = open(cx, &a, &b);
    let f = habits(cx, &ws, &a);
    cx.update_window(first, |_, w, _| w.remove_window())
        .unwrap();
    cx.run_until_parked();

    let (window, again) = open(cx, &b, &b);
    jump_to(cx, window, &again, "proj");
    assert_eq!(jump_list(cx, &again), [f.big.clone(), f.small]);
    keys(cx, window, "enter");
    assert_eq!(pane_path(cx, &again, 0), f.big);
}

#[gpui_kit::test]
fn the_palette_offers_jump_to_folder_and_opens_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let f = habits(cx, &ws, &a);

    run_command(cx, window, "Jump to Folder");
    assert_eq!(overlays(cx, &ws), ["palette"]);
    assert!(jump_list(cx, &ws).contains(&f.big));
}

#[gpui_kit::test]
fn go_to_folder_suggests_frequent_folders_as_you_type(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let f = habits(cx, &ws, &a);

    send(cx, window, crate::actions::GoToPath);
    assert!(goto_list(cx, &ws).is_empty());
    keys(cx, window, &typed("proj"));
    assert_eq!(goto_list(cx, &ws), [f.big.clone(), f.small.clone()]);
    bounds_of(cx, window, "goto-suggestion-1");
    click(cx, window, "goto-suggestion-1");
    assert_eq!(pane_path(cx, &ws, 0), f.small);
    assert!(goto_list(cx, &ws).is_empty());

    send(cx, window, crate::actions::GoToPath);
    keys(cx, window, &typed("proj"));
    keys(cx, window, "down down up enter");
    assert_eq!(pane_path(cx, &ws, 0), f.big);

    send(cx, window, crate::actions::GoToPath);
    keys(cx, window, &typed("proj"));
    keys(cx, window, "enter");
    assert_eq!(overlays(cx, &ws), ["dialog"]);
    assert_eq!(pane_path(cx, &ws, 0), f.big);
}

#[gpui_kit::test]
fn a_password_typed_in_another_dialog_finds_no_folders(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    habits(cx, &ws, &a);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::CompressZipWithPassword);
    keys(cx, window, &typed("proj"));
    assert_eq!(dialog_text(cx, &ws), "proj");
    assert!(goto_list(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn go_to_folder_does_not_suggest_for_a_folder_that_exists(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let f = habits(cx, &ws, &a);

    send(cx, window, crate::actions::GoToPath);
    let big = f.big.to_str().unwrap();
    cx.update_window(window, |_, w, cx| {
        ws.update(cx, |ws, cx| {
            ws.set_dialog_value(&big[..big.len() - 1], w, cx)
        })
    })
    .unwrap();
    keys(cx, window, "g");
    assert_eq!(dialog_text(cx, &ws), big);
    assert!(goto_list(cx, &ws).is_empty());
}

#[gpui_kit::test]
fn the_arrow_keys_pick_a_command_in_the_palette_and_do_nothing_in_other_dialogs(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");

    send(cx, window, crate::actions::OpenPalette);
    keys(cx, window, "down enter");
    assert_eq!(dialog_kind_of(cx, &ws), Some("open-with"));
    keys(cx, window, "down up");
    assert_eq!(dialog_kind_of(cx, &ws), Some("open-with"));
}
