use std::fs;

use age::secrecy::ExposeSecret;

use super::*;

fn made_up() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{now:x}{next}")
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

fn confirm_with(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    text: &str,
) {
    type_into_dialog(cx, window, ws, text);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
}

fn dialog_title(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Option<String> {
    cx.update(|cx| ws.read(cx).dialog_title())
}

fn listed(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn encrypt_with_passphrase(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    name: &str,
    passphrase: &str,
) {
    cursor_to(cx, ws, name);
    send(cx, window, crate::actions::EncryptFiles);
    type_twice(cx, window, ws, passphrase, passphrase);
    click(cx, window, "dialog-Encrypt");
    cx.run_until_parked();
}

fn key_pair(dir: &Path, name: &str) -> (PathBuf, String) {
    let identity = age::pq::Identity::generate();
    let file = dir.join(name);
    fs::write(&file, identity.to_string().expose_secret()).unwrap();
    (file, identity.to_public().to_string())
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

#[gpui_kit::test]
fn a_file_encrypted_with_a_passphrase_decrypts_only_with_that_passphrase(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::OpenContextMenu);
    assert!(cx.update(|cx| ws.read(cx).menu_has("Encrypt\u{2026}")));
    assert!(!cx.update(|cx| ws.read(cx).menu_has("Decrypt\u{2026}")));
    click(cx, window, "menu-Encrypt\u{2026}");
    assert_eq!(dialog_kind_of(cx, &ws), Some("seal"));
    assert_eq!(dialog_title(cx, &ws).as_deref(), Some("Encrypt notes.txt"));

    send(cx, window, crate::actions::ConfirmPrompt);
    assert_eq!(dialog_error(cx, &ws).as_deref(), Some("Type a password."));
    let passphrase = format!(" {} ", made_up());
    type_twice(cx, window, &ws, &passphrase, "other");
    click(cx, window, "dialog-Encrypt");
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("The passwords don't match.")
    );
    type_twice(cx, window, &ws, &passphrase, &passphrase);
    click(cx, window, "dialog-Encrypt");
    cx.run_until_parked();

    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(dialog_text(cx, &ws), "");
    let sealed = a.join("notes.txt.age");
    let bytes = fs::read(&sealed).unwrap();
    assert!(bytes.starts_with(b"age-encryption.org/v1\n-> scrypt "));
    assert!(!bytes.windows(5).any(|w| w == b"hello"));
    fs::remove_file(a.join("notes.txt")).unwrap();
    send(cx, window, crate::actions::RefreshPanes);

    cursor_to(cx, &ws, "notes.txt.age");
    send(cx, window, crate::actions::OpenContextMenu);
    click(cx, window, "menu-Decrypt\u{2026}");
    assert_eq!(dialog_kind_of(cx, &ws), Some("unseal"));
    send(cx, window, crate::actions::ConfirmPrompt);
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("Type the passphrase.")
    );
    confirm_with(cx, window, &ws, passphrase.trim());
    assert_eq!(dialog_kind_of(cx, &ws), Some("unseal"));
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("Wrong passphrase. Try again.")
    );
    assert_eq!(dialog_text(cx, &ws), "");
    assert_eq!(listed(&a), ["notes.txt.age"]);

    confirm_with(cx, window, &ws, &passphrase);
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(failed_lines(cx, &ws), None);
    assert_eq!(fs::read_to_string(a.join("notes.txt")).unwrap(), "hello");
    assert_eq!(listed(&a), ["notes.txt", "notes.txt.age"]);
}

#[gpui_kit::test]
fn an_existing_result_asks_before_it_is_replaced(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let passphrase = made_up();
    encrypt_with_passphrase(cx, window, &ws, "notes.txt", &passphrase);
    fs::write(a.join("notes.txt"), "changed").unwrap();
    send(cx, window, crate::actions::RefreshPanes);

    let decrypt = |cx: &mut TestAppContext| {
        cursor_to(cx, &ws, "notes.txt.age");
        send(cx, window, crate::actions::DecryptFiles);
        confirm_with(cx, window, &ws, &passphrase);
        assert_eq!(dialog_kind_of(cx, &ws), Some("seal-clash"));
    };
    decrypt(cx);
    assert_eq!(
        dialog_title(cx, &ws).as_deref(),
        Some("1 item already exists")
    );
    click(cx, window, "dialog-Skip");
    cx.run_until_parked();
    assert_eq!(fs::read_to_string(a.join("notes.txt")).unwrap(), "changed");

    decrypt(cx);
    send(cx, window, crate::actions::ConfirmPrompt);
    cx.run_until_parked();
    assert_eq!(
        fs::read_to_string(a.join("notes (2).txt")).unwrap(),
        "hello"
    );

    decrypt(cx);
    send(cx, window, crate::actions::CancelPrompt);
    cx.run_until_parked();
    assert_eq!(fs::read_to_string(a.join("notes.txt")).unwrap(), "changed");

    decrypt(cx);
    click(cx, window, "dialog-Replace");
    cx.run_until_parked();
    assert_eq!(fs::read_to_string(a.join("notes.txt")).unwrap(), "hello");
    assert_eq!(listed(&a), ["notes (2).txt", "notes.txt", "notes.txt.age"]);

    encrypt_with_passphrase(cx, window, &ws, "notes.txt", &passphrase);
    assert_eq!(dialog_kind_of(cx, &ws), Some("seal-clash"));
    click(cx, window, "dialog-Keep Both");
    cx.run_until_parked();
    assert_eq!(
        listed(&a),
        [
            "notes (2).txt",
            "notes.txt",
            "notes.txt (2).age",
            "notes.txt.age"
        ]
    );
}

#[gpui_kit::test]
fn public_keys_lock_a_file_that_only_the_matching_key_file_opens(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (mine, public) = key_pair(&b, "mine.key");
    let (theirs, _) = key_pair(&b, "theirs.key");
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::EncryptFiles);
    click(cx, window, "seal-keys");
    click(cx, window, "seal-passphrase");
    click(cx, window, "seal-keys");
    confirm_with(cx, window, &ws, "age1nope");
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("\u{201c}age1nope\u{201d} is not a public key or a file of keys.")
    );
    confirm_with(cx, window, &ws, &public);
    assert_eq!(dialog_kind_of(cx, &ws), None);
    let sealed = a.join("notes.txt.age");
    let bytes = fs::read(&sealed).unwrap();
    assert!(!bytes.windows(6).any(|w| w == b"scrypt"));
    fs::remove_file(a.join("notes.txt")).unwrap();
    send(cx, window, crate::actions::RefreshPanes);

    cursor_to(cx, &ws, "notes.txt.age");
    send(cx, window, crate::actions::DecryptFiles);
    assert_eq!(dialog_kind_of(cx, &ws), Some("unseal"));
    send(cx, window, crate::actions::ConfirmPrompt);
    assert_eq!(dialog_error(cx, &ws).as_deref(), Some("Choose a key file."));
    confirm_with(cx, window, &ws, "notes.txt.age");
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("\u{201c}notes.txt.age\u{201d} is not an age or SSH key file.")
    );

    let wrong = theirs.to_string_lossy().into_owned();
    confirm_with(cx, window, &ws, &wrong);
    assert_eq!(dialog_kind_of(cx, &ws), Some("unseal"));
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("This key doesn't open \u{201c}notes.txt.age\u{201d}.")
    );
    assert_eq!(dialog_text(cx, &ws), wrong);
    assert_eq!(listed(&a), ["notes.txt.age"]);

    click(cx, window, "dialog-Choose\u{2026}");
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    assert_eq!(dialog_text(cx, &ws), wrong);
    click(cx, window, "dialog-Choose\u{2026}");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![mine.clone()]));
    cx.run_until_parked();
    assert_eq!(dialog_text(cx, &ws), mine.to_string_lossy());
    click(cx, window, "dialog-Decrypt");
    cx.run_until_parked();
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(fs::read_to_string(a.join("notes.txt")).unwrap(), "hello");
}

#[gpui_kit::test]
fn opening_or_previewing_an_age_file_decrypts_a_private_copy(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let passphrase = made_up();
    encrypt_with_passphrase(cx, window, &ws, "notes.txt", &passphrase);

    double_click(cx, window, "row-notes.txt.age");
    assert_eq!(dialog_kind_of(cx, &ws), Some("unseal"));
    confirm_with(cx, window, &ws, &passphrase);
    let copy = last_opened("notes.txt");
    assert!(crate::opener::is_temp_copy(&copy));
    assert_eq!(fs::read_to_string(&copy).unwrap(), "hello");

    cursor_to(cx, &ws, "notes.txt.age");
    send(cx, window, crate::actions::QuickLook);
    assert_eq!(dialog_kind_of(cx, &ws), Some("unseal"));
    confirm_with(cx, window, &ws, &passphrase);
    let shown = cx
        .update(|cx| ws.read(cx).quick_path(cx))
        .expect("a preview");
    assert!(crate::opener::is_temp_copy(&shown));
    assert_eq!(shown.file_name().unwrap(), "notes.txt");
    send(cx, window, crate::actions::QuickLook);

    crate::opener::drop_sealed_copies();
    assert!(!copy.exists());
    assert!(!shown.exists());
    assert_eq!(listed(&a), ["notes.txt", "notes.txt.age"]);
}

#[gpui_kit::test]
fn a_folder_is_packed_before_it_is_encrypted(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    fs::create_dir_all(a.join("docs").join("deep")).unwrap();
    fs::write(a.join("docs").join("deep").join("plan.txt"), "the plan").unwrap();
    let (window, ws) = open(cx, &a, &b);
    let passphrase = made_up();
    encrypt_with_passphrase(cx, window, &ws, "docs", &passphrase);
    assert_eq!(listed(&a), ["docs", "docs.tar.age", "notes.txt"]);

    cursor_to(cx, &ws, "docs.tar.age");
    send(cx, window, crate::actions::DecryptFiles);
    confirm_with(cx, window, &ws, &passphrase);
    let mut tar = tar::Archive::new(fs::File::open(a.join("docs.tar")).unwrap());
    tar.unpack(&b).unwrap();
    assert_eq!(
        fs::read_to_string(b.join("docs").join("deep").join("plan.txt")).unwrap(),
        "the plan"
    );
}

#[gpui_kit::test]
fn cancel_leaves_no_output_and_no_work_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::EncryptFiles);
    send(cx, window, crate::actions::CancelPrompt);
    assert_eq!(dialog_kind_of(cx, &ws), None);

    let release = crate::workspace::hold_next_job();
    let passphrase = made_up();
    encrypt_with_passphrase(cx, window, &ws, "notes.txt", &passphrase);
    click(cx, window, "job-cancel");
    release.send(()).unwrap();
    cx.run_until_parked();
    assert_eq!(listed(&a), ["notes.txt"]);
    assert_eq!(failed_lines(cx, &ws), None);
}

#[gpui_kit::test]
fn decrypt_refuses_a_selection_that_is_not_all_age_files(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    fs::write(a.join("fake.age"), "not age").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::DecryptFiles);
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(status_text(cx, &ws), "Select .age files to decrypt.");

    cursor_to(cx, &ws, "fake.age");
    send(cx, window, crate::actions::DecryptFiles);
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert!(status_text(cx, &ws).starts_with("Can't decrypt \u{201c}fake.age\u{201d}"));
}

#[gpui_kit::test]
fn encrypt_and_decrypt_need_a_selection_on_this_computer(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    make_zip(&a.join("pack.zip"));
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::SwitchPane);
    send(cx, window, crate::actions::EncryptFiles);
    send(cx, window, crate::actions::DecryptFiles);
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(status_text(cx, &ws), "Select a file or folder first.");

    send(cx, window, crate::actions::SwitchPane);
    double_click(cx, window, "row-pack.zip");
    send(cx, window, crate::actions::EncryptFiles);
    send(cx, window, crate::actions::DecryptFiles);
    assert_eq!(dialog_kind_of(cx, &ws), None);
}

#[gpui_kit::test]
fn a_damaged_age_file_says_so_and_writes_nothing(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let passphrase = made_up();
    encrypt_with_passphrase(cx, window, &ws, "notes.txt", &passphrase);
    fs::remove_file(a.join("notes.txt")).unwrap();
    let sealed = a.join("notes.txt.age");
    let good = fs::read(&sealed).unwrap();

    let mut body = good.clone();
    let end = body.len() - 4;
    body[end] ^= 1;
    fs::write(&sealed, &body).unwrap();
    send(cx, window, crate::actions::RefreshPanes);
    double_click(cx, window, "row-notes.txt.age");
    confirm_with(cx, window, &ws, &passphrase);
    assert_eq!(
        status_text(cx, &ws),
        "Couldn't open \u{201c}notes.txt.age\u{201d}: The file is damaged or was changed."
    );

    let mut header = good.clone();
    let mac = header.windows(4).position(|w| w == b"--- ").unwrap() + 4;
    header[mac] = if header[mac] == b'A' { b'B' } else { b'A' };
    fs::write(&sealed, &header).unwrap();
    cursor_to(cx, &ws, "notes.txt.age");
    send(cx, window, crate::actions::DecryptFiles);
    confirm_with(cx, window, &ws, &passphrase);
    assert_eq!(dialog_kind_of(cx, &ws), Some("unseal"));
    assert!(dialog_error(cx, &ws).is_some());
    send(cx, window, crate::actions::CancelPrompt);
    assert_eq!(listed(&a), ["notes.txt.age"]);
}

#[gpui_kit::test]
fn a_wrong_key_found_while_another_dialog_is_open_is_only_reported(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let passphrase = made_up();
    encrypt_with_passphrase(cx, window, &ws, "notes.txt", &passphrase);
    cursor_to(cx, &ws, "notes.txt.age");
    send(cx, window, crate::actions::DecryptFiles);
    type_into_dialog(cx, window, &ws, "wrong");
    dispatch_now(cx, window, crate::actions::ConfirmPrompt);
    dispatch_now(cx, window, crate::actions::GoToPath);
    cx.run_until_parked();
    assert_eq!(dialog_kind_of(cx, &ws), Some("goto"));
    assert_eq!(status_text(cx, &ws), "Wrong passphrase. Try again.");
    send(cx, window, crate::actions::CancelPrompt);

    dispatch_now(cx, window, crate::actions::DecryptFiles);
    dispatch_now(cx, window, crate::actions::GoToPath);
    cx.run_until_parked();
    assert_eq!(dialog_kind_of(cx, &ws), Some("goto"));
}

#[gpui_kit::test]
fn a_clash_found_while_another_dialog_is_open_is_only_reported(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let passphrase = made_up();
    encrypt_with_passphrase(cx, window, &ws, "notes.txt", &passphrase);
    fs::write(a.join("notes.txt"), "changed").unwrap();
    cursor_to(cx, &ws, "notes.txt.age");
    send(cx, window, crate::actions::DecryptFiles);
    type_into_dialog(cx, window, &ws, &passphrase);
    dispatch_now(cx, window, crate::actions::ConfirmPrompt);
    dispatch_now(cx, window, crate::actions::GoToPath);
    cx.run_until_parked();
    assert_eq!(dialog_kind_of(cx, &ws), Some("goto"));
    assert_eq!(
        status_text(cx, &ws),
        "notes.txt already exists. Close this dialog and try again."
    );
    assert_eq!(fs::read_to_string(a.join("notes.txt")).unwrap(), "changed");
}

#[gpui_kit::test]
fn a_preview_closed_while_decrypting_stays_closed(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    let passphrase = made_up();
    encrypt_with_passphrase(cx, window, &ws, "notes.txt", &passphrase);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::QuickLook);
    keys(cx, window, "down");
    assert_eq!(dialog_kind_of(cx, &ws), Some("unseal"));
    type_into_dialog(cx, window, &ws, &passphrase);
    dispatch_now(cx, window, crate::actions::ConfirmPrompt);
    dispatch_now(cx, window, crate::actions::QuickLook);
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| ws.read(cx).quick_path(cx)), None);
}

fn status_text(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String {
    cx.update(|cx| ws.read(cx).status_text(cx))
}
