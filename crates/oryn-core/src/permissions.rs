use crate::format::plural;

pub const SPECIAL: u32 = 0o7000;
pub const BITS: u32 = 0o777;
pub const WHO: [&str; 3] = ["Owner", "Group", "Others"];
pub const WHAT: [&str; 3] = ["Read", "Write", "Execute"];
pub const CONTENTS_RULE: &str = "Folders inside get these permissions. Files get the read and write bits, and keep execute only where they have it now and it is ticked. Links are skipped.";

pub fn bit(who: usize, what: usize) -> u32 {
    0o400 >> (who * 3 + what)
}

pub fn octal(mode: u32) -> String {
    if mode & SPECIAL == 0 {
        format!("{:03o}", mode & BITS)
    } else {
        format!("{:04o}", mode & (SPECIAL | BITS))
    }
}

pub fn symbolic(mode: u32) -> String {
    let mut out = String::with_capacity(9);
    for who in 0..3 {
        for (what, letter) in ['r', 'w', 'x'].into_iter().enumerate() {
            out.push(if mode & bit(who, what) != 0 {
                letter
            } else {
                '-'
            });
        }
    }
    out
}

pub fn special_names(mode: u32) -> Vec<&'static str> {
    [(0o4000, "setuid"), (0o2000, "setgid"), (0o1000, "sticky")]
        .into_iter()
        .filter(|(flag, _)| mode & flag != 0)
        .map(|(_, name)| name)
        .collect()
}

pub fn parse(text: &str, special: u32) -> Result<u32, String> {
    let text = text.trim();
    let digits = (3..=4).contains(&text.len()) && text.bytes().all(|b| (b'0'..=b'7').contains(&b));
    let Some(mode) = digits.then(|| u32::from_str_radix(text, 8).ok()).flatten() else {
        return Err("Type three octal digits from 0 to 7, like 644 or 755.".into());
    };
    if text.len() == 4 && mode & SPECIAL != special & SPECIAL {
        return Err(format!(
            "Setuid, setgid and sticky stay as they are. Leave the first digit as {}.",
            (special & SPECIAL) >> 9
        ));
    }
    Ok(mode & BITS | special & SPECIAL)
}

pub fn tree_mode(chosen: u32, old: u32, is_dir: bool) -> u32 {
    let kept = old & SPECIAL;
    if is_dir {
        kept | chosen & BITS
    } else {
        kept | chosen & 0o666 | old & chosen & 0o111
    }
}

pub fn summary(done: usize, links: usize, failed: usize, cancelled: bool) -> String {
    let mut text = if cancelled {
        format!(
            "Cancelled after {}. The rest keep their permissions.",
            plural(done, "item")
        )
    } else {
        format!("Changed the permissions of {}.", plural(done, "item"))
    };
    if links > 0 {
        text.push_str(&format!(" Skipped {}.", plural(links, "link")));
    }
    if failed > 0 {
        text.push_str(&format!(" {failed} failed."));
    }
    text
}

#[cfg(unix)]
pub use unix::{apply, mode_of};

#[cfg(unix)]
mod unix {
    use std::ffi::{CStr, CString};
    use std::fs::File;
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};

    use cap_std::fs::{Dir, MetadataExt as _};
    use serde_json::json;

    use super::{summary, tree_mode, BITS, SPECIAL};
    use crate::batch::BatchReport;
    use crate::services::fs_transfer::sink::ProgressSink;

    const MAX_DEPTH: usize = 256;

    pub fn mode_of(path: &Path) -> io::Result<u32> {
        Ok(path.symlink_metadata()?.mode() & (SPECIAL | BITS))
    }

    fn c_name(name: &std::ffi::OsStr) -> io::Result<CString> {
        CString::new(name.as_bytes()).map_err(io::Error::other)
    }

    fn chmod_at(dir: RawFd, name: &CStr, mode: u32) -> io::Result<()> {
        let done = unsafe {
            libc::fchmodat(
                dir,
                name.as_ptr(),
                mode as libc::mode_t,
                libc::AT_SYMLINK_NOFOLLOW,
            )
        };
        if done == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    fn chmod_fd(fd: RawFd, mode: u32) -> io::Result<()> {
        if unsafe { libc::fchmod(fd, mode as libc::mode_t) } == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    fn open_folder(parent: RawFd, name: &CStr) -> io::Result<(Dir, u32)> {
        let dir = open_dir_at(parent, name)?;
        let mode = dir.dir_metadata()?.mode() & (SPECIAL | BITS);
        Ok((dir, mode))
    }

    fn open_dir_at(dir: RawFd, name: &CStr) -> io::Result<Dir> {
        let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        let fd = unsafe { libc::openat(dir, name.as_ptr(), flags) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let owned = unsafe { OwnedFd::from_raw_fd(fd) };
        Ok(Dir::from_std_file(File::from(owned)))
    }

    struct Walk<'a> {
        sink: &'a dyn ProgressSink,
        chosen: u32,
        done: usize,
        links: usize,
        failed: Vec<(String, String)>,
        cancelled: bool,
    }

    impl Walk<'_> {
        fn stop(&mut self) -> bool {
            self.sink.wait_if_paused();
            self.cancelled |= self.sink.is_aborted();
            self.cancelled
        }

        fn fail(&mut self, shown: &Path, e: io::Error) {
            self.failed
                .push((shown.to_string_lossy().into_owned(), e.to_string()));
        }

        fn tick(&self, shown: &Path) {
            self.sink
                .emit(json!({"type": "done", "path": shown.to_string_lossy()}));
        }

        fn record(&mut self, changed: io::Result<()>, shown: &Path) {
            match changed {
                Ok(()) => self.done += 1,
                Err(e) => self.fail(shown, e),
            }
            self.tick(shown);
        }

        fn change(&mut self, dir: RawFd, name: &CStr, old: u32, new: u32, shown: &Path) {
            let changed = if old == new {
                Ok(())
            } else {
                chmod_at(dir, name, new)
            };
            self.record(changed, shown);
        }

        fn change_open(&mut self, dir: &Dir, old: u32, new: u32, shown: &Path) {
            let changed = if old == new {
                Ok(())
            } else {
                chmod_fd(dir.as_raw_fd(), new)
            };
            self.record(changed, shown);
        }

        fn folder(&mut self, parent: RawFd, name: &CStr, seen: u32, shown: &Path, depth: usize) {
            if self.stop() {
                return;
            }
            if depth > MAX_DEPTH {
                return self.fail(shown, io::Error::other("Folders are nested too deeply"));
            }
            let (dir, old) = match open_folder(parent, name) {
                Ok(opened) => opened,
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                    let new = tree_mode(self.chosen, seen, true);
                    self.change(parent, name, seen, new, shown);
                    match open_folder(parent, name) {
                        Ok((dir, _)) => self.entries(&dir, shown, depth),
                        Err(e) => self.fail(shown, e),
                    }
                    return;
                }
                Err(e) => return self.fail(shown, e),
            };
            let new = tree_mode(self.chosen, old, true);
            let first = new & 0o500 == 0o500;
            if first {
                self.change_open(&dir, old, new, shown);
            }
            self.entries(&dir, shown, depth);
            if !first && !self.cancelled {
                self.change_open(&dir, old, new, shown);
            }
        }

        fn entries(&mut self, dir: &Dir, shown: &Path, depth: usize) {
            let list = match dir.entries() {
                Ok(list) => list,
                Err(e) => return self.fail(shown, e),
            };
            for entry in list {
                if self.stop() {
                    return;
                }
                let found = entry.and_then(|entry| {
                    let name = entry.file_name();
                    let meta = dir.symlink_metadata(&name);
                    Ok((shown.join(&name), c_name(&name)?, meta?))
                });
                let (inner, c, meta) = match found {
                    Ok(found) => found,
                    Err(e) => {
                        self.fail(shown, e);
                        continue;
                    }
                };
                let old = meta.mode() & (SPECIAL | BITS);
                if meta.file_type().is_symlink() {
                    self.links += 1;
                    self.tick(&inner);
                } else if meta.is_dir() {
                    self.folder(dir.as_raw_fd(), &c, old, &inner, depth + 1);
                } else {
                    let new = tree_mode(self.chosen, old, false);
                    self.change(dir.as_raw_fd(), &c, old, new, &inner);
                }
            }
        }
    }

    fn count(dir: &Dir, sink: &dyn ProgressSink, depth: usize) -> u64 {
        let Ok(list) = dir.entries() else {
            return 0;
        };
        let mut n = 0;
        for entry in list.flatten() {
            sink.wait_if_paused();
            if sink.is_aborted() || depth > MAX_DEPTH {
                break;
            }
            n += 1;
            let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
            let sub = is_dir
                .then(|| c_name(&entry.file_name()).ok())
                .flatten()
                .and_then(|c| open_dir_at(dir.as_raw_fd(), &c).ok());
            if let Some(sub) = sub {
                n += count(&sub, sink, depth + 1);
            }
        }
        n
    }

    pub fn apply(path: &Path, mode: u32, contents: bool, sink: &dyn ProgressSink) -> BatchReport {
        let shown = PathBuf::from(path.file_name().unwrap_or(path.as_os_str()));
        let mut walk = Walk {
            sink,
            chosen: mode & BITS,
            done: 0,
            links: 0,
            failed: Vec::new(),
            cancelled: false,
        };
        let top = c_name(path.as_os_str()).and_then(|c| Ok((path.symlink_metadata()?, c)));
        match top {
            Ok((meta, _)) if meta.file_type().is_symlink() => walk.fail(
                &shown,
                io::Error::other("Links have no permissions of their own"),
            ),
            Ok((meta, c)) => {
                let old = meta.mode() & (SPECIAL | BITS);
                let new = old & SPECIAL | mode & BITS;
                if contents && meta.is_dir() {
                    let total = open_dir_at(libc::AT_FDCWD, &c).map_or(0, |d| count(&d, sink, 0));
                    sink.emit(json!({"type": "start", "files": total + 1}));
                    walk.folder(libc::AT_FDCWD, &c, old, &shown, 0);
                } else {
                    sink.emit(json!({"type": "start", "files": 1}));
                    walk.change(libc::AT_FDCWD, &c, old, new, &shown);
                }
            }
            Err(e) => walk.fail(&shown, e),
        }
        BatchReport {
            done: walk.done,
            note: Some(summary(
                walk.done,
                walk.links,
                walk.failed.len(),
                walk.cancelled,
            )),
            failed: walk.failed,
            cancelled: walk.cancelled,
            ..BatchReport::default()
        }
    }
}

#[cfg(windows)]
pub use windows_attrs::{attributes, set_attributes};

#[cfg(windows)]
mod windows_attrs {
    use std::io;
    use std::os::windows::fs::MetadataExt;
    use std::path::Path;

    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_FLAGS_AND_ATTRIBUTES};

    const READONLY: u32 = 0x1;
    const HIDDEN: u32 = 0x2;
    const NORMAL: u32 = 0x80;
    const SETTABLE: u32 = 0x1 | 0x2 | 0x4 | 0x20 | 0x100 | 0x1000 | 0x2000;

    pub fn attributes(path: &Path) -> io::Result<(bool, bool)> {
        let attrs = path.symlink_metadata()?.file_attributes();
        Ok((attrs & READONLY != 0, attrs & HIDDEN != 0))
    }

    pub fn set_attributes(path: &Path, readonly: bool, hidden: bool) -> io::Result<()> {
        let old = path.symlink_metadata()?.file_attributes();
        let mut new = old & SETTABLE & !(READONLY | HIDDEN);
        if readonly {
            new |= READONLY;
        }
        if hidden {
            new |= HIDDEN;
        }
        if new == 0 {
            new = NORMAL;
        }
        unsafe { SetFileAttributesW(&HSTRING::from(path), FILE_FLAGS_AND_ATTRIBUTES(new)) }
            .map_err(io::Error::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_octal_and_letters_agree() {
        assert_eq!(bit(0, 0), 0o400);
        assert_eq!(bit(1, 1), 0o020);
        assert_eq!(bit(2, 2), 0o001);
        assert_eq!(octal(0o644), "644");
        assert_eq!(octal(0o4755), "4755");
        assert_eq!(symbolic(0o754), "rwxr-xr--");
        assert_eq!(special_names(0o7000), ["setuid", "setgid", "sticky"]);
        assert!(special_names(0o755).is_empty());
    }

    #[test]
    fn typed_octal_keeps_special_bits_and_refuses_to_change_them() {
        assert_eq!(parse(" 640 ", 0), Ok(0o640));
        assert_eq!(parse("700", 0o4000), Ok(0o4700));
        assert_eq!(parse("2750", 0o2000), Ok(0o2750));
        assert_eq!(
            parse("4755", 0),
            Err("Setuid, setgid and sticky stay as they are. Leave the first digit as 0.".into())
        );
        for bad in ["", "64", "888", "12345", "6a4", "+644"] {
            assert!(parse(bad, 0).is_err(), "{bad}");
        }
    }

    #[test]
    fn contents_give_folders_the_bits_and_files_never_gain_execute() {
        assert_eq!(tree_mode(0o755, 0o700, true), 0o755);
        assert_eq!(tree_mode(0o755, 0o600, false), 0o644);
        assert_eq!(tree_mode(0o755, 0o700, false), 0o744);
        assert_eq!(tree_mode(0o644, 0o755, false), 0o644);
        assert_eq!(tree_mode(0o750, 0o1700, true), 0o1750);
    }

    #[test]
    fn the_summary_names_links_failures_and_a_cancel() {
        assert_eq!(
            summary(3, 1, 2, false),
            "Changed the permissions of 3 items. Skipped 1 link. 2 failed."
        );
        assert_eq!(
            summary(1, 0, 0, true),
            "Cancelled after 1 item. The rest keep their permissions."
        );
    }

    #[cfg(unix)]
    mod on_disk {
        use super::super::*;
        use crate::batch::Progress;
        use crate::services::fs_transfer::sink::ProgressSink;
        use std::fs;
        use std::os::unix::fs::{symlink, PermissionsExt};
        use std::path::Path;

        fn set(path: &Path, mode: u32) {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }

        fn mode(path: &Path) -> u32 {
            mode_of(path).unwrap()
        }

        #[test]
        fn one_file_gets_the_exact_mode_and_a_link_is_refused() {
            let tmp = tempfile::tempdir().unwrap();
            let file = tmp.path().join("run.sh");
            fs::write(&file, "x").unwrap();
            set(&file, 0o644);
            let report = apply(&file, 0o750, true, &Progress::default());
            assert_eq!(mode(&file), 0o750);
            assert_eq!(report.done, 1);
            assert!(report.failed.is_empty());

            set(&file, 0o4755);
            apply(&file, 0o700, false, &Progress::default());
            assert_eq!(mode(&file), 0o4700);
            set(&file, 0o644);
            apply(&file, 0o4600, false, &Progress::default());
            assert_eq!(mode(&file), 0o600);

            let link = tmp.path().join("link");
            symlink(&file, &link).unwrap();
            let report = apply(&link, 0o777, false, &Progress::default());
            assert_eq!(mode(&file), 0o600);
            assert_eq!(report.failed.len(), 1);
            assert_eq!(report.done, 0);

            let gone = apply(&tmp.path().join("gone"), 0o600, false, &Progress::default());
            assert_eq!(gone.failed.len(), 1);
        }

        #[test]
        fn contents_change_but_links_and_their_targets_do_not() {
            let tmp = tempfile::tempdir().unwrap();
            let outside = tmp.path().join("outside");
            fs::create_dir(&outside).unwrap();
            fs::write(outside.join("secret"), "s").unwrap();
            set(&outside.join("secret"), 0o640);
            set(&outside, 0o750);
            let top = tmp.path().join("top");
            fs::create_dir_all(top.join("sub")).unwrap();
            fs::write(top.join("plain.txt"), "p").unwrap();
            fs::write(top.join("ready.txt"), "r").unwrap();
            set(&top.join("ready.txt"), 0o644);
            fs::write(top.join("sub/tool"), "t").unwrap();
            set(&top.join("plain.txt"), 0o600);
            set(&top.join("sub/tool"), 0o700);
            symlink(outside.join("secret"), top.join("to-file")).unwrap();
            symlink(&outside, top.join("to-dir")).unwrap();

            let report = apply(&top, 0o755, true, &Progress::default());
            assert!(report.failed.is_empty(), "{:?}", report.failed);
            assert_eq!(report.done, 5);
            assert_eq!(
                report.note.as_deref(),
                Some("Changed the permissions of 5 items. Skipped 2 links.")
            );
            assert_eq!(mode(&top), 0o755);
            assert_eq!(mode(&top.join("sub")), 0o755);
            assert_eq!(mode(&top.join("plain.txt")), 0o644);
            assert_eq!(mode(&top.join("sub/tool")), 0o744);
            assert_eq!(mode(&outside), 0o750);
            assert_eq!(mode(&outside.join("secret")), 0o640);
        }

        #[test]
        fn a_folder_that_takes_away_access_is_changed_after_its_contents() {
            let tmp = tempfile::tempdir().unwrap();
            let top = tmp.path().join("top");
            fs::create_dir_all(top.join("sub")).unwrap();
            fs::write(top.join("sub/f"), "f").unwrap();
            let report = apply(&top, 0o000, true, &Progress::default());
            assert!(report.failed.is_empty(), "{:?}", report.failed);
            assert_eq!(report.done, 3);
            assert_eq!(mode(&top), 0o000);
            let report = apply(&top, 0o700, true, &Progress::default());
            assert!(report.failed.is_empty(), "{:?}", report.failed);
            assert_eq!(mode(&top.join("sub")), 0o700);
            assert_eq!(mode(&top.join("sub/f")), 0o600);
        }

        #[test]
        fn a_failure_in_the_middle_is_named_and_the_rest_still_change() {
            let tmp = tempfile::tempdir().unwrap();
            let top = tmp.path().join("top");
            fs::create_dir_all(top.join("locked")).unwrap();
            fs::write(top.join("locked/inner"), "i").unwrap();
            fs::write(top.join("after"), "a").unwrap();
            set(&top.join("locked"), 0o600);

            let report = apply(&top, 0o600, true, &Progress::default());
            set(&top, 0o700);
            set(&top.join("locked"), 0o700);
            assert_eq!(report.failed.len(), 1, "{:?}", report.failed);
            assert!(report.failed[0].0.starts_with("top/locked"));
            assert_eq!(mode(&top.join("after")), 0o600);
            assert_eq!(
                report.note.as_deref(),
                Some("Changed the permissions of 3 items. 1 failed.")
            );
        }

        struct CancelAfterOne(Progress);

        impl ProgressSink for CancelAfterOne {
            fn emit(&self, payload: serde_json::Value) {
                if payload["type"] == "done" {
                    self.0.cancel();
                }
                self.0.emit(payload);
            }

            fn is_aborted(&self) -> bool {
                self.0.is_aborted()
            }
        }

        #[test]
        fn a_cancel_in_the_middle_leaves_the_waiting_folders_as_they_were() {
            let tmp = tempfile::tempdir().unwrap();
            let top = tmp.path().join("top");
            fs::create_dir_all(top.join("sub")).unwrap();
            for name in ["f1", "f2"] {
                fs::write(top.join("sub").join(name), "f").unwrap();
                set(&top.join("sub").join(name), 0o644);
            }
            set(&top.join("sub"), 0o755);
            set(&top, 0o755);
            let report = apply(&top, 0o600, true, &CancelAfterOne(Progress::default()));
            assert!(report.cancelled);
            assert_eq!(report.done, 1);
            assert_eq!(mode(&top), 0o755);
            assert_eq!(mode(&top.join("sub")), 0o755);
        }

        #[test]
        fn a_tree_nested_too_deeply_is_reported() {
            let tmp = tempfile::tempdir().unwrap();
            let top = tmp.path().join("top");
            let mut deep = top.clone();
            for _ in 0..260 {
                deep.push("d");
            }
            fs::create_dir_all(&deep).unwrap();
            let report = apply(&top, 0o755, true, &Progress::default());
            assert_eq!(report.failed.len(), 1);
            assert_eq!(report.failed[0].1, "Folders are nested too deeply");
        }

        struct RemovesTheRest {
            inner: Progress,
            dir: std::path::PathBuf,
        }

        impl ProgressSink for RemovesTheRest {
            fn emit(&self, payload: serde_json::Value) {
                if payload["type"] == "done" {
                    for entry in fs::read_dir(&self.dir).unwrap().flatten() {
                        let _ = fs::remove_file(entry.path());
                    }
                }
                self.inner.emit(payload);
            }

            fn is_aborted(&self) -> bool {
                self.inner.is_aborted()
            }
        }

        #[test]
        fn an_item_that_vanishes_during_the_walk_is_reported() {
            let tmp = tempfile::tempdir().unwrap();
            let top = tmp.path().join("top");
            fs::create_dir_all(&top).unwrap();
            for name in ["a", "b"] {
                fs::write(top.join(name), "x").unwrap();
            }
            let sink = RemovesTheRest {
                inner: Progress::default(),
                dir: top.clone(),
            };
            let report = apply(&top, 0o600, true, &sink);
            assert_eq!(report.failed.len(), 1, "{:?}", report.failed);
            assert_eq!(report.failed[0].0, "top");
        }

        #[test]
        fn a_folder_that_stays_unreadable_is_changed_and_reported() {
            let tmp = tempfile::tempdir().unwrap();
            let top = tmp.path().join("top");
            fs::create_dir_all(top.join("shut")).unwrap();
            fs::create_dir_all(top.join("same")).unwrap();
            set(&top.join("same"), 0o700);
            set(&top.join("shut"), 0o000);
            let report = apply(&top, 0o700, true, &Progress::default());
            assert!(report.failed.is_empty(), "{:?}", report.failed);
            assert_eq!(mode(&top.join("shut")), 0o700);
            assert_eq!(mode(&top.join("same")), 0o700);

            set(&top.join("shut"), 0o000);
            let report = apply(&top, 0o300, true, &Progress::default());
            set(&top, 0o700);
            set(&top.join("shut"), 0o700);
            assert_eq!(report.failed.len(), 1, "{:?}", report.failed);
            assert_eq!(report.failed[0].0, "top/shut");
        }

        #[cfg(target_os = "macos")]
        #[test]
        fn a_locked_file_and_folder_are_listed_and_left_alone() {
            use std::process::Command;
            let flags = |flag: &str, path: &Path| {
                assert!(Command::new("chflags")
                    .arg(flag)
                    .arg(path)
                    .status()
                    .unwrap()
                    .success());
            };
            let tmp = tempfile::tempdir().unwrap();
            let top = tmp.path().join("top");
            fs::create_dir_all(top.join("box")).unwrap();
            fs::write(top.join("file"), "f").unwrap();
            set(&top.join("file"), 0o644);
            set(&top.join("box"), 0o755);
            flags("uchg", &top.join("file"));
            flags("uchg", &top.join("box"));
            let report = apply(&top, 0o700, true, &Progress::default());
            flags("nouchg", &top.join("file"));
            flags("nouchg", &top.join("box"));
            let mut names: Vec<_> = report.failed.iter().map(|f| f.0.as_str()).collect();
            names.sort();
            assert_eq!(names, ["top/box", "top/file"]);
            assert_eq!(mode(&top.join("file")), 0o644);
        }

        struct SwapsTheTop(Progress, std::path::PathBuf);

        impl ProgressSink for SwapsTheTop {
            fn emit(&self, payload: serde_json::Value) {
                assert_eq!(payload["type"], "start");
                fs::remove_dir(&self.1).unwrap();
                fs::write(&self.1, "swapped").unwrap();
                set(&self.1, 0o644);
                self.0.emit(payload);
            }

            fn is_aborted(&self) -> bool {
                self.0.is_aborted()
            }
        }

        #[test]
        fn a_folder_swapped_for_a_file_mid_way_is_reported_and_left_alone() {
            let tmp = tempfile::tempdir().unwrap();
            let top = tmp.path().join("top");
            fs::create_dir_all(&top).unwrap();
            let report = apply(
                &top,
                0o755,
                true,
                &SwapsTheTop(Progress::default(), top.clone()),
            );
            assert_eq!(report.failed.len(), 1, "{:?}", report.failed);
            assert_eq!(report.done, 0);
            assert_eq!(mode(&top), 0o644);
        }

        #[test]
        fn a_cancel_stops_before_the_contents() {
            let tmp = tempfile::tempdir().unwrap();
            let top = tmp.path().join("top");
            fs::create_dir_all(&top).unwrap();
            fs::write(top.join("f"), "f").unwrap();
            set(&top.join("f"), 0o600);
            let progress = Progress::default();
            progress.cancel();
            set(&top, 0o700);
            let report = apply(&top, 0o755, true, &progress);
            assert!(report.cancelled);
            assert_eq!(mode(&top), 0o700);
            assert_eq!(mode(&top.join("f")), 0o600);
            assert_eq!(
                report.note.as_deref(),
                Some("Cancelled after 0 items. The rest keep their permissions.")
            );
        }
    }
}
