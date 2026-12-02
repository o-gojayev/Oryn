use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::ui::rename::{numbered_name, split_name};

const ERROR_PRIVILEGE_NOT_HELD: i32 = 1314;

pub const PRIVILEGE_MESSAGE: &str = "Windows only lets administrators or Developer Mode create links. Turn on Developer Mode in Settings, or run Oryn as administrator.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LinkState {
    #[default]
    None,
    Ok,
    Broken,
}

pub fn link_name(name: &str, is_dir: bool, exists: impl Fn(&str) -> bool) -> String {
    let (stem, ext) = if is_dir { (name, "") } else { split_name(name) };
    let first = format!("{stem} link{ext}");
    if !exists(&first) {
        return first;
    }
    numbered_name(&first, is_dir, exists)
}

pub fn make_link(target: &Path, link: &Path) -> Result<(), String> {
    symlink(target, link).map_err(|e| link_error(&e))
}

pub fn remove_link(link: &Path) -> io::Result<()> {
    fs::remove_file(link).or_else(|_| fs::remove_dir(link))
}

pub fn link_error(e: &io::Error) -> String {
    if e.raw_os_error() == Some(ERROR_PRIVILEGE_NOT_HELD) {
        PRIVILEGE_MESSAGE.into()
    } else {
        format!("Could not make the link: {e}.")
    }
}

pub fn link_target(path: &Path) -> Option<(PathBuf, bool)> {
    let raw = fs::read_link(path).ok()?;
    let full = match (raw.is_absolute(), path.parent()) {
        (false, Some(dir)) => lexical(&dir.join(raw)),
        _ => raw,
    };
    Some((full, fs::metadata(path).is_ok()))
}

pub fn link_state(path: &Path) -> LinkState {
    match link_target(path) {
        None => LinkState::None,
        Some((_, true)) => LinkState::Ok,
        Some((_, false)) => LinkState::Broken,
    }
}

fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(unix)]
fn symlink(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn symlink(target: &Path, link: &Path) -> io::Result<()> {
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn none(_: &str) -> bool {
        false
    }

    fn linkable(dir: &Path) -> bool {
        let probe = dir.join("probe-target");
        fs::write(&probe, "x").unwrap();
        let ok = make_link(&probe, &dir.join("probe-link")).is_ok();
        let _ = fs::remove_file(dir.join("probe-link"));
        ok
    }

    #[test]
    fn a_file_name_keeps_its_extension() {
        assert_eq!(link_name("a.txt", false, none), "a link.txt");
        assert_eq!(
            link_name("archive.tar.gz", false, none),
            "archive.tar link.gz"
        );
        assert_eq!(link_name("README", false, none), "README link");
        assert_eq!(link_name(".bashrc", false, none), ".bashrc link");
    }

    #[test]
    fn a_folder_name_takes_link_at_the_end() {
        assert_eq!(link_name("photos.2024", true, none), "photos.2024 link");
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let taken = ["a link.txt", "a link (2).txt"];
        let exists = |n: &str| taken.contains(&n);
        assert_eq!(link_name("a.txt", false, exists), "a link (3).txt");
        assert_eq!(link_name("d", true, |n| n == "d link"), "d link (2)");
    }

    #[test]
    fn a_privilege_error_is_explained_in_plain_words() {
        let denied = io::Error::from_raw_os_error(ERROR_PRIVILEGE_NOT_HELD);
        assert_eq!(link_error(&denied), PRIVILEGE_MESSAGE);
        let other = io::Error::new(io::ErrorKind::NotFound, "gone");
        assert_eq!(link_error(&other), "Could not make the link: gone.");
    }

    #[test]
    fn lexical_folds_dots_and_climbs_past_the_start() {
        assert_eq!(lexical(Path::new("a/b/../c/./d")), PathBuf::from("a/c/d"));
        assert_eq!(lexical(Path::new("../x")), PathBuf::from("../x"));
    }

    #[test]
    fn a_file_and_a_folder_link_point_at_their_originals() {
        let tmp = tempdir().unwrap();
        if !linkable(tmp.path()) {
            return;
        }
        let file = tmp.path().join("f.txt");
        let dir = tmp.path().join("d");
        fs::write(&file, "x").unwrap();
        fs::create_dir(&dir).unwrap();
        let (lf, ld) = (tmp.path().join("f link.txt"), tmp.path().join("d link"));
        make_link(&file, &lf).unwrap();
        make_link(&dir, &ld).unwrap();
        assert_eq!(link_target(&lf), Some((file.clone(), true)));
        assert_eq!(link_target(&ld), Some((dir.clone(), true)));
        assert_eq!(link_state(&lf), LinkState::Ok);
        assert_eq!(fs::read_to_string(&lf).unwrap(), "x");
        assert!(ld.is_dir());
        assert_eq!(link_target(&file), None);
        assert_eq!(link_state(&dir), LinkState::None);
        assert_eq!(link_state(&tmp.path().join("missing")), LinkState::None);
    }

    #[test]
    fn a_link_to_a_deleted_target_is_broken() {
        let tmp = tempdir().unwrap();
        if !linkable(tmp.path()) {
            return;
        }
        let file = tmp.path().join("f.txt");
        fs::write(&file, "x").unwrap();
        let link = tmp.path().join("l");
        make_link(&file, &link).unwrap();
        fs::remove_file(&file).unwrap();
        assert_eq!(link_target(&link), Some((file, false)));
        assert_eq!(link_state(&link), LinkState::Broken);
    }

    #[test]
    fn a_relative_target_is_read_from_the_folder_of_the_link() {
        let tmp = tempdir().unwrap();
        if !linkable(tmp.path()) {
            return;
        }
        let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        fs::write(a.join("f.txt"), "x").unwrap();
        let link = b.join("rel");
        make_link(Path::new("../a/f.txt"), &link).unwrap();
        assert_eq!(link_target(&link), Some((a.join("f.txt"), true)));
    }

    #[test]
    fn removing_a_link_keeps_the_target() {
        let tmp = tempdir().unwrap();
        if !linkable(tmp.path()) {
            return;
        }
        let dir = tmp.path().join("d");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("keep"), "x").unwrap();
        let file = tmp.path().join("f");
        fs::write(&file, "x").unwrap();
        let (ld, lf) = (tmp.path().join("ld"), tmp.path().join("lf"));
        make_link(&dir, &ld).unwrap();
        make_link(&file, &lf).unwrap();
        remove_link(&ld).unwrap();
        remove_link(&lf).unwrap();
        assert!(ld.symlink_metadata().is_err());
        assert!(lf.symlink_metadata().is_err());
        assert!(dir.join("keep").exists());
        assert!(file.exists());
    }
}
