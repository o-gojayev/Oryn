use anyhow::bail;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::no_replace::{rename_to_free_name, rename_via_temp};
use crate::services::ServiceResult;
use crate::tools::launch::Os;
use crate::ui::rename::check_name;

fn normalize_parent(p: &Path) -> PathBuf {
    if let Ok(canon) = p.canonicalize() {
        return canon;
    }
    let mut normalized = PathBuf::new();
    for comp in p.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            c => normalized.push(c.as_os_str()),
        }
    }
    normalized
}

pub fn rename(src: &str, dst: &str) -> ServiceResult<()> {
    let src_clean = src.trim_end_matches(std::path::is_separator);
    let dst_clean = dst.trim_end_matches(std::path::is_separator);
    let src_path = Path::new(src_clean);
    let dst_path = Path::new(dst_clean);

    if src_path.symlink_metadata().is_err() {
        bail!("Source file does not exist: {src}");
    }

    let src_parent = src_path.parent().unwrap_or(Path::new(""));
    let dst_parent = dst_path.parent().unwrap_or(Path::new(""));

    let src_norm = normalize_parent(src_parent);
    let dst_norm = normalize_parent(dst_parent);

    #[cfg(windows)]
    let parents_match = {
        let s1 = src_norm.to_string_lossy().to_lowercase();
        let s2 = dst_norm.to_string_lossy().to_lowercase();
        s1 == s2 || src_parent == dst_parent
    };

    #[cfg(not(windows))]
    let parents_match = src_norm == dst_norm || src_parent == dst_parent;

    if !parents_match {
        bail!("Rename destination cannot change parent directory (use move instead)");
    }

    let dst_name = match dst_path.file_name().and_then(|n| n.to_str()) {
        Some(name) => name,
        None => bail!("Invalid destination file name"),
    };

    if let Err(msg) = check_name(dst_name, Os::current()) {
        bail!("{msg}");
    }

    if src_path == dst_path {
        return Ok(());
    }

    if name_taken(src_path, dst_path) {
        bail!("\u{201c}{dst_name}\u{201d} already exists.");
    }

    let moved = if dst_path.symlink_metadata().is_ok() {
        rename_via_temp(src_path, dst_path)
    } else {
        rename_to_free_name(src_path, dst_path)
    };
    moved.map_err(|e| rename_error(e, src, dst, dst_name))?;
    Ok(())
}

fn rename_error(e: io::Error, src: &str, dst: &str, name: &str) -> anyhow::Error {
    if e.kind() == io::ErrorKind::AlreadyExists {
        return anyhow::anyhow!("\u{201c}{name}\u{201d} already exists.");
    }
    if e.get_ref().is_some() {
        return anyhow::anyhow!("Failed to rename {src} to {dst}: {e}");
    }
    anyhow::Error::new(e).context(format!("Failed to rename {src} to {dst}"))
}

fn name_taken(src: &Path, dst: &Path) -> bool {
    if src == dst {
        return false;
    }
    let old = src.file_name();
    let dir = dst.parent().unwrap_or(Path::new(""));
    let listing: Option<Vec<std::ffi::OsString>> = fs::read_dir(dir).ok().map(|entries| {
        entries
            .flatten()
            .map(|entry| entry.file_name())
            .filter(|name| Some(name.as_os_str()) != old)
            .collect()
    });
    if listing
        .iter()
        .flatten()
        .any(|name| Some(name.as_os_str()) == dst.file_name())
    {
        return true;
    }
    if dst.symlink_metadata().is_err() {
        return false;
    }
    if !same_entry(src, dst) {
        return true;
    }
    let wanted = lowered(dst.file_name());
    match listing {
        Some(names) => names
            .iter()
            .any(|name| lowered(Some(name.as_os_str())) == wanted),
        None => lowered(old) != wanted,
    }
}

fn lowered(name: Option<&std::ffi::OsStr>) -> String {
    name.map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

#[cfg(unix)]
pub(crate) type EntryId = (u64, u64);

#[cfg(unix)]
pub(crate) fn entry_id(_path: &Path, meta: &fs::Metadata) -> Option<EntryId> {
    use std::os::unix::fs::MetadataExt;
    Some((meta.dev(), meta.ino()))
}

#[cfg(unix)]
pub(crate) fn same_entry(src: &Path, dst: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    src.symlink_metadata()
        .ok()
        .zip(dst.symlink_metadata().ok())
        .is_some_and(|(a, b)| a.dev() == b.dev() && a.ino() == b.ino())
}

#[cfg(windows)]
pub(crate) type EntryId = (u32, u64);

#[cfg(windows)]
pub(crate) fn entry_id(path: &Path, _meta: &fs::Metadata) -> Option<EntryId> {
    windows_identity(path)
}

#[cfg(windows)]
fn windows_identity(path: &Path) -> Option<EntryId> {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT,
    };

    let file = OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .ok()?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }.ok()?;
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    Some((info.dwVolumeSerialNumber, index))
}

#[cfg(windows)]
pub(crate) fn same_entry(src: &Path, dst: &Path) -> bool {
    match (windows_identity(src), windows_identity(dst)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

#[cfg(not(any(unix, windows)))]
pub(crate) type EntryId = ();

#[cfg(not(any(unix, windows)))]
pub(crate) fn entry_id(_path: &Path, _meta: &fs::Metadata) -> Option<EntryId> {
    None
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn same_entry(_src: &Path, _dst: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::no_replace::rename_to_free_name;
    use tempfile::tempdir;

    #[test]
    fn validates_rename_basename_only() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("foo.txt");
        fs::write(&file, "hello").unwrap();

        let valid_dst = dir.path().join("bar.txt");
        assert!(rename(file.to_str().unwrap(), valid_dst.to_str().unwrap()).is_ok());
        assert!(!file.exists());
        assert!(valid_dst.exists());

        let invalid_dst = dir.path().join("../escaped.txt");
        assert!(rename(valid_dst.to_str().unwrap(), invalid_dst.to_str().unwrap()).is_err());
    }

    #[test]
    fn renames_directory_with_trailing_slash() {
        let dir = tempdir().unwrap();
        let sub = dir.path().join("my_folder");
        fs::create_dir(&sub).unwrap();

        let src_with_slash = format!("{}/", sub.to_str().unwrap());
        let dst = dir.path().join("renamed_folder");
        let dst_with_slash = format!("{}/", dst.to_str().unwrap());

        assert!(rename(&src_with_slash, &dst_with_slash).is_ok());
        assert!(!sub.exists());
        assert!(dst.exists());
    }

    #[cfg(not(windows))]
    #[test]
    fn renames_names_that_only_windows_refuses() {
        let dir = tempdir().unwrap();
        let mut current = dir.path().join("test.txt");
        fs::write(&current, "hello").unwrap();

        for name in ["what?.txt", "a: b.txt", "CON", "draft."] {
            let dst = dir.path().join(name);
            rename(current.to_str().unwrap(), dst.to_str().unwrap()).unwrap();
            assert_eq!(listed(dir.path()), [name]);
            assert_eq!(fs::read_to_string(&dst).unwrap(), "hello");
            current = dst;
        }
    }

    #[cfg(windows)]
    #[test]
    fn rejects_windows_reserved_names_and_invalid_chars() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("test.txt");
        fs::write(&file, "hello").unwrap();

        let con_dst = dir.path().join("CON.txt");
        assert!(rename(file.to_str().unwrap(), con_dst.to_str().unwrap()).is_err());

        let aux_dst = dir.path().join("aux");
        assert!(rename(file.to_str().unwrap(), aux_dst.to_str().unwrap()).is_err());

        let invalid_char_dst = dir.path().join("bad:name.txt");
        assert!(rename(file.to_str().unwrap(), invalid_char_dst.to_str().unwrap()).is_err());

        let trailing_dot = dir.path().join("name.");
        assert!(rename(file.to_str().unwrap(), trailing_dot.to_str().unwrap()).is_err());
    }

    #[cfg(not(windows))]
    #[test]
    fn a_trailing_backslash_is_part_of_the_name_on_macos_and_linux() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a\\"), "back").unwrap();
        fs::write(dir.path().join("a"), "plain").unwrap();

        let back = dir.path().join("a\\");
        let b = dir.path().join("b");
        rename(back.to_str().unwrap(), b.to_str().unwrap()).unwrap();
        assert_eq!(listed(dir.path()), ["a", "b"]);
        assert_eq!(fs::read_to_string(dir.path().join("a")).unwrap(), "plain");
        assert_eq!(fs::read_to_string(&b).unwrap(), "back");

        let draft = dir.path().join("draft\\");
        rename(b.to_str().unwrap(), draft.to_str().unwrap()).unwrap();
        assert_eq!(listed(dir.path()), ["a", "draft\\"]);
    }

    #[test]
    fn a_name_of_spaces_only_is_refused_and_the_file_stays() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("notes.txt");
        fs::write(&file, "hello").unwrap();

        let blank = dir.path().join("   ");
        let err = rename(file.to_str().unwrap(), blank.to_str().unwrap()).unwrap_err();
        assert_eq!(err.to_string(), "Enter a name.");
        assert_eq!(listed(dir.path()), ["notes.txt"]);
        assert_eq!(fs::read_to_string(&file).unwrap(), "hello");
    }

    #[test]
    fn a_nul_name_is_refused_and_the_file_stays() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("notes.txt");
        fs::write(&file, "hello").unwrap();

        let nul = dir.path().join("a\0b.txt");
        let err = rename(file.to_str().unwrap(), nul.to_str().unwrap()).unwrap_err();
        assert_eq!(
            err.to_string(),
            "Names can't contain a control character (U+0000)."
        );
        assert_eq!(listed(dir.path()), ["notes.txt"]);
    }

    #[cfg(not(windows))]
    #[test]
    fn a_trailing_space_is_part_of_the_name_on_macos_and_linux() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("notes.txt");
        fs::write(&file, "hello").unwrap();

        let draft = dir.path().join("draft ");
        rename(file.to_str().unwrap(), draft.to_str().unwrap()).unwrap();
        assert_eq!(listed(dir.path()), ["draft "]);
    }

    #[cfg(windows)]
    #[test]
    fn a_trailing_space_is_refused_on_windows_and_the_file_stays() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("notes.txt");
        fs::write(&file, "hello").unwrap();

        let draft = dir.path().join("draft ");
        let err = rename(file.to_str().unwrap(), draft.to_str().unwrap()).unwrap_err();
        assert_eq!(err.to_string(), "Names can't end with a space on Windows.");
        assert_eq!(listed(dir.path()), ["notes.txt"]);
    }

    fn listed(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_name_taken_by_another_file_is_refused_and_both_stay() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("notes.txt");
        let other = dir.path().join("taken.txt");
        fs::write(&file, "hello").unwrap();
        fs::write(&other, "other").unwrap();

        let err = rename(file.to_str().unwrap(), other.to_str().unwrap()).unwrap_err();
        assert_eq!(err.to_string(), "\u{201c}taken.txt\u{201d} already exists.");
        assert_eq!(fs::read_to_string(&file).unwrap(), "hello");
        assert_eq!(fs::read_to_string(&other).unwrap(), "other");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_case_only_rename_refuses_another_file_on_a_case_sensitive_disk() {
        let dir = tempdir().unwrap();
        let lower = dir.path().join("shout.txt");
        let upper = dir.path().join("SHOUT.txt");
        fs::write(&lower, "lower").unwrap();
        fs::write(&upper, "upper").unwrap();

        let err = rename(lower.to_str().unwrap(), upper.to_str().unwrap()).unwrap_err();
        assert_eq!(err.to_string(), "\u{201c}SHOUT.txt\u{201d} already exists.");
        assert_eq!(fs::read_to_string(&lower).unwrap(), "lower");
        assert_eq!(fs::read_to_string(&upper).unwrap(), "upper");
    }

    #[test]
    fn a_case_only_rename_works_in_any_alphabet() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("\u{e4}rger.txt");
        let upper = dir.path().join("\u{c4}rger.txt");
        fs::write(&file, "hello").unwrap();

        rename(file.to_str().unwrap(), upper.to_str().unwrap()).unwrap();
        assert_eq!(listed(dir.path()), ["\u{c4}rger.txt"]);
        assert_eq!(fs::read_to_string(&upper).unwrap(), "hello");
    }

    #[test]
    fn renaming_to_the_same_name_changes_nothing() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("notes.txt");
        fs::write(&file, "hello").unwrap();

        rename(file.to_str().unwrap(), file.to_str().unwrap()).unwrap();
        assert_eq!(listed(dir.path()), ["notes.txt"]);
        assert_eq!(fs::read_to_string(&file).unwrap(), "hello");
    }

    #[cfg(unix)]
    #[test]
    fn renaming_to_the_same_name_does_not_touch_the_folder() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir().unwrap();
        let file = dir.path().join("notes.txt");
        fs::write(&file, "hello").unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
        let result = rename(file.to_str().unwrap(), file.to_str().unwrap());
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
        result.unwrap();
        assert_eq!(listed(dir.path()), ["notes.txt"]);
    }

    #[test]
    fn a_rename_error_with_its_own_text_shows_that_text() {
        let left = io::Error::other("Access denied. The file is now \u{201c}x\u{201d}.");
        assert_eq!(
            rename_error(left, "/a", "/A", "A").to_string(),
            "Failed to rename /a to /A: Access denied. The file is now \u{201c}x\u{201d}."
        );
    }

    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn a_case_only_name_of_another_file_is_refused_on_a_disk_that_ignores_case() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("notes.txt");
        let other = dir.path().join("taken.txt");
        let upper = dir.path().join("TAKEN.txt");
        fs::write(&file, "hello").unwrap();
        fs::write(&other, "other").unwrap();
        if !upper.exists() {
            return;
        }

        let err = rename(file.to_str().unwrap(), upper.to_str().unwrap()).unwrap_err();
        assert_eq!(err.to_string(), "\u{201c}TAKEN.txt\u{201d} already exists.");
        assert_eq!(fs::read_to_string(&file).unwrap(), "hello");
        assert_eq!(fs::read_to_string(&other).unwrap(), "other");
    }

    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn a_case_only_name_that_is_a_hard_link_of_the_source_is_refused_on_a_disk_that_ignores_case() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("a.txt");
        let link = dir.path().join("b.txt");
        let upper = dir.path().join("B.TXT");
        fs::write(&file, "hello").unwrap();
        fs::hard_link(&file, &link).unwrap();
        if !upper.exists() {
            return;
        }

        let err = rename(file.to_str().unwrap(), upper.to_str().unwrap()).unwrap_err();
        assert_eq!(err.to_string(), "\u{201c}B.TXT\u{201d} already exists.");
        assert_eq!(fs::read_to_string(&file).unwrap(), "hello");
        assert_eq!(fs::read_to_string(&link).unwrap(), "hello");
    }

    #[cfg(unix)]
    #[test]
    fn a_taken_name_in_a_folder_that_cannot_be_listed_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir().unwrap();
        let file = dir.path().join("notes.txt");
        let other = dir.path().join("taken.txt");
        fs::write(&file, "hello").unwrap();
        fs::write(&other, "other").unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o300)).unwrap();
        let result = rename(file.to_str().unwrap(), other.to_str().unwrap());
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();

        assert_eq!(
            result.unwrap_err().to_string(),
            "\u{201c}taken.txt\u{201d} already exists."
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), "hello");
        assert_eq!(fs::read_to_string(&other).unwrap(), "other");
    }

    #[cfg(unix)]
    #[test]
    fn renaming_a_link_whose_target_is_gone_works() {
        let dir = tempdir().unwrap();
        let link = dir.path().join("gone link");
        let target = dir.path().join("missing.txt");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        let renamed = dir.path().join("renamed link");
        rename(link.to_str().unwrap(), renamed.to_str().unwrap()).unwrap();
        assert_eq!(listed(dir.path()), ["renamed link"]);
        assert_eq!(fs::read_link(&renamed).unwrap(), target);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_name_that_differs_only_in_unicode_form_from_another_file_is_refused() {
        let dir = tempdir().unwrap();
        let decomposed = dir.path().join("e\u{301}.txt");
        let composed = dir.path().join("\u{e9}.txt");
        let file = dir.path().join("x.txt");
        fs::write(&decomposed, "other").unwrap();
        if !composed.exists() {
            return;
        }
        fs::write(&file, "hello").unwrap();

        let err = rename(file.to_str().unwrap(), composed.to_str().unwrap()).unwrap_err();
        assert_eq!(
            err.to_string(),
            "\u{201c}\u{e9}.txt\u{201d} already exists."
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), "hello");
        assert_eq!(fs::read_to_string(&decomposed).unwrap(), "other");
    }

    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn a_case_only_change_works_when_a_hard_link_of_the_file_is_in_the_folder() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("a.txt");
        let link = dir.path().join("b.txt");
        let upper = dir.path().join("A.TXT");
        fs::write(&file, "hello").unwrap();
        fs::hard_link(&file, &link).unwrap();

        rename(file.to_str().unwrap(), upper.to_str().unwrap()).unwrap();
        assert_eq!(listed(dir.path()), ["A.TXT", "b.txt"]);
        assert_eq!(fs::read_to_string(&upper).unwrap(), "hello");
        assert_eq!(fs::read_to_string(&link).unwrap(), "hello");
    }

    #[cfg(unix)]
    #[test]
    fn the_name_of_a_hard_link_of_the_file_is_refused() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("a.txt");
        let link = dir.path().join("b.txt");
        fs::write(&file, "hello").unwrap();
        fs::hard_link(&file, &link).unwrap();

        let err = rename(file.to_str().unwrap(), link.to_str().unwrap()).unwrap_err();
        assert_eq!(err.to_string(), "\u{201c}b.txt\u{201d} already exists.");
        assert_eq!(listed(dir.path()), ["a.txt", "b.txt"]);
    }

    #[cfg(unix)]
    #[test]
    fn the_name_of_a_hard_link_in_a_folder_that_cannot_be_listed_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir().unwrap();
        let file = dir.path().join("a.txt");
        let link = dir.path().join("b.txt");
        fs::write(&file, "hello").unwrap();
        fs::hard_link(&file, &link).unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o300)).unwrap();
        let result = rename(file.to_str().unwrap(), link.to_str().unwrap());
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();

        assert_eq!(
            result.unwrap_err().to_string(),
            "\u{201c}b.txt\u{201d} already exists."
        );
        assert_eq!(listed(dir.path()), ["a.txt", "b.txt"]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_case_only_change_in_a_folder_that_cannot_be_listed_works() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir().unwrap();
        let file = dir.path().join("a.txt");
        let upper = dir.path().join("A.TXT");
        fs::write(&file, "hello").unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o300)).unwrap();
        let result = rename(file.to_str().unwrap(), upper.to_str().unwrap());
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();

        result.unwrap();
        assert_eq!(listed(dir.path()), ["A.TXT"]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_change_of_unicode_form_only_renames_the_file() {
        let dir = tempdir().unwrap();
        let decomposed = dir.path().join("e\u{301}.txt");
        let composed = dir.path().join("\u{e9}.txt");
        fs::write(&decomposed, "hello").unwrap();

        rename(decomposed.to_str().unwrap(), composed.to_str().unwrap()).unwrap();
        assert_eq!(listed(dir.path()), ["\u{e9}.txt"]);
    }

    #[test]
    fn a_name_that_appears_during_the_rename_is_reported_as_taken() {
        let err = rename_error(io::ErrorKind::AlreadyExists.into(), "a", "b", "b");
        assert_eq!(err.to_string(), "\u{201c}b\u{201d} already exists.");
        let err = rename_error(io::ErrorKind::PermissionDenied.into(), "a", "b", "b");
        assert_eq!(err.to_string(), "Failed to rename a to b");
    }

    #[test]
    fn a_name_that_appears_after_the_check_keeps_the_other_file() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("a.txt");
        let late = dir.path().join("b.txt");
        fs::write(&file, "hello").unwrap();
        fs::write(&late, "late").unwrap();

        let err = rename_to_free_name(&file, &late).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&late).unwrap(), "late");
        assert_eq!(fs::read_to_string(&file).unwrap(), "hello");
    }
}
