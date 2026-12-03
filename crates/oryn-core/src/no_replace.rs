use std::io;
use std::path::Path;

#[cfg(unix)]
const UNSUPPORTED: [i32; 3] = [libc::ENOTSUP, libc::EINVAL, libc::ENOSYS];
#[cfg(not(unix))]
const UNSUPPORTED: [i32; 0] = [];

pub fn rename_to_free_name(from: &Path, to: &Path) -> io::Result<()> {
    rename_with(from, to, atomic)
}

pub fn rename_via_temp(from: &Path, to: &Path) -> io::Result<()> {
    via_temp(from, to, rename_to_free_name)
}

fn rename_with(
    from: &Path,
    to: &Path,
    atomic: impl Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    match atomic(from, to) {
        Err(e) if unsupported(&e) => rename_after_check(from, to),
        done => done,
    }
}

fn unsupported(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::Unsupported
        || e.raw_os_error()
            .is_some_and(|code| UNSUPPORTED.contains(&code))
}

fn rename_after_check(from: &Path, to: &Path) -> io::Result<()> {
    if to.symlink_metadata().is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    std::fs::rename(from, to)
}

fn via_temp(from: &Path, to: &Path, mv: impl Fn(&Path, &Path) -> io::Result<()>) -> io::Result<()> {
    let dir = from.parent().unwrap_or(Path::new(""));
    let mut n = 0;
    let tmp = loop {
        let tmp = dir.join(format!(".oryn-case-{}-{n}", std::process::id()));
        match mv(from, &tmp) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
            Ok(()) => break tmp,
        }
    };
    mv(&tmp, to).map_err(|e| match mv(&tmp, from) {
        Ok(()) => e,
        Err(_) => left_as(&tmp, &e),
    })
}

fn left_as(tmp: &Path, e: &io::Error) -> io::Error {
    let name = tmp.file_name().unwrap_or_default().to_string_lossy();
    io::Error::other(format!("{e}. The file is now \u{201c}{name}\u{201d}."))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn c_path(path: &Path) -> io::Result<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::ErrorKind::InvalidInput.into())
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn checked(result: i64) -> io::Result<()> {
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(target_os = "macos")]
fn atomic(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (c_path(from)?, c_path(to)?);
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    checked(i64::from(result))
}

#[cfg(target_os = "linux")]
fn atomic(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (c_path(from)?, c_path(to)?);
    let result = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    checked(i64::from(result))
}

#[cfg(any(windows, test))]
fn long_form(units: &[u16]) -> Vec<u16> {
    fn units_of(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }
    let starts = |prefix: &str| units.starts_with(&units_of(prefix));
    if units.len() < 248 || starts(r"\\?\") || starts(r"\\.\") {
        return units.to_vec();
    }
    if starts(r"\\") {
        return [units_of(r"\\?\UNC\"), units[2..].to_vec()].concat();
    }
    [units_of(r"\\?\"), units.to_vec()].concat()
}

#[cfg(windows)]
fn atomic(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};

    fn wide(path: &Path) -> io::Result<Vec<u16>> {
        let full = std::path::absolute(path)?;
        let units: Vec<u16> = full.as_os_str().encode_wide().collect();
        Ok(long_form(&units).into_iter().chain([0]).collect())
    }

    let (from, to) = (wide(from)?, wide(to)?);
    unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVE_FILE_FLAGS(0),
        )
    }
    .map_err(|e| io::Error::from_raw_os_error((e.code().0 as u32 & 0xFFFF) as i32))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn atomic(_from: &Path, _to: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::fs;
    use tempfile::tempdir;

    fn listed(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn not_supported() -> io::Error {
        io::ErrorKind::Unsupported.into()
    }

    #[test]
    fn a_free_name_gets_the_file() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "one").unwrap();
        rename_to_free_name(&dir.path().join("a.txt"), &dir.path().join("b.txt")).unwrap();
        assert_eq!(listed(dir.path()), ["b.txt"]);
        assert_eq!(fs::read_to_string(dir.path().join("b.txt")).unwrap(), "one");
    }

    #[test]
    fn a_taken_name_is_never_replaced() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "one").unwrap();
        fs::write(dir.path().join("b.txt"), "two").unwrap();
        let err =
            rename_to_free_name(&dir.path().join("a.txt"), &dir.path().join("b.txt")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(dir.path().join("a.txt")).unwrap(), "one");
        assert_eq!(fs::read_to_string(dir.path().join("b.txt")).unwrap(), "two");
    }

    #[test]
    fn a_taken_folder_name_is_never_replaced() {
        let dir = tempdir().unwrap();
        fs::create_dir(dir.path().join("a")).unwrap();
        fs::create_dir(dir.path().join("b")).unwrap();
        let err = rename_to_free_name(&dir.path().join("a"), &dir.path().join("b")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(listed(dir.path()), ["a", "b"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_whose_target_is_gone_blocks_its_name() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "one").unwrap();
        std::os::unix::fs::symlink(dir.path().join("none"), dir.path().join("b.txt")).unwrap();
        let err =
            rename_to_free_name(&dir.path().join("a.txt"), &dir.path().join("b.txt")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(listed(dir.path()), ["a.txt", "b.txt"]);
    }

    #[test]
    fn a_missing_source_is_reported_as_missing() {
        let dir = tempdir().unwrap();
        let err =
            rename_to_free_name(&dir.path().join("a.txt"), &dir.path().join("b.txt")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }

    #[cfg(unix)]
    #[test]
    fn a_name_with_a_nul_byte_is_invalid() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempdir().unwrap();
        let bad = dir.path().join(std::ffi::OsStr::from_bytes(b"a\0b"));
        let err = rename_to_free_name(&bad, &dir.path().join("b.txt")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn a_disk_without_the_flag_moves_the_file_to_a_free_name() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "one").unwrap();
        rename_with(
            &dir.path().join("a.txt"),
            &dir.path().join("b.txt"),
            |_, _| Err(not_supported()),
        )
        .unwrap();
        assert_eq!(listed(dir.path()), ["b.txt"]);
    }

    #[test]
    fn a_disk_without_the_flag_still_keeps_a_taken_name() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "one").unwrap();
        fs::write(dir.path().join("b.txt"), "two").unwrap();
        let err = rename_with(
            &dir.path().join("a.txt"),
            &dir.path().join("b.txt"),
            |_, _| Err(not_supported()),
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(dir.path().join("b.txt")).unwrap(), "two");
    }

    #[test]
    fn other_errors_do_not_trigger_the_fallback() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "one").unwrap();
        let err = rename_with(
            &dir.path().join("a.txt"),
            &dir.path().join("b.txt"),
            |_, _| Err(io::ErrorKind::PermissionDenied.into()),
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(listed(dir.path()), ["a.txt"]);
    }

    #[cfg(unix)]
    #[test]
    fn the_codes_of_a_disk_without_the_flag_are_recognised() {
        for code in [libc::ENOTSUP, libc::EINVAL, libc::ENOSYS] {
            assert!(unsupported(&io::Error::from_raw_os_error(code)));
        }
        assert!(unsupported(&not_supported()));
        assert!(!unsupported(&io::Error::from_raw_os_error(libc::EEXIST)));
        assert!(!unsupported(&io::ErrorKind::NotFound.into()));
    }

    #[test]
    fn a_file_changes_only_its_case_through_a_temporary_name() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "one").unwrap();
        rename_via_temp(&dir.path().join("a.txt"), &dir.path().join("A.TXT")).unwrap();
        assert_eq!(listed(dir.path()), ["A.TXT"]);
    }

    #[test]
    fn a_temporary_name_that_is_taken_is_skipped() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "one").unwrap();
        let busy = format!(".oryn-case-{}-0", std::process::id());
        fs::write(dir.path().join(&busy), "busy").unwrap();
        rename_via_temp(&dir.path().join("a.txt"), &dir.path().join("A.TXT")).unwrap();
        assert_eq!(listed(dir.path()), [busy.clone(), "A.TXT".to_string()]);
        assert_eq!(fs::read_to_string(dir.path().join(busy)).unwrap(), "busy");
    }

    #[test]
    fn a_missing_source_stops_the_temporary_move() {
        let dir = tempdir().unwrap();
        let err =
            rename_via_temp(&dir.path().join("a.txt"), &dir.path().join("A.TXT")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn a_file_that_cannot_land_goes_back_to_its_name() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "one").unwrap();
        let calls = Cell::new(0);
        let err = via_temp(
            &dir.path().join("a.txt"),
            &dir.path().join("A.TXT"),
            |from, to| {
                calls.set(calls.get() + 1);
                if calls.get() == 2 {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                rename_to_free_name(from, to)
            },
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(calls.get(), 3);
        assert_eq!(listed(dir.path()), ["a.txt"]);
        assert_eq!(fs::read_to_string(dir.path().join("a.txt")).unwrap(), "one");
    }

    #[test]
    fn a_file_that_cannot_go_back_is_named_in_the_error() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "one").unwrap();
        let calls = Cell::new(0);
        let err = via_temp(
            &dir.path().join("a.txt"),
            &dir.path().join("A.TXT"),
            |from, to| {
                calls.set(calls.get() + 1);
                if calls.get() == 1 {
                    return rename_to_free_name(from, to);
                }
                Err(io::ErrorKind::AlreadyExists.into())
            },
        )
        .unwrap_err();
        let left = listed(dir.path());
        assert_eq!(left.len(), 1);
        assert!(left[0].starts_with(".oryn-case-"), "{left:?}");
        assert_eq!(
            err.to_string(),
            format!(
                "{}. The file is now \u{201c}{}\u{201d}.",
                io::Error::from(io::ErrorKind::AlreadyExists),
                left[0]
            )
        );
        assert_eq!(err.kind(), io::ErrorKind::Other);
    }

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn padded(prefix: &str, total: usize) -> String {
        format!("{prefix}{}", "x".repeat(total - prefix.len()))
    }

    #[test]
    fn a_short_path_stays_as_it_is() {
        let short = units(&padded(r"C:\dir\", 247));
        assert_eq!(long_form(&short), short);
    }

    #[test]
    fn a_path_of_248_units_gets_the_long_prefix() {
        let path = padded(r"C:\dir\", 248);
        assert_eq!(
            String::from_utf16(&long_form(&units(&path))).unwrap(),
            format!(r"\\?\{path}")
        );
    }

    #[test]
    fn a_network_path_gets_the_unc_prefix() {
        let path = padded(r"\\server\share\", 300);
        assert_eq!(
            String::from_utf16(&long_form(&units(&path))).unwrap(),
            format!(r"\\?\UNC\{}", &path[2..])
        );
    }

    #[test]
    fn a_path_with_a_prefix_already_stays_as_it_is() {
        for prefix in [r"\\?\C:\", r"\\.\C:\", r"\\?\UNC\s\"] {
            let path = units(&padded(prefix, 300));
            assert_eq!(long_form(&path), path);
        }
    }

    #[test]
    fn half_of_a_surrogate_pair_is_not_changed() {
        let mut path = units(&padded(r"C:\dir\", 300));
        path[10] = 0xD800;
        let long = long_form(&path);
        assert_eq!(long.len(), path.len() + 4);
        assert_eq!(&long[4..], &path[..]);
    }

    #[cfg(windows)]
    #[test]
    fn a_file_in_a_folder_with_a_path_over_300_units_is_renamed() {
        let dir = tempdir().unwrap();
        let mut deep = dir.path().to_path_buf();
        while deep.as_os_str().len() < 320 {
            deep.push("d".repeat(40));
        }
        let long = Path::new(&format!(r"\\?\{}", deep.display())).to_path_buf();
        fs::create_dir_all(&long).unwrap();
        fs::write(long.join("a.txt"), "one").unwrap();
        rename_to_free_name(&deep.join("a.txt"), &deep.join("b.txt")).unwrap();
        assert_eq!(listed(&long), ["b.txt"]);
    }
}
