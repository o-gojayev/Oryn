use std::fs;
use std::io::Write;
use std::path::Path;

use crate::services::ServiceResult;

pub fn delete_target(full_path: &str) -> ServiceResult<&str> {
    if full_path.trim().is_empty() {
        anyhow::bail!("Refusing to delete an empty path");
    }
    #[cfg(windows)]
    let text = full_path.trim();
    #[cfg(not(windows))]
    let text = full_path;
    let is_root = text == "/"
        || text.eq_ignore_ascii_case("\\")
        || (text.len() == 2 && text.as_bytes()[1] == b':')
        || (text.len() == 3
            && text.as_bytes()[1] == b':'
            && (text.ends_with('\\') || text.ends_with('/')));
    let cleaned = if is_root {
        text
    } else {
        text.trim_end_matches(std::path::is_separator)
    };
    if cleaned.is_empty() {
        anyhow::bail!("Refusing to delete an empty path");
    }
    Ok(cleaned)
}

pub fn delete_path(full_path: &str, use_trash: bool, log_path: Option<&Path>) -> ServiceResult<()> {
    let cleaned = delete_target(full_path)?;

    let path = Path::new(cleaned);
    if use_trash {
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy();
        if path.symlink_metadata().is_err() {
            anyhow::bail!("{}", trash_message(&name, GONE));
        }
        #[cfg(target_os = "macos")]
        {
            let landed = move_to_trash(path)
                .map_err(|e| anyhow::anyhow!(trash_message(&name, &clean_reason(&e, path))))?;
            crate::trash_view::note_landed(&landed, path);
        }
        #[cfg(not(target_os = "macos"))]
        trash::delete(cleaned).map_err(|e| anyhow::anyhow!(trash_failure(&name, path, &e)))?;
        ensure_moved(&name, path)?;
    } else {
        if let Err(e) = path.symlink_metadata() {
            anyhow::bail!("Failed to delete {cleaned}: {e}");
        }
        remove_exact(path)?;
    }

    if let Some(log_path) = log_path {
        let line = format!("{}\t{}\n", chrono::Utc::now().to_rfc3339(), full_path);
        if let Some(parent) = log_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Err(e) = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path)
            .and_then(|mut file| file.write_all(line.as_bytes()))
        {
            tracing::warn!("failed to write deletion audit log: {e}");
        }
    }

    Ok(())
}

const GONE: &str = "it is gone or you have no permission";
const STILL_THERE: &str = "it is still there";
const NO_REASON: &str = "the system did not say why";

fn trash_message(name: &str, reason: &str) -> String {
    format!("Could not move {name} to the Trash: {reason}.")
}

#[cfg(any(not(target_os = "macos"), test))]
fn trash_failure(name: &str, path: &Path, error: &trash::Error) -> String {
    let reason = match error {
        trash::Error::Os { description, .. } | trash::Error::Unknown { description } => {
            clean_reason(description, path)
        }
        trash::Error::CouldNotAccess { .. } => GONE.into(),
        #[cfg(all(
            unix,
            not(any(target_os = "macos", target_os = "ios", target_os = "android"))
        ))]
        trash::Error::FileSystem { source, .. }
            if matches!(
                source.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
            ) =>
        {
            GONE.into()
        }
        #[cfg(all(
            unix,
            not(any(target_os = "macos", target_os = "ios", target_os = "android"))
        ))]
        trash::Error::FileSystem { source, .. } => clean_reason(&source.to_string(), path),
        _ => NO_REASON.into(),
    };
    trash_message(name, &reason)
}

#[cfg(target_os = "macos")]
fn move_to_trash(path: &Path) -> Result<std::path::PathBuf, String> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    let mut landed = None;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, Some(&mut landed))
        .map_err(|e| e.localizedDescription().to_string())?;
    Ok(landed
        .and_then(|url| url.path())
        .map(|p| std::path::PathBuf::from(p.to_string()))
        .unwrap_or_default())
}

fn clean_reason(text: &str, path: &Path) -> String {
    let text = text.trim();
    let text = text.strip_prefix("windows error: ").unwrap_or(text);
    let text = text
        .strip_prefix(&format!("{}: ", path.display()))
        .unwrap_or(text);
    let text = match text.rfind(" (") {
        Some(at)
            if text.ends_with(')')
                && (text[at..].contains("0x") || text[at..].contains("os error")) =>
        {
            &text[..at]
        }
        _ => text,
    };
    match text.trim_matches('"').trim_end_matches('.') {
        "" => NO_REASON.into(),
        reason => reason.into(),
    }
}

fn ensure_moved(name: &str, path: &Path) -> ServiceResult<()> {
    if path.symlink_metadata().is_ok() {
        anyhow::bail!("{}", trash_message(name, STILL_THERE));
    }
    Ok(())
}

pub fn remove_exact(path: &Path) -> std::io::Result<()> {
    match path.symlink_metadata() {
        Ok(_) => unlink(path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn unlink(path: &Path) -> std::io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_dir() {
        remove_dir_all_robust(path)
    } else {
        remove_file_robust(path)
    }
}

fn remove_file_robust(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            if let Ok(meta) = fs::symlink_metadata(path) {
                let mut perms = meta.permissions();
                if perms.readonly() {
                    perms.set_readonly(false);
                    let _ = fs::set_permissions(path, perms);
                }
            }
            fs::remove_file(path)
        }
        Err(err) => Err(err),
    }
}

fn remove_dir_all_robust(path: &Path) -> std::io::Result<()> {
    if let Ok(()) = fs::remove_dir_all(path) {
        return Ok(());
    }

    for entry in walkdir::WalkDir::new(path)
        .contents_first(true)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        let p = entry.path();
        if let Ok(meta) = entry.metadata() {
            let mut perms = meta.permissions();
            if perms.readonly() {
                perms.set_readonly(false);
                let _ = fs::set_permissions(p, perms);
            }
        }
    }

    let mut last_err = None;
    for delay_ms in [10, 25, 50, 100, 200] {
        match fs::remove_dir_all(path) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            }
        }
    }

    for entry in walkdir::WalkDir::new(path)
        .contents_first(true)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        let p = entry.path();
        if p == path {
            continue;
        }
        if entry.file_type().is_dir() {
            let _ = fs::remove_dir(p);
        } else {
            let _ = remove_file_robust(p);
        }
    }

    for delay_ms in [10, 25, 50, 100] {
        match fs::remove_dir(path) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            }
        }
    }

    Err(last_err.unwrap_or_else(|| std::io::Error::other("Failed to remove directory")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn deletes_file_without_trash() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("gone.txt");
        fs::write(&file, "x").unwrap();
        delete_path(file.to_str().unwrap(), false, None).unwrap();
        assert!(!file.exists());
    }

    #[test]
    fn trash_request_returns_err_or_trashes_without_silent_unlink() {
        #[cfg(target_os = "macos")]
        let _trash = crate::trash_view::tests::lock();
        let dir = tempdir().unwrap();
        let file = dir.path().join("gone-trash.txt");
        fs::write(&file, "x").unwrap();
        let res = delete_path(file.to_str().unwrap(), true, None);
        if res.is_ok() {
            assert!(!file.exists());
        } else {
            assert!(
                file.exists(),
                "File must be preserved if moving to trash fails"
            );
        }
    }

    #[test]
    fn deletes_directory_without_trash() {
        let dir = tempdir().unwrap();
        let nested = dir.path().join("folder");
        fs::create_dir(&nested).unwrap();
        fs::write(nested.join("a.txt"), "x").unwrap();
        let with_slash = format!("{}/", nested.to_str().unwrap());
        delete_path(&with_slash, false, None).unwrap();
        assert!(!nested.exists());
    }

    #[test]
    fn directory_trash_returns_err_or_trashes_without_silent_unlink() {
        #[cfg(target_os = "macos")]
        let _trash = crate::trash_view::tests::lock();
        let dir = tempdir().unwrap();
        let nested = dir.path().join("folder_trash");
        fs::create_dir(&nested).unwrap();
        fs::write(nested.join("a.txt"), "x").unwrap();
        let res = delete_path(nested.to_str().unwrap(), true, None);
        if res.is_ok() {
            assert!(!nested.exists());
        } else {
            assert!(
                nested.exists(),
                "Directory must be preserved if moving to trash fails"
            );
        }
    }

    #[test]
    fn deletes_directory_with_readonly_file() {
        let dir = tempdir().unwrap();
        let nested = dir.path().join("folder_ro");
        fs::create_dir(&nested).unwrap();
        let ro = nested.join("ro.txt");
        fs::write(&ro, "x").unwrap();
        let mut perms = fs::metadata(&ro).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&ro, perms).unwrap();

        delete_path(nested.to_str().unwrap(), false, None).unwrap();
        assert!(!nested.exists());
    }

    #[cfg(unix)]
    #[test]
    fn remove_exact_keeps_trailing_spaces_in_the_name() {
        let dir = tempdir().unwrap();
        let plain = dir.path().join("report");
        let spaced = dir.path().join("report ");
        fs::write(&plain, "a").unwrap();
        fs::write(&spaced, "b").unwrap();
        remove_exact(&spaced).unwrap();
        assert!(plain.exists());
        assert!(!spaced.exists());
        remove_exact(&spaced).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn remove_exact_reports_an_unreadable_folder_instead_of_succeeding() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir().unwrap();
        let locked = dir.path().join("locked");
        fs::create_dir(&locked).unwrap();
        let inner = locked.join("x");
        fs::write(&inner, "x").unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let denied = remove_exact(&inner);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(denied.is_err());
        assert!(inner.exists());
    }

    #[test]
    fn a_trash_failure_gives_the_system_reason_without_the_path_or_error_number() {
        let path = Path::new(r"C:\Users\me\report.txt");
        let error = trash::Error::Os {
            code: -2144927705,
            description: r"windows error: C:\Users\me\report.txt: the source is in use by another process (0x80270027)".into(),
        };
        assert_eq!(
            trash_failure("report.txt", path, &error),
            "Could not move report.txt to the Trash: the source is in use by another process."
        );
    }

    #[test]
    fn a_trash_failure_drops_the_quotes_around_the_reason_and_its_full_stop() {
        let error = trash::Error::Unknown {
            description: "\"the drive is read only.\"".into(),
        };
        assert_eq!(
            trash_failure("a.txt", Path::new("/x/a.txt"), &error),
            "Could not move a.txt to the Trash: the drive is read only."
        );
    }

    #[test]
    fn a_trash_failure_without_a_reason_says_the_system_did_not_say_why() {
        assert_eq!(
            trash_failure("a.txt", Path::new("/x/a.txt"), &trash::Error::TargetedRoot),
            "Could not move a.txt to the Trash: the system did not say why."
        );
    }

    #[test]
    fn a_trash_failure_on_an_item_the_system_cannot_access_says_it_is_gone_or_no_permission() {
        let error = trash::Error::CouldNotAccess {
            target: "/x/a.txt".into(),
        };
        assert_eq!(
            trash_failure("a.txt", Path::new("/x/a.txt"), &error),
            "Could not move a.txt to the Trash: it is gone or you have no permission."
        );
    }

    #[cfg(all(
        unix,
        not(any(target_os = "macos", target_os = "ios", target_os = "android"))
    ))]
    #[test]
    fn a_trash_failure_on_linux_maps_a_missing_or_denied_item_to_gone_and_keeps_other_io_reasons() {
        let path = Path::new("/x/a.txt");
        let failure = |source: std::io::Error| trash::Error::FileSystem {
            path: path.into(),
            source,
        };
        let gone = "Could not move a.txt to the Trash: it is gone or you have no permission.";
        assert_eq!(
            trash_failure("a.txt", path, &failure(std::io::ErrorKind::NotFound.into())),
            gone
        );
        assert_eq!(
            trash_failure(
                "a.txt",
                path,
                &failure(std::io::ErrorKind::PermissionDenied.into())
            ),
            gone
        );
        assert_eq!(
            trash_failure(
                "a.txt",
                path,
                &failure(std::io::Error::other("the disk is full (os error 28)"))
            ),
            "Could not move a.txt to the Trash: the disk is full."
        );
    }

    #[test]
    fn a_failure_without_a_description_says_so() {
        for description in ["", "\"\"", "."] {
            let error = trash::Error::Unknown {
                description: description.into(),
            };
            assert_eq!(
                trash_failure("report.txt", Path::new("/tmp/report.txt"), &error),
                "Could not move report.txt to the Trash: the system did not say why."
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_item_the_system_cannot_move_keeps_its_place_and_gives_the_system_reason() {
        use std::os::unix::fs::PermissionsExt;
        let _trash = crate::trash_view::tests::lock();
        let dir = tempdir().unwrap();
        let locked = dir.path().join("locked");
        fs::create_dir(&locked).unwrap();
        let file = locked.join("kept.txt");
        fs::write(&file, "x").unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
        let res = delete_path(file.to_str().unwrap(), true, None);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        let text = res.unwrap_err().to_string();
        assert!(
            text.starts_with("Could not move kept.txt to the Trash: "),
            "{text}"
        );
        assert!(!text.ends_with(": the system did not say why."), "{text}");
        assert!(file.is_file());
    }

    #[test]
    fn a_missing_item_is_not_sent_to_the_trash_and_says_it_is_gone() {
        let dir = tempdir().unwrap();
        let gone = dir.path().join("gone.txt");
        assert_eq!(
            delete_path(gone.to_str().unwrap(), true, None)
                .unwrap_err()
                .to_string(),
            "Could not move gone.txt to the Trash: it is gone or you have no permission."
        );
    }

    #[test]
    fn an_item_still_at_its_path_after_the_trash_is_reported_as_still_there() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("stay.txt");
        fs::write(&file, "x").unwrap();
        assert_eq!(
            ensure_moved("stay.txt", &file).unwrap_err().to_string(),
            "Could not move stay.txt to the Trash: it is still there."
        );
    }

    #[test]
    fn refuses_empty_path() {
        assert!(delete_path("   ", false, None).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn permanent_delete_of_a_name_with_a_trailing_space_keeps_its_sibling() {
        let dir = tempdir().unwrap();
        let plain = dir.path().join("report");
        let spaced = dir.path().join("report ");
        fs::write(&plain, "a").unwrap();
        fs::write(&spaced, "b").unwrap();
        delete_path(spaced.to_str().unwrap(), false, None).unwrap();
        assert!(plain.exists());
        assert!(!spaced.exists());
    }

    #[cfg(unix)]
    #[test]
    fn permanent_delete_of_a_name_ending_in_backslash_keeps_the_stem() {
        let dir = tempdir().unwrap();
        let stem = dir.path().join("foo");
        let backslash = dir.path().join("foo\\");
        fs::write(&stem, "a").unwrap();
        fs::write(&backslash, "b").unwrap();
        delete_path(backslash.to_str().unwrap(), false, None).unwrap();
        assert!(stem.exists());
        assert!(!backslash.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_slash_after_a_backslash_name_removes_only_the_slash() {
        let dir = tempdir().unwrap();
        let stem = dir.path().join("foo");
        let backslash = dir.path().join("foo\\");
        fs::write(&stem, "a").unwrap();
        fs::write(&backslash, "b").unwrap();
        delete_path(&format!("{}/", backslash.to_str().unwrap()), false, None).unwrap();
        assert!(stem.exists());
        assert!(!backslash.exists());
    }

    #[cfg(not(windows))]
    #[test]
    fn delete_target_keeps_a_trailing_space_and_a_trailing_backslash() {
        assert_eq!(delete_target("/tmp/report ").unwrap(), "/tmp/report ");
        assert_eq!(delete_target("/tmp/foo\\").unwrap(), "/tmp/foo\\");
        assert_eq!(delete_target("/tmp/foo\\/").unwrap(), "/tmp/foo\\");
        assert_eq!(delete_target("/tmp/dir/").unwrap(), "/tmp/dir");
    }

    #[cfg(windows)]
    #[test]
    fn delete_target_still_trims_trailing_spaces_and_separators_on_windows() {
        assert_eq!(delete_target("C:\\x\\report ").unwrap(), "C:\\x\\report");
        assert_eq!(delete_target("C:\\x\\foo\\").unwrap(), "C:\\x\\foo");
    }

    #[test]
    fn delete_target_keeps_a_drive_root_whole() {
        for root in ["/", "\\", "C:", "C:\\", "C:/"] {
            assert_eq!(delete_target(root).unwrap(), root);
        }
    }

    #[test]
    fn delete_target_refuses_blank_and_separator_only_paths() {
        assert!(delete_target("   ").is_err());
        assert!(delete_target("//").is_err());
        assert!(delete_target("").is_err());
    }

    #[test]
    fn permanent_delete_of_a_missing_item_is_an_error() {
        let dir = tempdir().unwrap();
        let gone = dir.path().join("gone.txt");
        assert!(delete_path(gone.to_str().unwrap(), false, None).is_err());
    }

    #[test]
    fn audit_log_records_the_path_as_it_was_given() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("logged.txt");
        let log = dir.path().join("audit.log");
        fs::write(&file, "x").unwrap();
        let given = format!("{}/", file.to_str().unwrap());
        delete_path(&given, false, Some(&log)).unwrap();
        let text = fs::read_to_string(&log).unwrap();
        assert!(text.ends_with(&format!("\t{given}\n")), "{text}");
    }
}
