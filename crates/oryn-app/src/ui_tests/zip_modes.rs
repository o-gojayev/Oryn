use std::fs;

use super::*;

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(unix)]
fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[cfg(unix)]
struct Locked {
    path: PathBuf,
    mode: u32,
}

#[cfg(unix)]
impl Locked {
    fn lock(path: &Path) -> Self {
        let mode = mode_of(path);
        set_mode(path, 0);
        Self {
            path: path.to_path_buf(),
            mode,
        }
    }
}

#[cfg(unix)]
impl Drop for Locked {
    fn drop(&mut self) {
        set_mode(&self.path, self.mode);
    }
}

#[cfg(unix)]
#[gpui_kit::test]
pub(crate) fn compress_then_extract_keeps_a_plain_file_and_a_script_as_they_were(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    fs::create_dir_all(a.join("docs")).unwrap();
    fs::write(a.join("docs").join("notes.txt"), "notes").unwrap();
    fs::write(a.join("docs").join("run.sh"), "#!/bin/sh\necho hi\n").unwrap();
    set_mode(&a.join("docs").join("notes.txt"), 0o644);
    set_mode(&a.join("docs").join("run.sh"), 0o750);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "docs");
    send(cx, window, crate::actions::CompressZip);
    assert!(a.join("docs.zip").is_file());

    fs::remove_dir_all(a.join("docs")).unwrap();
    cursor_to(cx, &ws, "docs.zip");
    send(cx, window, crate::actions::ExtractHere);

    let out = a.join("docs").join("docs");
    assert_eq!(fs::read_to_string(out.join("notes.txt")).unwrap(), "notes");
    assert_eq!(mode_of(&out.join("notes.txt")), 0o644);
    assert_eq!(mode_of(&out.join("run.sh")), 0o750);
}

#[cfg(unix)]
#[gpui_kit::test]
pub(crate) fn compress_of_a_folder_with_an_unreadable_part_names_it_and_leaves_no_zip(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    fs::create_dir_all(a.join("photos").join("inner")).unwrap();
    fs::write(a.join("photos").join("ok.txt"), "ok").unwrap();
    fs::write(a.join("photos").join("inner").join("secret.txt"), "s").unwrap();
    let _locked = Locked::lock(&a.join("photos").join("inner"));
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "photos");
    send(cx, window, crate::actions::CompressZip);

    let lines = failed_lines(cx, &ws).expect("the failure is shown");
    assert!(lines[0].contains("inner"), "{lines:?}");
    assert!(!a.join("photos.zip").exists());
}

#[cfg(windows)]
#[gpui_kit::test]
pub(crate) fn compress_of_a_folder_with_a_held_file_names_it_and_leaves_no_zip(
    cx: &mut TestAppContext,
) {
    use std::os::windows::fs::OpenOptionsExt;
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    fs::create_dir_all(a.join("photos")).unwrap();
    fs::write(a.join("photos").join("ok.txt"), "ok").unwrap();
    fs::write(a.join("photos").join("held.txt"), "h").unwrap();
    let _held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(a.join("photos").join("held.txt"))
        .unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "photos");
    send(cx, window, crate::actions::CompressZip);

    let lines = failed_lines(cx, &ws).expect("the failure is shown");
    assert!(lines[0].contains("held.txt"), "{lines:?}");
    assert!(!a.join("photos.zip").exists());
}

#[gpui_kit::test]
pub(crate) fn a_file_that_vanished_after_the_list_was_read_fails_and_leaves_no_zip(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    fs::write(a.join("gone.txt"), "soon gone").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "gone.txt");
    let release = crate::workspace::hold_next_job();
    send(cx, window, crate::actions::CompressZip);
    fs::remove_file(a.join("gone.txt")).unwrap();
    release.send(()).unwrap();
    cx.run_until_parked();

    let lines = failed_lines(cx, &ws).expect("the failure is shown");
    assert!(lines[0].contains("gone.txt"), "{lines:?}");
    assert!(!a.join("gone.zip").exists());
}
