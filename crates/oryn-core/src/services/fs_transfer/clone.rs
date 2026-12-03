use std::ffi::CString;
use std::fs;
use std::os::macos::fs::MetadataExt as _;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::engine::preserve_metadata;

pub(super) const LIMIT: usize = 10_000;

pub(super) struct Item {
    pub(super) src: PathBuf,
    pub(super) dst: PathBuf,
    pub(super) len: u64,
}

#[derive(Default)]
pub(super) struct Tree {
    pub(super) files: Vec<Item>,
    pub(super) links: Vec<Item>,
    pub(super) dirs: Vec<(PathBuf, fs::Metadata)>,
}

pub(super) fn plan(src: &Path, dst: &Path, root: &fs::Metadata, limit: usize) -> Option<Tree> {
    if root.st_flags() != 0 {
        return None;
    }
    let mut tree = Tree::default();
    let mut left = limit;
    walk(src, dst, root.dev(), &mut left, &mut tree)?;
    tree.dirs.push((dst.to_path_buf(), root.clone()));
    Some(tree)
}

fn walk(src: &Path, dst: &Path, dev: u64, left: &mut usize, tree: &mut Tree) -> Option<()> {
    for entry in fs::read_dir(src).ok()? {
        let entry = entry.ok()?;
        *left = left.checked_sub(1)?;
        let meta = entry.metadata().ok()?;
        let item = Item {
            src: entry.path(),
            dst: dst.join(entry.file_name()),
            len: meta.len(),
        };
        let kind = meta.file_type();
        if kind.is_symlink() {
            tree.links.push(item);
        } else if kind.is_file() {
            if meta.mode() & 0o7000 != 0 {
                return None;
            }
            tree.files.push(item);
        } else if kind.is_dir() {
            if meta.dev() != dev || meta.st_flags() != 0 {
                return None;
            }
            walk(&item.src, &item.dst, dev, left, tree)?;
            tree.dirs.push((item.dst, meta));
        } else {
            return None;
        }
    }
    Some(())
}

pub(super) fn folder(src: &Path, dst: &Path, tree: &Tree) -> bool {
    if !clonefile(src, dst) {
        return false;
    }
    for (path, meta) in &tree.dirs {
        preserve_metadata(meta, path);
    }
    true
}

pub(super) fn file(src: &Path, dst: &Path, meta: &fs::Metadata) -> bool {
    if !clonefile(src, dst) {
        return false;
    }
    if meta.mode() & 0o7000 != 0 {
        let _ = fs::set_permissions(dst, meta.permissions());
    }
    true
}

pub(super) fn clonefile(src: &Path, dst: &Path) -> bool {
    let (Ok(src), Ok(dst)) = (
        CString::new(src.as_os_str().as_bytes()),
        CString::new(dst.as_os_str().as_bytes()),
    ) else {
        return false;
    };
    unsafe { libc::clonefile(src.as_ptr(), dst.as_ptr(), 0) == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
    use std::process::Command;

    fn chflags(path: &Path, flag: &str) {
        let status = Command::new("chflags")
            .arg(flag)
            .arg(path)
            .status()
            .unwrap();
        assert!(status.success());
    }

    struct Unlocked(PathBuf);

    impl Drop for Unlocked {
        fn drop(&mut self) {
            let _ = Command::new("chflags").arg("nouchg").arg(&self.0).status();
        }
    }

    fn plan_of(src: &Path, dst: &Path, limit: usize) -> Option<Tree> {
        let root = fs::symlink_metadata(src).unwrap();
        plan(src, dst, &root, limit)
    }

    fn mtime(path: &Path) -> i64 {
        fs::symlink_metadata(path).unwrap().mtime()
    }

    fn mode(path: &Path) -> u32 {
        fs::symlink_metadata(path).unwrap().mode() & 0o7777
    }

    fn nested_source(tmp: &Path) -> PathBuf {
        let src = tmp.join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.txt"), b"alpha").unwrap();
        fs::write(src.join("sub/b.txt"), b"bb").unwrap();
        symlink("a.txt", src.join("link")).unwrap();
        fs::set_permissions(src.join("sub"), fs::Permissions::from_mode(0o750)).unwrap();
        fs::set_permissions(src.join("sub/b.txt"), fs::Permissions::from_mode(0o640)).unwrap();
        filetime::set_file_mtime(
            src.join("sub/b.txt"),
            filetime::FileTime::from_unix_time(1_500_000_000, 0),
        )
        .unwrap();
        filetime::set_file_mtime(
            src.join("a.txt"),
            filetime::FileTime::from_unix_time(1_600_000_000, 0),
        )
        .unwrap();
        filetime::set_file_mtime(
            src.join("sub"),
            filetime::FileTime::from_unix_time(1_400_000_000, 0),
        )
        .unwrap();
        filetime::set_file_mtime(&src, filetime::FileTime::from_unix_time(1_450_000_000, 0))
            .unwrap();
        src
    }

    #[test]
    fn a_folder_plan_lists_every_file_link_and_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let src = nested_source(tmp.path());
        let dst = tmp.path().join("dst");

        let tree = plan_of(&src, &dst, LIMIT).unwrap();

        assert_eq!(tree.files.len(), 2);
        assert_eq!(tree.links.len(), 1);
        assert_eq!(tree.dirs.len(), 2);
        assert_eq!(tree.dirs.last().unwrap().0, dst);
    }

    #[test]
    fn a_folder_at_the_limit_is_planned_and_one_item_more_is_not() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        fs::create_dir_all(&src).unwrap();
        for name in ["a", "b", "c"] {
            fs::write(src.join(name), name).unwrap();
        }
        let dst = tmp.path().join("dst");

        assert!(plan_of(&src, &dst, 3).is_some());
        assert!(plan_of(&src, &dst, 2).is_none());
    }

    #[test]
    fn a_folder_with_a_pipe_is_not_planned() {
        let tmp = tempfile::tempdir().unwrap();
        let src = nested_source(tmp.path());
        let status = Command::new("mkfifo")
            .arg(src.join("sub/pipe"))
            .status()
            .unwrap();
        assert!(status.success());

        assert!(plan_of(&src, &tmp.path().join("dst"), LIMIT).is_none());
    }

    #[test]
    fn a_folder_with_a_setuid_file_is_not_planned() {
        let tmp = tempfile::tempdir().unwrap();
        let src = nested_source(tmp.path());
        fs::set_permissions(src.join("sub/b.txt"), fs::Permissions::from_mode(0o4755)).unwrap();

        assert!(plan_of(&src, &tmp.path().join("dst"), LIMIT).is_none());
    }

    #[test]
    fn a_subfolder_on_another_disk_is_not_planned() {
        let tmp = tempfile::tempdir().unwrap();
        let src = nested_source(tmp.path());
        let root = fs::symlink_metadata(&src).unwrap();
        let mut left = LIMIT;
        let mut tree = Tree::default();

        let other_disk = root.dev() + 1;
        let walked = walk(
            &src,
            &tmp.path().join("dst"),
            other_disk,
            &mut left,
            &mut tree,
        );

        assert!(walked.is_none());
    }

    #[test]
    fn a_locked_folder_is_not_planned() {
        let tmp = tempfile::tempdir().unwrap();
        let src = nested_source(tmp.path());
        chflags(&src.join("sub"), "uchg");
        let _unlock = Unlocked(src.join("sub"));

        assert!(plan_of(&src.join("sub"), &tmp.path().join("dst"), LIMIT).is_none());
        assert!(plan_of(&src, &tmp.path().join("dst"), LIMIT).is_none());
    }

    #[test]
    fn a_planned_folder_is_cloned_with_its_times_modes_and_links() {
        let tmp = tempfile::tempdir().unwrap();
        let src = nested_source(tmp.path());
        let dst = tmp.path().join("dst");
        let tree = plan_of(&src, &dst, LIMIT).unwrap();

        assert!(folder(&src, &dst, &tree));

        assert_eq!(fs::read(dst.join("a.txt")).unwrap(), b"alpha");
        assert_eq!(fs::read(dst.join("sub/b.txt")).unwrap(), b"bb");
        assert_eq!(fs::read_link(dst.join("link")).unwrap(), Path::new("a.txt"));
        assert_eq!(mtime(&dst), mtime(&src));
        assert_eq!(mtime(&dst.join("sub")), mtime(&src.join("sub")));
        assert_eq!(mtime(&dst.join("a.txt")), mtime(&src.join("a.txt")));
        assert_eq!(mtime(&dst.join("sub/b.txt")), mtime(&src.join("sub/b.txt")));
        assert_eq!(mode(&dst.join("sub")), 0o750);
        assert_eq!(mode(&dst.join("sub/b.txt")), 0o640);
    }

    #[test]
    fn a_folder_clone_onto_an_existing_name_fails_and_changes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let src = nested_source(tmp.path());
        let dst = tmp.path().join("dst");
        fs::create_dir_all(&dst).unwrap();
        fs::write(dst.join("keep.txt"), b"keep").unwrap();
        let tree = plan_of(&src, &dst, LIMIT).unwrap();

        assert!(!folder(&src, &dst, &tree));

        assert_eq!(fs::read(dst.join("keep.txt")).unwrap(), b"keep");
        assert!(!dst.join("a.txt").exists());
    }

    #[test]
    fn a_folder_clone_into_a_missing_parent_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let src = nested_source(tmp.path());
        let dst = tmp.path().join("missing").join("dst");
        let tree = plan_of(&src, &dst, LIMIT).unwrap();

        assert!(!folder(&src, &dst, &tree));
        assert!(!dst.exists());
    }

    #[test]
    fn a_file_clone_keeps_its_setuid_bit_and_modified_time() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("tool");
        let dst = tmp.path().join("tool copy");
        fs::write(&src, b"run").unwrap();
        fs::set_permissions(&src, fs::Permissions::from_mode(0o4755)).unwrap();
        filetime::set_file_mtime(&src, filetime::FileTime::from_unix_time(1_550_000_000, 0))
            .unwrap();
        let meta = fs::symlink_metadata(&src).unwrap();

        assert!(file(&src, &dst, &meta));

        assert_eq!(fs::read(&dst).unwrap(), b"run");
        assert_eq!(mode(&dst), 0o4755);
        assert_eq!(mtime(&dst), 1_550_000_000);
    }

    #[test]
    fn a_name_that_no_disk_can_hold_is_not_cloned() {
        assert!(!clonefile(Path::new("a\0b"), Path::new("copy")));
    }

    #[test]
    fn a_file_clone_onto_an_existing_name_fails_and_keeps_it() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("a.txt");
        let dst = tmp.path().join("taken.txt");
        fs::write(&src, b"new").unwrap();
        fs::write(&dst, b"old").unwrap();
        let meta = fs::symlink_metadata(&src).unwrap();

        assert!(!file(&src, &dst, &meta));
        assert_eq!(fs::read(&dst).unwrap(), b"old");
    }
}
