use std::path::Path;

use crate::preview::Kind;
use std::io::Write;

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

pub fn read_for_edit(path: &Path, max: u64) -> Result<String, String> {
    let bytes =
        std::fs::read(path).map_err(|_| "Could not open the file for editing.".to_string())?;
    if bytes.len() as u64 > max {
        return Err("This file is too large to edit here.".into());
    }
    String::from_utf8(bytes)
        .map_err(|_| "This file is not UTF-8 text, so it can't be edited here.".into())
}

pub fn save_text(path: &Path, text: &str) -> Result<(), String> {
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let name = real
        .file_name()
        .ok_or_else(|| "Could not save: the file has no name.".to_string())?
        .to_string_lossy()
        .into_owned();
    let dir = match real.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => Path::new(".").to_path_buf(),
    };
    let failed = || format!("Could not save {name}. The file was not changed.");
    let (temp, mut file) = staging_file(&dir, &name).map_err(|_| failed())?;
    let written = (|| -> std::io::Result<()> {
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        keep_mode(&real, &temp)?;
        std::fs::rename(&temp, &real)
    })();
    written.map_err(|_| {
        let _ = std::fs::remove_file(&temp);
        failed()
    })
}

fn staging_file(dir: &Path, name: &str) -> std::io::Result<(std::path::PathBuf, std::fs::File)> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    claim_staging_name(dir, name, stamp, |temp| {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(temp)
    })
}

fn claim_staging_name(
    dir: &Path,
    name: &str,
    stamp: u128,
    mut open: impl FnMut(&Path) -> std::io::Result<std::fs::File>,
) -> std::io::Result<(std::path::PathBuf, std::fs::File)> {
    let mut last = None;
    for attempt in 0..16u32 {
        let temp = dir.join(format!(
            ".{name}.{}-{stamp}-{attempt}.oryn-save",
            std::process::id()
        ));
        match open(&temp) {
            Ok(file) => return Ok((temp, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("no free staging name")))
}

#[cfg(unix)]
fn keep_mode(original: &Path, temp: &Path) -> std::io::Result<()> {
    match std::fs::metadata(original) {
        Ok(meta) => std::fs::set_permissions(temp, meta.permissions()),
        Err(_) => Ok(()),
    }
}

#[cfg(not(unix))]
fn keep_mode(_: &Path, _: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::Lang;

    #[test]
    fn a_staging_name_is_skipped_when_taken_and_the_save_gives_up_after_sixteen() {
        let dir = tempfile::tempdir().unwrap();
        let taken = dir
            .path()
            .join(format!(".x.txt.{}-7-0.oryn-save", std::process::id()));
        std::fs::write(&taken, "").unwrap();
        let (temp, _file) = claim_staging_name(dir.path(), "x.txt", 7, |p| {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(p)
        })
        .unwrap();
        assert!(temp
            .to_string_lossy()
            .ends_with(&format!("{}-7-1.oryn-save", std::process::id())));

        let tries = std::cell::Cell::new(0);
        let err = claim_staging_name(Path::new("."), "x.txt", 7, |_| {
            tries.set(tries.get() + 1);
            Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists))
        })
        .unwrap_err();
        assert_eq!(tries.get(), 16);
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
    }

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

    #[test]
    fn a_save_never_touches_an_unrelated_staging_file() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("notes.txt");
        let other = tmp.path().join(".notes.txt.oryn-part");
        std::fs::write(&file, "old\n").unwrap();
        std::fs::write(&other, "keep me").unwrap();
        save_text(&file, "new\n").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new\n");
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "keep me");
        let left: Vec<_> = std::fs::read_dir(tmp.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".oryn-save"))
            .collect();
        assert!(left.is_empty());
    }

    #[test]
    fn only_utf8_files_of_a_fitting_size_open_for_editing() {
        let tmp = tempfile::tempdir().unwrap();
        let good = tmp.path().join("good.txt");
        let latin = tmp.path().join("latin.txt");
        std::fs::write(&good, "a\r\nb\r\n").unwrap();
        std::fs::write(&latin, [0x61, 0xff, 0x62, 0x0a]).unwrap();
        assert_eq!(read_for_edit(&good, 100).unwrap(), "a\r\nb\r\n");
        assert_eq!(
            read_for_edit(&latin, 100).unwrap_err(),
            "This file is not UTF-8 text, so it can't be edited here."
        );
        assert_eq!(
            read_for_edit(&good, 3).unwrap_err(),
            "This file is too large to edit here."
        );
        assert!(read_for_edit(&tmp.path().join("missing.txt"), 100).is_err());
    }
}
