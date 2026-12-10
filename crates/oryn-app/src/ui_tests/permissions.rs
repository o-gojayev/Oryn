use super::*;

#[cfg(unix)]
const EDIT: &str = "dialog-Change Permissions";
#[cfg(windows)]
const EDIT: &str = "dialog-Change Attributes";

fn open_editor(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    name: &str,
) {
    cursor_to(cx, ws, name);
    send(cx, window, crate::actions::ShowProperties);
    assert_eq!(dialog_kind_of(cx, ws), Some("info"));
    click(cx, window, EDIT);
    assert_eq!(dialog_kind_of(cx, ws), Some("permissions"));
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn set(path: &Path, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    fn mode(path: &Path) -> u32 {
        oryn_core::permissions::mode_of(path).unwrap()
    }

    fn apply(cx: &mut TestAppContext, window: AnyWindowHandle) {
        click(cx, window, "dialog-Apply");
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn ticking_bits_and_typing_octal_change_a_file_and_read_back(cx: &mut TestAppContext) {
        let _serial = serial();
        let (_tmp, a, b) = dirs();
        let file = a.join("notes.txt");
        set(&file, 0o644);
        let (window, ws) = open(cx, &a, &b);

        open_editor(cx, window, &ws, "notes.txt");
        assert_eq!(dialog_text(cx, &ws), "644");
        click(cx, window, "perm-group-write");
        assert_eq!(dialog_text(cx, &ws), "664");
        click(cx, window, "perm-owner-execute");
        click(cx, window, "perm-others-read");
        assert_eq!(dialog_text(cx, &ws), "760");

        type_into_dialog(cx, window, &ws, "9");
        click(cx, window, "dialog-Apply");
        assert_eq!(
            dialog_error(cx, &ws).as_deref(),
            Some("Type three octal digits from 0 to 7, like 644 or 755.")
        );
        type_into_dialog(cx, window, &ws, "4750");
        click(cx, window, "dialog-Apply");
        assert_eq!(
            dialog_error(cx, &ws).as_deref(),
            Some("Setuid, setgid and sticky stay as they are. Leave the first digit as 0.")
        );
        assert_eq!(mode(&file), 0o644);

        type_into_dialog(cx, window, &ws, "750");
        click(cx, window, "perm-others-read");
        assert_eq!(dialog_text(cx, &ws), "754");
        apply(cx, window);
        assert_eq!(dialog_kind_of(cx, &ws), None);
        assert_eq!(mode(&file), 0o754);
        assert_eq!(
            notice_of(cx, &ws, 0).as_deref(),
            Some("Changed the permissions of 1 item.")
        );

        open_editor(cx, window, &ws, "notes.txt");
        assert_eq!(dialog_text(cx, &ws), "754");
        bounds_of(cx, window, "perm-letters");
        let mut v = VisualTestContext::from_window(window, cx);
        assert!(v.debug_bounds("perm-contents").is_none());
    }

    #[gpui_kit::test]
    fn contents_change_but_a_link_out_of_the_folder_and_its_target_do_not(cx: &mut TestAppContext) {
        let _serial = serial();
        let (tmp, a, b) = dirs();
        let outside = tmp.path().join("outside.txt");
        std::fs::write(&outside, "keep").unwrap();
        set(&outside, 0o644);
        let tree = a.join("tree");
        std::fs::create_dir_all(tree.join("sub")).unwrap();
        std::fs::write(tree.join("sub").join("deep.txt"), "d").unwrap();
        set(&tree.join("sub").join("deep.txt"), 0o644);
        symlink(&outside, tree.join("out")).unwrap();
        symlink(tmp.path(), tree.join("up")).unwrap();
        let (window, ws) = open(cx, &a, &b);

        open_editor(cx, window, &ws, "tree");
        type_into_dialog(cx, window, &ws, "700");
        click(cx, window, "perm-contents");
        apply(cx, window);

        assert_eq!(mode(&tree), 0o700);
        assert_eq!(mode(&tree.join("sub")), 0o700);
        assert_eq!(mode(&tree.join("sub").join("deep.txt")), 0o600);
        assert_eq!(mode(&outside), 0o644);
        assert_eq!(
            notice_of(cx, &ws, 0).as_deref(),
            Some("Changed the permissions of 3 items. Skipped 2 links.")
        );
        assert_eq!(failed_lines(cx, &ws), None);
    }

    #[gpui_kit::test]
    fn a_failure_in_the_middle_is_listed_and_the_rest_still_change(cx: &mut TestAppContext) {
        let _serial = serial();
        let (_tmp, a, b) = dirs();
        let tree = a.join("tree");
        std::fs::create_dir_all(tree.join("locked")).unwrap();
        std::fs::write(tree.join("locked").join("inner"), "i").unwrap();
        std::fs::write(tree.join("after"), "a").unwrap();
        set(&tree.join("locked"), 0o600);
        let (window, ws) = open(cx, &a, &b);

        open_editor(cx, window, &ws, "tree");
        type_into_dialog(cx, window, &ws, "600");
        click(cx, window, "perm-contents");
        apply(cx, window);
        set(&tree, 0o700);
        set(&tree.join("locked"), 0o700);

        assert_eq!(mode(&tree.join("after")), 0o600);
        let lines = failed_lines(cx, &ws).expect("the failure is listed");
        assert_eq!(lines.len(), 1);
        assert!(lines[0].starts_with("tree/locked"), "{lines:?}");
        assert_eq!(
            notice_of(cx, &ws, 0).as_deref(),
            Some("Changed the permissions of 3 items. 1 failed.")
        );
    }

    #[gpui_kit::test]
    fn a_big_folder_runs_as_a_job_that_can_be_cancelled(cx: &mut TestAppContext) {
        let _serial = serial();
        let (_tmp, a, b) = dirs();
        let tree = a.join("tree");
        std::fs::create_dir_all(&tree).unwrap();
        for n in 0..50 {
            let file = tree.join(format!("f{n}"));
            std::fs::write(&file, "x").unwrap();
            set(&file, 0o600);
        }
        let before = mode(&tree);
        let (window, ws) = open(cx, &a, &b);
        let release = crate::workspace::hold_next_job();
        open_editor(cx, window, &ws, "tree");
        type_into_dialog(cx, window, &ws, "755");
        click(cx, window, "perm-contents");
        click(cx, window, "dialog-Apply");

        assert_eq!(job_view(cx, &ws).title, "Changing permissions\u{2026}");
        click(cx, window, "job-cancel");
        release.send(()).unwrap();
        cx.run_until_parked();

        assert!(cx.update(|cx| ws.read(cx).job_view_for_test()).is_none());
        assert_eq!(mode(&tree.join("f0")), 0o600);
        assert_eq!(mode(&tree), before);
        assert_eq!(
            notice_of(cx, &ws, 1).as_deref(),
            Some("Cancelled after 0 items. The rest keep their permissions.")
        );
    }

    #[gpui_kit::test]
    fn special_bits_show_and_an_item_gone_since_properties_is_reported(cx: &mut TestAppContext) {
        let _serial = serial();
        let (_tmp, a, b) = dirs();
        let file = a.join("notes.txt");
        set(&file, 0o4755);
        let (window, ws) = open(cx, &a, &b);
        open_editor(cx, window, &ws, "notes.txt");
        assert_eq!(dialog_text(cx, &ws), "4755");
        click(cx, window, "perm-group-write");
        assert_eq!(dialog_text(cx, &ws), "4775");
        apply(cx, window);
        assert_eq!(mode(&file), 0o4775);

        cursor_to(cx, &ws, "notes.txt");
        send(cx, window, crate::actions::ShowProperties);
        std::fs::remove_file(&file).unwrap();
        click(cx, window, EDIT);
        assert_eq!(dialog_kind_of(cx, &ws), None);
        assert!(notice_of(cx, &ws, 0).is_some_and(|n| n.contains("No such file")));
    }

    #[gpui_kit::test]
    fn a_link_offers_no_permissions_editor(cx: &mut TestAppContext) {
        let _serial = serial();
        let (_tmp, a, b) = dirs();
        symlink(a.join("notes.txt"), a.join("link")).unwrap();
        let (window, ws) = open(cx, &a, &b);
        cursor_to(cx, &ws, "link");
        send(cx, window, crate::actions::ShowProperties);
        bounds_of(cx, window, "dialog-Close");
        let mut v = VisualTestContext::from_window(window, cx);
        assert!(v.debug_bounds(EDIT).is_none());
    }
}

#[cfg(windows)]
#[gpui_kit::test]
fn read_only_and_hidden_attributes_are_set_and_cleared(cx: &mut TestAppContext) {
    use std::os::windows::fs::MetadataExt;
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let file = a.join("notes.txt");
    let attrs = |path: &Path| std::fs::symlink_metadata(path).unwrap().file_attributes() & 0x3;
    let (window, ws) = open(cx, &a, &b);

    open_editor(cx, window, &ws, "notes.txt");
    click(cx, window, "attr-readonly");
    click(cx, window, "attr-hidden");
    click(cx, window, "dialog-Apply");
    cx.run_until_parked();
    assert_eq!(attrs(&file), 0x3);
    assert_eq!(
        notice_of(cx, &ws, 0).as_deref(),
        Some("Changed the attributes of \u{201c}notes.txt\u{201d}.")
    );

    if !row_names(cx, &ws).iter().any(|n| n == "notes.txt") {
        send(cx, window, crate::actions::ToggleHidden);
    }
    open_editor(cx, window, &ws, "notes.txt");
    click(cx, window, "attr-readonly");
    click(cx, window, "attr-hidden");
    click(cx, window, "dialog-Apply");
    cx.run_until_parked();
    assert_eq!(attrs(&file), 0);
    std::fs::write(&file, "written").unwrap();
}
