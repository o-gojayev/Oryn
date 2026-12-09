use std::fs;
use std::io::{Read, Write};

use oryn_core::services::zip_lock;
use zip::unstable::write::FileOptionsExt;
use zip::write::SimpleFileOptions;

use super::*;

const AES_FIELD: [u8; 2] = [0x01, 0x99];

fn made_up() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{now:x}{next}")
}

fn locked_zip(path: &Path, aes: bool, password: &str) {
    let mut writer = zip::ZipWriter::new(fs::File::create(path).unwrap());
    let plain = SimpleFileOptions::default();
    let options = if aes {
        plain.with_aes_encryption(zip::AesMode::Aes256, password)
    } else {
        plain
            .with_deprecated_encryption(password.as_bytes())
            .unwrap()
    };
    writer.start_file("docs/plan.txt", options).unwrap();
    writer.write_all(b"the plan").unwrap();
    writer.start_file("top.txt", options).unwrap();
    writer.write_all(b"on top").unwrap();
    writer.finish().unwrap();
}

fn mixed_zip(path: &Path, entries: &[(&str, &str, &str)]) {
    let mut writer = zip::ZipWriter::new(fs::File::create(path).unwrap());
    for (name, text, password) in entries {
        let options =
            SimpleFileOptions::default().with_aes_encryption(zip::AesMode::Aes256, password);
        writer.start_file(*name, options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap();
}

fn read_locked(path: &Path, name: &str, password: &str) -> String {
    let mut archive = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    assert!(
        archive.by_name(name).is_err(),
        "{name} opened without a password"
    );
    let mut text = String::new();
    archive
        .by_name_decrypt(name, password.as_bytes())
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn type_twice(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    first: &str,
    second: &str,
) {
    type_into_dialog(cx, window, ws, first);
    cx.update_window(window, |_, w, cx| {
        ws.update(cx, |ws, cx| ws.set_dialog_repeat(second, w, cx))
    })
    .unwrap();
}

fn hint(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    frame(cx, window);
    VisualTestContext::from_window(window, cx)
        .debug_bounds("cipher-hint")
        .is_some()
}

fn row_names_now(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> {
    cx.update(|cx| {
        ws.read(cx)
            .pane_at(0)
            .read(cx)
            .rows
            .iter()
            .map(|r| r.name.to_string())
            .collect()
    })
}

fn dialog_title(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Option<String> {
    cx.update(|cx| ws.read(cx).dialog_title())
}

fn asks_for(name: &str) -> Option<String> {
    Some(format!("Password for \u{201c}{name}\u{201d}"))
}

fn unlock_with(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    password: &str,
) {
    type_into_dialog(cx, window, ws, password);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
}

fn last_opened(name: &str) -> PathBuf {
    crate::opener::OPENED
        .lock()
        .iter()
        .rev()
        .find(|path| path.file_name().is_some_and(|n| n == name))
        .cloned()
        .expect("the file was opened")
}

fn keys(cx: &mut TestAppContext, window: AnyWindowHandle, keystrokes: &str) {
    VisualTestContext::from_window(window, cx).simulate_keystrokes(keystrokes);
    cx.run_until_parked();
}

fn focused_cipher(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
) -> Option<usize> {
    cx.update_window(window, |_, w, cx| {
        ws.read(cx)
            .cipher_focus
            .iter()
            .position(|f| f.is_focused(w))
    })
    .unwrap()
}

fn cipher_hint(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> &'static str {
    cx.update(|cx| ws.read(cx).cipher_hint())
        .expect("the compress dialog is open")
}

fn no_saved_copy(password: &str) {
    for entry in fs::read_dir(data_dir()).unwrap() {
        let path = entry.unwrap().path();
        if let Ok(text) = fs::read(&path) {
            let found = text
                .windows(password.len())
                .any(|w| w == password.as_bytes());
            assert!(!found, "{} holds the password", path.display());
        }
    }
}

#[gpui_kit::test]
fn compress_with_password_makes_an_aes_zip_and_refuses_an_empty_or_mismatched_password(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    fs::create_dir_all(a.join("docs")).unwrap();
    fs::write(a.join("docs").join("plan.txt"), "the plan").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "docs");
    send(cx, window, crate::actions::CompressZipWithPassword);
    assert_eq!(dialog_kind_of(cx, &ws), Some("zip-password"));
    assert!(hint(cx, window));
    assert!(cipher_hint(cx, &ws).ends_with("File names stay visible without the password."));

    send(cx, window, crate::actions::ConfirmPrompt);
    assert_eq!(dialog_error(cx, &ws).as_deref(), Some("Type a password."));
    let password = made_up();
    type_twice(cx, window, &ws, &password, &format!("{password}x"));
    click(cx, window, "dialog-Compress");
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("The passwords don't match.")
    );
    assert!(!a.join("docs.zip").exists());

    let spaced = format!(" {password} ");
    type_twice(cx, window, &ws, &spaced, &spaced);
    VisualTestContext::from_window(window, cx).simulate_keystrokes("enter");
    cx.run_until_parked();

    let zip = a.join("docs.zip");
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(cx.update(|cx| ws.read(cx).cipher_hint()), None);
    assert_eq!(read_locked(&zip, "docs/plan.txt", &spaced), "the plan");
    let bytes = fs::read(&zip).unwrap();
    assert!(bytes.windows(2).any(|w| w == AES_FIELD));
    assert_eq!(dialog_text(cx, &ws), "");
    no_saved_copy(&password);
}

#[gpui_kit::test]
fn compress_with_password_can_use_zipcrypto(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::CompressZipWithPassword);
    click(cx, window, "cipher-zipcrypto");
    click(cx, window, "cipher-aes");
    click(cx, window, "cipher-zipcrypto");
    let password = made_up();
    type_twice(cx, window, &ws, &password, &password);
    send(cx, window, crate::actions::ConfirmPrompt);

    let zip = a.join("notes.zip");
    assert_eq!(read_locked(&zip, "notes.txt", &password), "hello");
    let bytes = fs::read(&zip).unwrap();
    assert!(!bytes.windows(2).any(|w| w == AES_FIELD));
}

#[gpui_kit::test]
fn a_locked_zip_asks_once_then_browses_previews_and_copies_out(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let zip = a.join("vault.zip");
    let password = made_up();
    locked_zip(&zip, true, &password);
    let (window, ws) = open(cx, &a, &b);
    double_click(cx, window, "row-vault.zip");
    assert_eq!(dialog_kind_of(cx, &ws), Some("unlock"));
    assert_eq!(pane_path(cx, &ws, 0), a);

    send(cx, window, crate::actions::ConfirmPrompt);
    assert_eq!(dialog_error(cx, &ws).as_deref(), Some("Type the password."));
    type_into_dialog(cx, window, &ws, &password);
    click(cx, window, "dialog-Unlock");
    cx.run_until_parked();

    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(pane_path(cx, &ws, 0), zip);
    assert_eq!(row_names_now(cx, &ws), ["docs", "top.txt"]);

    cursor_to(cx, &ws, "top.txt");
    send(cx, window, crate::actions::QuickLook);
    let view = cx
        .update(|cx| ws.read(cx).quick_view())
        .expect("quick view");
    let lines = cx.update(|cx| view.read(cx).text_lines().map(|l| l.to_vec()));
    assert_eq!(lines.unwrap()[0].as_ref(), "on top");
    send(cx, window, crate::actions::QuickLook);

    double_click(cx, window, "row-docs");
    assert_eq!(dialog_kind_of(cx, &ws), None);
    cursor_to(cx, &ws, "plan.txt");
    send(cx, window, crate::actions::CopyToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    assert_eq!(fs::read_to_string(b.join("plan.txt")).unwrap(), "the plan");
    assert!(!zip_lock::needs_password(&zip));
    no_saved_copy(&password);

    send(cx, window, crate::actions::GoParent);
    send(cx, window, crate::actions::GoParent);
    assert_eq!(pane_path(cx, &ws, 0), a);
    assert!(zip_lock::needs_password(&zip));
}

#[gpui_kit::test]
fn a_wrong_password_says_so_and_asks_again(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let zip = a.join("old.zip");
    let password = format!(" {} ", made_up());
    locked_zip(&zip, false, &password);
    let (window, ws) = open(cx, &a, &b);
    double_click(cx, window, "row-old.zip");
    type_into_dialog(cx, window, &ws, &format!("{password}x"));
    send(cx, window, crate::actions::ConfirmPrompt);

    assert_eq!(dialog_kind_of(cx, &ws), Some("unlock"));
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("Wrong password. Try again.")
    );
    assert_eq!(dialog_text(cx, &ws), "");
    assert_eq!(pane_path(cx, &ws, 0), a);

    type_into_dialog(cx, window, &ws, &password);
    send(cx, window, crate::actions::ConfirmPrompt);
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(pane_path(cx, &ws, 0), zip);
    assert_eq!(row_names_now(cx, &ws), ["docs", "top.txt"]);
}

#[gpui_kit::test]
fn extract_of_a_locked_zip_asks_for_its_password_and_then_forgets_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let zip = a.join("pack.zip");
    let password = made_up();
    locked_zip(&zip, true, &password);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "pack.zip");
    send(cx, window, crate::actions::ExtractHere);
    assert_eq!(dialog_kind_of(cx, &ws), Some("unlock"));
    assert!(!a.join("pack").exists());

    type_into_dialog(cx, window, &ws, &password);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();

    assert_eq!(failed_lines(cx, &ws), None);
    let out = a.join("pack");
    assert_eq!(
        fs::read_to_string(out.join("docs").join("plan.txt")).unwrap(),
        "the plan"
    );
    assert_eq!(fs::read_to_string(out.join("top.txt")).unwrap(), "on top");
    assert!(zip_lock::needs_password(&zip));
}

#[gpui_kit::test]
fn an_archive_that_vanished_before_the_check_names_the_problem(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let zip = a.join("gone.zip");
    let password = made_up();
    locked_zip(&zip, true, &password);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "gone.zip");
    send(cx, window, crate::actions::ExtractHere);
    fs::remove_file(&zip).unwrap();
    type_into_dialog(cx, window, &ws, &password);
    send(cx, window, crate::actions::ConfirmPrompt);

    assert_eq!(dialog_kind_of(cx, &ws), Some("unlock"));
    assert!(dialog_error(cx, &ws).is_some_and(|e| !e.contains(&password)));
    send(cx, window, crate::actions::CancelPrompt);
    assert_eq!(dialog_kind_of(cx, &ws), None);
}

#[gpui_kit::test]
fn compress_with_password_needs_a_selection_outside_an_archive(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let zip = a.join("plain.zip");
    make_zip(&zip);
    let (window, ws) = open(cx, &b, &a);
    send(cx, window, crate::actions::CompressZipWithPassword);
    assert_eq!(dialog_kind_of(cx, &ws), None);

    cx.update(|cx| {
        let pane = ws.read(cx).pane_at(0);
        pane.update(cx, |p, cx| p.navigate(zip.clone(), cx));
    });
    cx.run_until_parked();
    cursor_to(cx, &ws, "top.txt");
    send(cx, window, crate::actions::CompressZipWithPassword);
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(pane_path(cx, &ws, 0), zip);
}

#[gpui_kit::test]
fn the_lock_is_picked_with_the_arrow_keys_after_tab(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::CompressZipWithPassword);
    let password = made_up();
    type_twice(cx, window, &ws, &password, &password);
    assert_eq!(focused_cipher(cx, window, &ws), None);

    keys(cx, window, "tab");
    assert_eq!(focused_cipher(cx, window, &ws), Some(0));
    assert!(cipher_hint(cx, &ws).starts_with("Strong."));
    keys(cx, window, "right");
    assert_eq!(focused_cipher(cx, window, &ws), Some(1));
    assert!(cipher_hint(cx, &ws).starts_with("Weak:"));
    keys(cx, window, "left");
    assert_eq!(focused_cipher(cx, window, &ws), Some(0));
    assert!(cipher_hint(cx, &ws).starts_with("Strong."));
    keys(cx, window, "right");
    click(cx, window, "cipher-aes");
    assert_eq!(focused_cipher(cx, window, &ws), Some(0));
    keys(cx, window, "right");
    send(cx, window, crate::actions::ConfirmPrompt);

    let zip = a.join("notes.zip");
    assert_eq!(read_locked(&zip, "notes.txt", &password), "hello");
    assert!(!fs::read(&zip).unwrap().windows(2).any(|w| w == AES_FIELD));
}

#[gpui_kit::test]
fn a_zip_with_two_passwords_asks_for_the_second_and_extracts_everything(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let zip = a.join("two.zip");
    let (first, second) = (made_up(), made_up());
    mixed_zip(
        &zip,
        &[
            ("small.txt", "small", &first),
            ("big.txt", "a bigger text", &second),
        ],
    );
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "two.zip");
    send(cx, window, crate::actions::ExtractHere);
    assert_eq!(dialog_title(cx, &ws), asks_for("two.zip"));
    unlock_with(cx, window, &ws, &first);

    assert_eq!(dialog_title(cx, &ws), asks_for("big.txt"));
    assert!(!a.join("two").exists());
    assert_eq!(
        failed_lines(cx, &ws),
        Some(vec![
            "two.zip: \u{201c}big.txt\u{201d} needs a password.".to_string()
        ])
    );
    unlock_with(cx, window, &ws, &first);
    assert_eq!(dialog_title(cx, &ws), asks_for("big.txt"));
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("Wrong password. Try again.")
    );
    unlock_with(cx, window, &ws, &second);

    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(failed_lines(cx, &ws), None);
    let out = a.join("two");
    assert_eq!(fs::read_to_string(out.join("small.txt")).unwrap(), "small");
    assert_eq!(
        fs::read_to_string(out.join("big.txt")).unwrap(),
        "a bigger text"
    );
    assert!(zip_lock::needs_password(&zip));
}

#[gpui_kit::test]
fn a_replaced_zip_asks_for_its_new_password_instead_of_failing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, _b) = dirs();
    let zip = a.join("vault.zip");
    let (old, new, newest) = (made_up(), made_up(), made_up());
    locked_zip(&zip, true, &old);
    let (window, ws) = open(cx, &a, &a);
    navigate_pane(cx, &ws, 0, zip.clone());
    unlock_with(cx, window, &ws, &old);
    assert_eq!(pane_path(cx, &ws, 0), zip);

    locked_zip(&zip, true, &new);
    stamp(&zip, 1_000_000_000);
    cursor_to(cx, &ws, "top.txt");
    send(cx, window, crate::actions::OpenEntry);
    cx.run_until_parked();
    assert_eq!(dialog_title(cx, &ws), asks_for("top.txt"));
    unlock_with(cx, window, &ws, &new);
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(
        fs::read_to_string(last_opened("top.txt")).unwrap(),
        "on top"
    );

    locked_zip(&zip, true, &newest);
    stamp(&zip, 1_100_000_000);
    send(cx, window, crate::actions::SwitchPane);
    cursor_in(cx, &ws, 1, "vault.zip");
    send(cx, window, crate::actions::ExtractHere);
    cx.run_until_parked();
    assert_eq!(dialog_title(cx, &ws), asks_for("vault.zip"));
    unlock_with(cx, window, &ws, &newest);
    assert_eq!(failed_lines(cx, &ws), None);
    assert_eq!(
        fs::read_to_string(a.join("vault").join("top.txt")).unwrap(),
        "on top"
    );
}

#[gpui_kit::test]
fn previewing_or_opening_a_file_under_another_password_asks_for_that_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let zip = a.join("mix.zip");
    let (first, second, third) = (made_up(), made_up(), made_up());
    mixed_zip(
        &zip,
        &[
            ("a.txt", "a", &first),
            ("b.txt", "bee text", &second),
            ("c.txt", "sea text", &third),
        ],
    );
    let (window, ws) = open(cx, &a, &b);
    double_click(cx, window, "row-mix.zip");
    unlock_with(cx, window, &ws, &first);
    assert_eq!(row_names_now(cx, &ws), ["a.txt", "b.txt", "c.txt"]);

    cursor_to(cx, &ws, "b.txt");
    send(cx, window, crate::actions::QuickLook);
    assert_eq!(dialog_title(cx, &ws), asks_for("b.txt"));
    assert!(cx.update(|cx| ws.read(cx).quick_view()).is_none());
    unlock_with(cx, window, &ws, &second);
    let view = cx
        .update(|cx| ws.read(cx).quick_view())
        .expect("quick view");
    let lines = cx.update(|cx| view.read(cx).text_lines().map(|l| l.to_vec()));
    assert_eq!(lines.unwrap()[0].as_ref(), "bee text");
    send(cx, window, crate::actions::QuickLook);

    cursor_to(cx, &ws, "c.txt");
    send(cx, window, crate::actions::OpenEntry);
    cx.run_until_parked();
    assert_eq!(dialog_title(cx, &ws), asks_for("c.txt"));
    unlock_with(cx, window, &ws, &second);
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("Wrong password. Try again.")
    );
    unlock_with(cx, window, &ws, &third);
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(
        fs::read_to_string(last_opened("c.txt")).unwrap(),
        "sea text"
    );

    fs::write(&zip, b"no longer a zip").unwrap();
    cursor_to(cx, &ws, "a.txt");
    send(cx, window, crate::actions::QuickLook);
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert!(cx.update(|cx| ws.read(cx).quick_view()).is_none());
}

#[gpui_kit::test]
fn copying_out_under_another_password_asks_for_it_and_leaves_no_partial_copy(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let zip = a.join("set.zip");
    let (first, second, third) = (made_up(), made_up(), made_up());
    mixed_zip(
        &zip,
        &[
            ("docs/a.txt", "a", &first),
            ("solo.txt", "solo text", &second),
            ("docs/b.txt", "bee text", &third),
        ],
    );
    fs::write(b.join("solo.txt"), "old").unwrap();
    let (window, ws) = open(cx, &a, &b);
    double_click(cx, window, "row-set.zip");
    unlock_with(cx, window, &ws, &first);

    cursor_to(cx, &ws, "solo.txt");
    send(cx, window, crate::actions::CopyToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    assert_eq!(dialog_title(cx, &ws), asks_for("solo.txt"));
    assert!(!b.join("solo (2).txt").exists());
    unlock_with(cx, window, &ws, &second);
    assert_eq!(fs::read_to_string(b.join("solo.txt")).unwrap(), "old");
    assert_eq!(
        fs::read_to_string(b.join("solo (2).txt")).unwrap(),
        "solo text"
    );

    cursor_to(cx, &ws, "docs");
    send(cx, window, crate::actions::CopyToOther);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    assert_eq!(dialog_title(cx, &ws), asks_for("docs/b.txt"));
    assert!(!b.join("docs").exists());
    unlock_with(cx, window, &ws, &third);
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(failed_lines(cx, &ws), None);
    assert_eq!(
        fs::read_to_string(b.join("docs").join("a.txt")).unwrap(),
        "a"
    );
    assert_eq!(
        fs::read_to_string(b.join("docs").join("b.txt")).unwrap(),
        "bee text"
    );
}

#[gpui_kit::test]
fn decrypted_copies_go_when_the_zip_is_left_or_at_quit_and_plain_ones_stay(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let zip = a.join("vault.zip");
    let password = made_up();
    locked_zip(&zip, true, &password);
    make_zip(&a.join("bundle.zip"));
    let (window, ws) = open(cx, &a, &b);
    double_click(cx, window, "row-vault.zip");
    unlock_with(cx, window, &ws, &password);
    cursor_to(cx, &ws, "top.txt");
    send(cx, window, crate::actions::OpenEntry);
    cx.run_until_parked();
    let copy = last_opened("top.txt");
    assert!(crate::opener::is_temp_copy(&copy));
    assert_eq!(fs::read_to_string(&copy).unwrap(), "on top");

    send(cx, window, crate::actions::GoParent);
    assert_eq!(pane_path(cx, &ws, 0), a);
    assert!(!copy.exists());
    assert!(!copy.parent().unwrap().exists());

    double_click(cx, window, "row-bundle.zip");
    cursor_to(cx, &ws, "top.txt");
    send(cx, window, crate::actions::OpenEntry);
    cx.run_until_parked();
    let kept = last_opened("top.txt");
    assert_eq!(fs::read_to_string(&kept).unwrap(), "top");
    send(cx, window, crate::actions::GoParent);
    assert!(kept.exists());

    double_click(cx, window, "row-vault.zip");
    unlock_with(cx, window, &ws, &password);
    cursor_to(cx, &ws, "top.txt");
    send(cx, window, crate::actions::OpenEntry);
    cx.run_until_parked();
    let held = last_opened("top.txt");
    assert_eq!(fs::read_to_string(&held).unwrap(), "on top");
    cx.quit();
    assert!(!held.exists());
    assert!(kept.exists());
    fs::remove_dir_all(kept.parent().unwrap()).unwrap();
}

#[gpui_kit::test]
fn a_locked_zip_opened_behind_a_dialog_leaves_that_dialog_alone(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let zip = b.join("vault.zip");
    locked_zip(&zip, true, &made_up());
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::RenameItem);
    assert_eq!(dialog_kind_of(cx, &ws), Some("rename"));

    navigate_pane(cx, &ws, 1, zip.clone());
    assert_eq!(dialog_kind_of(cx, &ws), Some("rename"));
    assert_eq!(pane_path(cx, &ws, 1), b);
    let error = cx.update(|cx| ws.read(cx).pane_at(1).read(cx).error.clone());
    assert_eq!(
        error.map(|e| e.to_string()).as_deref(),
        Some("Can't open this folder: This archive needs a password.")
    );

    send(cx, window, crate::actions::CancelPrompt);
    navigate_pane(cx, &ws, 1, zip);
    assert_eq!(dialog_kind_of(cx, &ws), Some("unlock"));
}

#[gpui_kit::test]
fn a_wrong_password_checked_behind_a_new_dialog_leaves_that_dialog_alone(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let zip = b.join("vault.zip");
    let password = made_up();
    locked_zip(&zip, true, &password);
    let (window, ws) = open(cx, &a, &b);
    navigate_pane(cx, &ws, 1, zip.clone());
    assert_eq!(dialog_kind_of(cx, &ws), Some("unlock"));
    type_into_dialog(cx, window, &ws, &format!("{password}x"));
    cx.update_window(window, |_, w, cx| {
        w.dispatch_action(Box::new(crate::actions::ConfirmPrompt), cx);
    })
    .unwrap();
    assert_eq!(dialog_kind_of(cx, &ws), None);

    cursor_to(cx, &ws, "notes.txt");
    cursor_in(cx, &ws, 1, "vault.zip");
    send(cx, window, crate::actions::RenameItem);
    assert_eq!(dialog_kind_of(cx, &ws), Some("rename"));
    assert_eq!(dialog_error(cx, &ws), None);
    assert_eq!(pane_path(cx, &ws, 1), b);
    let told = [0, 1].map(|side| notice_of(cx, &ws, side));
    assert!(
        told.iter()
            .any(|n| n.as_deref() == Some("Wrong password. Try again.")),
        "{told:?}"
    );
}

#[gpui_kit::test]
fn an_extract_that_meets_another_dialog_keeps_a_failed_entry_to_retry(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let zip = a.join("pack.zip");
    locked_zip(&zip, true, &made_up());
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "pack.zip");
    cx.update_window(window, |_, w, cx| {
        w.dispatch_action(Box::new(crate::actions::ExtractHere), cx);
    })
    .unwrap();
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::RenameItem);
    cx.run_until_parked();

    assert_eq!(dialog_kind_of(cx, &ws), Some("rename"));
    let failed = failed_lines(cx, &ws).expect("the extract is kept to retry");
    assert!(
        failed.iter().any(|line| line.contains("pack.zip")),
        "{failed:?}"
    );
    assert!(!a.join("pack").exists());
}

#[gpui_kit::test]
fn quick_view_asks_for_the_password_of_the_next_file_and_shows_it(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let zip = a.join("set.zip");
    let (first, second) = (made_up(), made_up());
    mixed_zip(
        &zip,
        &[("a.txt", "a text", &first), ("b.txt", "bee text", &second)],
    );
    let (window, ws) = open(cx, &a, &b);
    double_click(cx, window, "row-set.zip");
    unlock_with(cx, window, &ws, &first);
    cursor_to(cx, &ws, "a.txt");
    send(cx, window, crate::actions::QuickLook);
    assert!(overlays(cx, &ws).contains(&"quick"));

    keys(cx, window, "down");
    assert_eq!(dialog_title(cx, &ws), asks_for("b.txt"));
    cursor_to(cx, &ws, "a.txt");
    unlock_with(cx, window, &ws, &second);
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert!(overlays(cx, &ws).contains(&"quick"));
    let shown = cx.update(|cx| ws.read(cx).quick_path(cx));
    assert_eq!(
        fs::read_to_string(shown.expect("quick view shows a file")).unwrap(),
        "bee text"
    );
}
