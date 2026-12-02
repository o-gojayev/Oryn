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
        #[cfg(target_os = "macos")]
        let before = crate::trash_view::trash_names();
        trash::delete(cleaned).map_err(|e| anyhow::anyhow!("Failed to move to trash: {e}"))?;
        #[cfg(target_os = "macos")]
        crate::trash_view::note_trashed(&before, path);
        if path.symlink_metadata().is_ok() {
            anyhow::bail!("Failed to move to trash: item is still present at original path");
        }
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
