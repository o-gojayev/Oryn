use super::*;

pub(crate) fn listed(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

pub(crate) fn rename_to(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    from: &str,
    to: &str,
) {
    cursor_to(cx, ws, from);
    send(cx, window, crate::actions::RenameItem);
    type_into_dialog(cx, window, ws, to);
    click(cx, window, "dialog-Rename");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_taken_name_says_it_exists_and_keeps_both_files(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("taken.txt"), "other").unwrap();
    let (window, ws) = open(cx, &a, &b);
    rename_to(cx, window, &ws, "notes.txt", "taken.txt");
    assert_eq!(dialog_kind_of(cx, &ws), Some("rename"));
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("\u{201c}taken.txt\u{201d} already exists.")
    );
    assert_eq!(
        std::fs::read_to_string(a.join("notes.txt")).unwrap(),
        "hello"
    );
    assert_eq!(
        std::fs::read_to_string(a.join("taken.txt")).unwrap(),
        "other"
    );
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn a_case_only_rename_onto_another_file_is_refused(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("Notes.txt"), "other").unwrap();
    let (window, ws) = open(cx, &a, &b);
    rename_to(cx, window, &ws, "notes.txt", "Notes.txt");
    assert_eq!(dialog_kind_of(cx, &ws), Some("rename"));
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("\u{201c}Notes.txt\u{201d} already exists.")
    );
    assert_eq!(
        std::fs::read_to_string(a.join("notes.txt")).unwrap(),
        "hello"
    );
    assert_eq!(
        std::fs::read_to_string(a.join("Notes.txt")).unwrap(),
        "other"
    );
}

#[cfg(any(target_os = "macos", windows))]
#[gpui_kit::test]
fn a_name_differing_only_in_case_from_another_file_is_refused_on_a_disk_that_ignores_case(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("taken.txt"), "other").unwrap();
    if !a.join("TAKEN.txt").exists() {
        return;
    }
    let (window, ws) = open(cx, &a, &b);
    rename_to(cx, window, &ws, "notes.txt", "TAKEN.txt");
    assert_eq!(dialog_kind_of(cx, &ws), Some("rename"));
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("\u{201c}TAKEN.txt\u{201d} already exists.")
    );
    assert_eq!(
        std::fs::read_to_string(a.join("notes.txt")).unwrap(),
        "hello"
    );
    assert_eq!(
        std::fs::read_to_string(a.join("taken.txt")).unwrap(),
        "other"
    );
}

#[gpui_kit::test]
fn a_case_only_rename_works_for_any_alphabet(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::write(a.join("\u{e4}rger.txt"), "hello").unwrap();
    let (window, ws) = open(cx, &a, &b);
    rename_to(cx, window, &ws, "\u{e4}rger.txt", "\u{c4}rger.txt");
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert!(listed(&a).contains(&"\u{c4}rger.txt".to_string()));
    assert!(!listed(&a).contains(&"\u{e4}rger.txt".to_string()));
    assert_eq!(
        std::fs::read_to_string(a.join("\u{c4}rger.txt")).unwrap(),
        "hello"
    );
}

#[gpui_kit::test]
fn a_case_only_rename_works_for_a_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir(a.join("docs")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    rename_to(cx, window, &ws, "docs", "Docs");
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert!(listed(&a).contains(&"Docs".to_string()));
    assert!(!listed(&a).contains(&"docs".to_string()));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_link_whose_target_is_gone_can_be_renamed(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::os::unix::fs::symlink(a.join("missing.txt"), a.join("gone link")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    rename_to(cx, window, &ws, "gone link", "gone renamed");
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(listed(&a), ["gone renamed", "notes.txt"]);
}

#[cfg(any(target_os = "macos", windows))]
#[gpui_kit::test]
fn a_case_only_rename_works_next_to_a_hard_link_of_the_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::hard_link(a.join("notes.txt"), a.join("twin.txt")).unwrap();
    if !a.join("NOTES.TXT").exists() {
        return;
    }
    let (window, ws) = open(cx, &a, &b);
    rename_to(cx, window, &ws, "notes.txt", "NOTES.TXT");
    assert_eq!(dialog_kind_of(cx, &ws), None);
    assert_eq!(listed(&a), ["NOTES.TXT", "twin.txt"]);
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_name_of_a_hard_link_of_the_file_is_refused(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::hard_link(a.join("notes.txt"), a.join("twin.txt")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    rename_to(cx, window, &ws, "notes.txt", "twin.txt");
    assert_eq!(dialog_kind_of(cx, &ws), Some("rename"));
    assert_eq!(
        dialog_error(cx, &ws).as_deref(),
        Some("\u{201c}twin.txt\u{201d} already exists.")
    );
    assert_eq!(listed(&a), ["notes.txt", "twin.txt"]);
}
