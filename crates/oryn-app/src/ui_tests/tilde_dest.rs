use super::*;
use crate::actions::{CopyToOther, MoveToOther};

#[gpui_kit::test]
fn the_copy_dialog_takes_a_folder_under_tilde(cx: &mut TestAppContext) {
    let _serial = serial();
    let _home = HomeGuard::new();
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    std::fs::create_dir_all(home.join("dest")).unwrap();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, CopyToOther);
    type_into_dialog(cx, window, &ws, "~/dest");
    click(cx, window, "dialog-Copy");
    cx.run_until_parked();
    assert!(home.join("dest/notes.txt").is_file());
    assert!(a.join("notes.txt").is_file());
}

#[gpui_kit::test]
fn the_move_dialog_takes_tilde_alone(cx: &mut TestAppContext) {
    let _serial = serial();
    let _home = HomeGuard::new();
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, MoveToOther);
    type_into_dialog(cx, window, &ws, "~");
    click(cx, window, "dialog-Move");
    cx.run_until_parked();
    assert!(home.join("notes.txt").is_file());
    assert!(!a.join("notes.txt").exists());
}
