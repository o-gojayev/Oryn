use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::ui::rename::numbered_name;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pasted {
    Text(String),
    Image { png: Vec<u8> },
}

impl Pasted {
    fn name(&self) -> &'static str {
        match self {
            Pasted::Text(_) => "Pasted text.txt",
            Pasted::Image { .. } => "Pasted image.png",
        }
    }

    fn bytes(&self) -> &[u8] {
        match self {
            Pasted::Text(text) => text.as_bytes(),
            Pasted::Image { png } => png,
        }
    }
}

pub fn target(dir: &Path, pasted: &Pasted) -> PathBuf {
    let taken = |name: &str| dir.join(name).symlink_metadata().is_ok();
    let base = pasted.name();
    if taken(base) {
        dir.join(numbered_name(base, false, taken))
    } else {
        dir.join(base)
    }
}

pub fn write(dir: &Path, pasted: &Pasted) -> io::Result<PathBuf> {
    let path = target(dir, pasted);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    file.write_all(pasted.bytes())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Pasted {
        Pasted::Text(s.into())
    }

    fn image() -> Pasted {
        Pasted::Image { png: vec![1, 2, 3] }
    }

    fn name(path: &Path) -> String {
        path.file_name().unwrap().to_string_lossy().into_owned()
    }

    #[test]
    fn text_gets_the_plain_name_and_its_content() {
        let tmp = tempfile::tempdir().unwrap();
        let path = write(tmp.path(), &text("héllo\nworld")).unwrap();
        assert_eq!(name(&path), "Pasted text.txt");
        assert_eq!(std::fs::read_to_string(path).unwrap(), "héllo\nworld");
    }

    #[test]
    fn an_image_gets_the_png_name_and_its_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let path = write(tmp.path(), &image()).unwrap();
        assert_eq!(name(&path), "Pasted image.png");
        assert_eq!(std::fs::read(path).unwrap(), vec![1, 2, 3]);
    }

    #[test]
    fn a_taken_name_gets_the_next_free_number() {
        let tmp = tempfile::tempdir().unwrap();
        let names: Vec<String> = (0..3)
            .map(|_| name(&write(tmp.path(), &text("x")).unwrap()))
            .collect();
        assert_eq!(
            names,
            [
                "Pasted text.txt",
                "Pasted text (2).txt",
                "Pasted text (3).txt"
            ]
        );
    }

    #[test]
    fn a_taken_name_is_never_overwritten() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("Pasted text.txt"), "mine").unwrap();
        write(tmp.path(), &text("new")).unwrap();
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("Pasted text.txt")).unwrap(),
            "mine"
        );
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("Pasted text (2).txt")).unwrap(),
            "new"
        );
    }

    #[test]
    fn a_folder_with_the_name_counts_as_taken() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("Pasted image.png")).unwrap();
        assert_eq!(name(&target(tmp.path(), &image())), "Pasted image (2).png");
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(write(&tmp.path().join("gone"), &text("x")).is_err());
    }
}
