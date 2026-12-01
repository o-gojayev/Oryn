use std::path::Path;

use crate::fs_safe::SafeRoot;
use crate::preview::Kind;

pub fn editable(kind: Kind, truncated: bool) -> bool {
    matches!(kind, Kind::Text | Kind::Code(_) | Kind::Markdown) && !truncated
}

pub fn to_disk(edited: &str, original: &str) -> String {
    let crlf = original.contains("\r\n");
    let eol = if crlf { "\r\n" } else { "\n" };
    let lf = edited.replace("\r\n", "\n");
    let mut text = if crlf { lf.replace('\n', eol) } else { lf };
    if original.ends_with('\n') && !text.ends_with('\n') {
        text.push_str(eol);
    }
    text
}

pub fn save_text(path: &Path, text: &str) -> Result<(), String> {
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let path = real.as_path();
    let name = path
        .file_name()
        .ok_or_else(|| "Could not save: the file has no name.".to_string())?;
    let dir = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let failed = || {
        format!(
            "Could not save {}. The file was not changed.",
            name.to_string_lossy()
        )
    };
    let root = SafeRoot::open(dir).map_err(|_| failed())?;
    root.write_file(
        Path::new(name),
        &mut text.as_bytes(),
        text.len() as u64,
        mode_of(path),
    )
    .map(|_| ())
    .map_err(|_| failed())
}

#[cfg(unix)]
fn mode_of(path: &Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .ok()
        .map(|m| m.permissions().mode() & 0o7777)
}

#[cfg(not(unix))]
fn mode_of(_: &Path) -> Option<u32> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::Lang;

    #[test]
    fn only_complete_text_files_are_editable() {
        assert!(editable(Kind::Text, false));
        assert!(editable(Kind::Code(Lang::CLike), false));
        assert!(editable(Kind::Markdown, false));
        assert!(!editable(Kind::Text, true));
        assert!(!editable(Kind::Markdown, true));
        for kind in [
            Kind::Image,
            Kind::Office,
            Kind::Audio,
            Kind::Video,
            Kind::Pdf,
            Kind::Binary,
        ] {
            assert!(!editable(kind, false));
        }
    }

    #[test]
    fn a_crlf_file_stays_crlf() {
        assert_eq!(to_disk("a\nb\n", "x\r\ny\r\n"), "a\r\nb\r\n");
    }

    #[test]
    fn an_lf_file_stays_lf() {
        assert_eq!(to_disk("a\nb\n", "x\ny\n"), "a\nb\n");
    }

    #[test]
    fn crlf_is_not_doubled() {
        assert_eq!(to_disk("a\r\nb\r\n", "x\r\n"), "a\r\nb\r\n");
    }

    #[test]
    fn a_trailing_newline_is_kept() {
        assert_eq!(to_disk("a", "x\n"), "a\n");
        assert_eq!(to_disk("a", "x\r\n"), "a\r\n");
    }

    #[test]
    fn no_newline_is_added_when_the_original_had_none() {
        assert_eq!(to_disk("a\n", "x"), "a\n");
        assert_eq!(to_disk("a", "x"), "a");
    }

    #[test]
    fn save_replaces_the_file_and_keeps_no_part_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("notes.txt");
        std::fs::write(&path, "old").unwrap();
        save_text(&path, "new text\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new text\n");
        let names: Vec<_> = std::fs::read_dir(tmp.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["notes.txt"]);
    }

    #[test]
    fn save_into_a_missing_folder_fails_and_writes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("gone").join("notes.txt");
        assert!(save_text(&path, "text").is_err());
        assert!(!path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_save_keeps_the_old_file() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("notes.txt");
        std::fs::write(&path, "old").unwrap();
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
        let result = save_text(&path, "new");
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(result.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "old");
    }

    #[cfg(unix)]
    #[test]
    fn a_save_keeps_the_file_mode() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("run.sh");
        std::fs::write(&path, "old").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o750)).unwrap();
        save_text(&path, "new").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o750);
    }

    #[cfg(unix)]
    #[test]
    fn saving_through_a_symlink_keeps_the_link_and_changes_the_target() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("real.txt");
        let link = tmp.path().join("link.txt");
        std::fs::write(&target, "old\n").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        save_text(&link, "new\n").unwrap();
        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new\n");
    }
}
