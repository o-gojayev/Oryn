use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Occupant {
    Free,
    Folder,
    Link,
    Item,
}

impl Occupant {
    pub(super) fn at(path: &Path) -> Self {
        match fs::symlink_metadata(path) {
            Err(_) => Occupant::Free,
            Ok(meta) if meta.file_type().is_symlink() => Occupant::Link,
            Ok(meta) if meta.is_dir() => Occupant::Folder,
            Ok(_) => Occupant::Item,
        }
    }

    pub(super) fn clear(self, path: &Path) -> std::io::Result<()> {
        match self {
            Occupant::Free => Ok(()),
            Occupant::Folder => Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                FOLDER_IN_THE_WAY,
            )),
            Occupant::Link => unlink(path),
            Occupant::Item => fs::remove_file(path),
        }
    }
}

pub(super) const FOLDER_IN_THE_WAY: &str =
    "A folder with this name is already here, so it was not replaced.";

#[cfg(not(windows))]
fn unlink(path: &Path) -> std::io::Result<()> {
    fs::remove_file(path)
}

#[cfg(windows)]
fn unlink(path: &Path) -> std::io::Result<()> {
    fs::remove_file(path).or_else(|_| fs::remove_dir(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_what_stands_at_a_path() {
        let tmp = tempfile::tempdir().unwrap();
        let (dir, file) = (tmp.path().join("dir"), tmp.path().join("file"));
        fs::create_dir(&dir).unwrap();
        fs::write(&file, "x").unwrap();
        assert_eq!(Occupant::at(&tmp.path().join("none")), Occupant::Free);
        assert_eq!(Occupant::at(&dir), Occupant::Folder);
        assert_eq!(Occupant::at(&file), Occupant::Item);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_folder_is_a_link() {
        let tmp = tempfile::tempdir().unwrap();
        let (dir, link) = (tmp.path().join("dir"), tmp.path().join("link"));
        fs::create_dir(&dir).unwrap();
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        assert_eq!(Occupant::at(&link), Occupant::Link);
        Occupant::Link.clear(&link).unwrap();
        assert!(dir.is_dir() && fs::symlink_metadata(&link).is_err());
    }

    #[test]
    fn clearing_removes_a_file_but_never_a_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let (dir, file) = (tmp.path().join("dir"), tmp.path().join("file"));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("kept.txt"), "k").unwrap();
        fs::write(&file, "x").unwrap();
        Occupant::Free.clear(&tmp.path().join("none")).unwrap();
        Occupant::Item.clear(&file).unwrap();
        let refused = Occupant::Folder.clear(&dir).unwrap_err();
        assert_eq!(refused.to_string(), FOLDER_IN_THE_WAY);
        assert!(!file.exists());
        assert_eq!(fs::read_to_string(dir.join("kept.txt")).unwrap(), "k");
    }
}
