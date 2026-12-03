use super::*;
use crate::actions::{ConfirmPrompt, CopyToOther, PasteItems, RenameItem};
use gpui_kit::ClipboardItem;

fn type_over(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) {
    VisualTestContext::from_window(window, cx).simulate_input(text);
    cx.run_until_parked();
}

fn new_name(cx: &mut TestAppContext, make: impl Fn(&Path), name: &str, typed: &str) -> String {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::remove_file(a.join("notes.txt")).unwrap();
    make(&a.join(name));
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, name);
    send(cx, window, RenameItem);
    type_over(cx, window, typed);
    click(cx, window, "dialog-Rename");
    settle(cx, &ws, 0);
    let renamed = std::fs::read_dir(&a).unwrap().next().unwrap().unwrap();
    renamed.file_name().into_string().unwrap()
}

fn file(path: &Path) {
    std::fs::write(path, "hello").unwrap();
}

fn folder(path: &Path) {
    std::fs::create_dir(path).unwrap();
}

#[gpui_kit::test]
fn typing_a_new_name_keeps_the_extension(cx: &mut TestAppContext) {
    assert_eq!(new_name(cx, file, "photo.jpg", "beach"), "beach.jpg");
}

#[gpui_kit::test]
fn only_the_last_extension_stays(cx: &mut TestAppContext) {
    assert_eq!(new_name(cx, file, "site.tar.gz", "backup"), "backup.gz");
}

#[gpui_kit::test]
fn a_name_in_another_alphabet_keeps_its_extension(cx: &mut TestAppContext) {
    assert_eq!(new_name(cx, file, "фото é.jpg", "beach"), "beach.jpg");
}

#[gpui_kit::test]
fn a_file_without_an_extension_gets_the_whole_new_name(cx: &mut TestAppContext) {
    assert_eq!(new_name(cx, file, "README", "LICENSE"), "LICENSE");
}

#[gpui_kit::test]
fn a_name_that_starts_with_a_dot_is_replaced_whole(cx: &mut TestAppContext) {
    assert_eq!(new_name(cx, file, ".env", "settings"), "settings");
}

#[gpui_kit::test]
fn a_folder_name_with_a_dot_is_replaced_whole(cx: &mut TestAppContext) {
    assert_eq!(new_name(cx, folder, "v1.2", "old"), "old");
}

#[gpui_kit::test]
fn a_pasted_file_keeps_its_extension(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cx.write_to_clipboard(ClipboardItem::new_string("text".into()));
    send(cx, window, PasteItems);
    settle(cx, &ws, 0);
    type_over(cx, window, "snippet");
    assert_eq!(dialog_text(cx, &ws), "snippet.txt");
}

#[gpui_kit::test]
fn a_copy_under_a_new_name_keeps_its_extension(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    file(&b.join("notes.txt"));
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, CopyToOther);
    send(cx, window, ConfirmPrompt);
    click(cx, window, "dialog-Rename\u{2026}");
    type_over(cx, window, "second");
    assert_eq!(dialog_text(cx, &ws), "second.txt");
}

#[gpui_kit::test]
fn a_folder_copy_gets_the_whole_new_name(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    folder(&a.join("v1.2"));
    folder(&b.join("v1.2"));
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "v1.2");
    send(cx, window, CopyToOther);
    send(cx, window, ConfirmPrompt);
    click(cx, window, "dialog-Rename\u{2026}");
    type_over(cx, window, "old");
    assert_eq!(dialog_text(cx, &ws), "old");
}
