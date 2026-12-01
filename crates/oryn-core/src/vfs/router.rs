use anyhow::{anyhow, Result};
use std::path::Path;

use crate::fs_safe::SafeRoot;
use crate::vfs::types::MAX_VFS_EXTRACT_BYTES;

use crate::vfs::providers::{local::LocalProvider, tar::TarProvider, zip::ZipProvider};
use crate::vfs::types::{FileItem, VirtualFileSystem};

pub struct VfsRouter {
    local: LocalProvider,
    zip: ZipProvider,
    tar: TarProvider,
}

impl VfsRouter {
    pub fn new() -> Self {
        Self {
            local: LocalProvider,
            zip: ZipProvider,
            tar: TarProvider,
        }
    }

    fn provider(&self, path: &str) -> &dyn VirtualFileSystem {
        match route_kind(path) {
            RouteKind::Zip => &self.zip,
            RouteKind::Tar => &self.tar,
            RouteKind::Local => &self.local,
        }
    }
}

impl VfsRouter {
    pub fn copy_dir_out(
        &self,
        src: &str,
        dst: &Path,
        overwrite: bool,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<u64> {
        let (Some(parent), Some(name)) = (dst.parent(), dst.file_name()) else {
            return Err(anyhow!("Invalid destination {}", dst.display()));
        };
        let root = SafeRoot::open(parent)?;
        let top = Path::new(name);
        if blocked_by_file(&root, top)? {
            return Ok(0);
        }
        root.create_dir_all(top)?;
        let mut copied = 0;
        self.provider(src)
            .walk_under(src, cancelled, &mut |rel, is_dir, reader| {
                if !rel.split('/').all(is_plain_name) {
                    return Err(anyhow!("Unsafe name inside the archive: {rel}"));
                }
                let rel = top.join(rel);
                if is_dir {
                    if !overwrite && blocked_by_file(&root, &rel)? {
                        return Ok(());
                    }
                    root.create_dir_all(&rel)?;
                    return Ok(());
                }
                if !overwrite
                    && (root.resolved_path(&rel)?.symlink_metadata().is_ok()
                        || rel
                            .parent()
                            .is_some_and(|dir| blocked_by_file(&root, dir).unwrap_or(true)))
                {
                    return Ok(());
                }
                root.write_file(&rel, &mut &mut *reader, MAX_VFS_EXTRACT_BYTES, None)?;
                copied += 1;
                Ok(())
            })?;
        Ok(copied)
    }
}

fn blocked_by_file(root: &SafeRoot, rel: &Path) -> Result<bool> {
    let mut at = std::path::PathBuf::new();
    for part in rel.components() {
        at.push(part);
        if let Ok(meta) = root.resolved_path(&at)?.symlink_metadata() {
            if !meta.is_dir() {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\'])
        && !(cfg!(windows) && name.contains(':'))
}

impl Default for VfsRouter {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RouteKind {
    Zip,
    Tar,
    Local,
}

pub(crate) fn route_kind(path: &str) -> RouteKind {
    let lower = path.to_lowercase().replace('\\', "/");
    if lower.contains(".zip/") || lower.ends_with(".zip") {
        RouteKind::Zip
    } else if is_tar_path(&lower) {
        RouteKind::Tar
    } else {
        RouteKind::Local
    }
}

fn is_tar_path(lower: &str) -> bool {
    let tar_exts = [
        ".tar/",
        ".tar.gz/",
        ".tar.bz2/",
        ".tar.xz/",
        ".tar.zst/",
        ".tgz/",
    ];
    let tar_ends = [".tar", ".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tgz"];
    tar_exts.iter().any(|ext| lower.contains(ext))
        || tar_ends.iter().any(|ext| lower.ends_with(ext))
}

pub fn is_virtual(path: &std::path::Path) -> bool {
    route_kind(&path.to_string_lossy()) != RouteKind::Local
        && path.symlink_metadata().is_err()
        && path.ancestors().skip(1).any(is_archive_file)
}

pub fn is_archive_file(path: &std::path::Path) -> bool {
    path.file_name()
        .is_some_and(|n| route_kind(&n.to_string_lossy()) != RouteKind::Local)
        && path.is_file()
}

impl VirtualFileSystem for VfsRouter {
    fn read_dir(&self, path: &str) -> Result<Vec<FileItem>> {
        self.provider(path).read_dir(path)
    }

    fn extract_to(&self, src_path: &str, dst: &std::path::Path) -> Result<()> {
        self.provider(src_path).extract_to(src_path, dst)
    }
}

#[cfg(test)]
mod tests {
    use super::{is_archive_file, is_virtual, route_kind, RouteKind, VfsRouter};

    fn read(path: &std::path::Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn folders_copy_out_of_a_zip_with_everything_inside() {
        use std::io::Write;
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("pack.zip");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        for (name, body) in [
            ("site/index.html", "home"),
            ("site/css/main.css", "body{}"),
            ("site/css/fonts/a.woff", "font"),
            ("other.txt", "no"),
        ] {
            w.start_file(name, opts).unwrap();
            w.write_all(body.as_bytes()).unwrap();
        }
        w.add_directory("site/empty/", opts).unwrap();
        w.finish().unwrap();

        let out = tmp.path().join("out");
        std::fs::create_dir(&out).unwrap();
        let src = format!("{}/site", zip_path.display());
        let n = VfsRouter::new()
            .copy_dir_out(&src, &out.join("site"), true, &|| false)
            .unwrap();

        assert_eq!(n, 3);
        assert_eq!(read(&out.join("site/index.html")), "home");
        assert_eq!(read(&out.join("site/css/main.css")), "body{}");
        assert_eq!(read(&out.join("site/css/fonts/a.woff")), "font");
        assert!(out.join("site/empty").is_dir());
        assert!(!out.join("site/other.txt").exists());
    }

    #[test]
    fn folders_copy_out_of_a_tar_and_keep_existing_files_when_asked() {
        let tmp = tempfile::tempdir().unwrap();
        let tar_path = tmp.path().join("pack.tar");
        let mut b = tar::Builder::new(std::fs::File::create(&tar_path).unwrap());
        for (name, body) in [("src/main.rs", "fn main(){}"), ("src/lib/mod.rs", "new")] {
            let mut h = tar::Header::new_gnu();
            h.set_size(body.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            b.append_data(&mut h, name, body.as_bytes()).unwrap();
        }
        b.into_inner().unwrap();

        let out = tmp.path().join("out");
        std::fs::create_dir_all(out.join("src/lib")).unwrap();
        std::fs::write(out.join("src/lib/mod.rs"), "mine").unwrap();
        let src = format!("{}/src", tar_path.display());
        let n = VfsRouter::new()
            .copy_dir_out(&src, &out.join("src"), false, &|| false)
            .unwrap();

        assert_eq!(n, 1);
        assert_eq!(read(&out.join("src/main.rs")), "fn main(){}");
        assert_eq!(read(&out.join("src/lib/mod.rs")), "mine");
    }

    #[test]
    fn a_cancelled_folder_copy_stops_and_keeps_what_it_copied() {
        let tmp = tempfile::tempdir().unwrap();
        let tar_path = tmp.path().join("many.tar");
        let mut b = tar::Builder::new(std::fs::File::create(&tar_path).unwrap());
        for i in 0..5 {
            let mut h = tar::Header::new_gnu();
            h.set_size(1);
            h.set_mode(0o644);
            h.set_cksum();
            b.append_data(&mut h, format!("box/{i}.txt"), &b"x"[..])
                .unwrap();
        }
        b.into_inner().unwrap();

        let out = tmp.path().join("out");
        std::fs::create_dir(&out).unwrap();
        let asked = std::cell::Cell::new(0);
        let n = VfsRouter::new()
            .copy_dir_out(
                &format!("{}/box", tar_path.display()),
                &out.join("box"),
                true,
                &|| {
                    asked.set(asked.get() + 1);
                    asked.get() > 2
                },
            )
            .unwrap();

        assert_eq!(n, 2);
        assert_eq!(std::fs::read_dir(out.join("box")).unwrap().count(), 2);
    }

    #[test]
    fn keep_existing_skips_a_folder_that_is_a_file_here_and_copies_the_rest() {
        use std::io::Write;
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("docs.zip");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        for (name, body) in [("docs/a/guide.txt", "g"), ("docs/z.txt", "z")] {
            w.start_file(name, opts).unwrap();
            w.write_all(body.as_bytes()).unwrap();
        }
        w.finish().unwrap();

        let out = tmp.path().join("out");
        std::fs::create_dir_all(out.join("docs")).unwrap();
        std::fs::write(out.join("docs/a"), "mine").unwrap();
        let n = VfsRouter::new()
            .copy_dir_out(
                &format!("{}/docs", zip_path.display()),
                &out.join("docs"),
                false,
                &|| false,
            )
            .unwrap();

        assert_eq!(n, 1);
        assert_eq!(read(&out.join("docs/a")), "mine");
        assert_eq!(read(&out.join("docs/z.txt")), "z");
    }

    #[test]
    fn unsafe_names_are_not_plain() {
        for bad in ["", ".", "..", "a/b", "a\\b"] {
            assert!(!super::is_plain_name(bad), "{bad}");
        }
        assert!(super::is_plain_name("report (2).txt"));
        assert_eq!(super::is_plain_name("C:"), !cfg!(windows));
    }

    #[test]
    fn an_archive_cannot_write_outside_the_destination() {
        use std::io::Write;
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("evil.zip");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        w.start_file("docs/ok.txt", opts).unwrap();
        w.write_all(b"ok").unwrap();
        w.start_file("docs/../../escaped.txt", opts).unwrap();
        w.write_all(b"bad").unwrap();
        w.finish().unwrap();

        let out = tmp.path().join("out");
        std::fs::create_dir(&out).unwrap();
        let result = VfsRouter::new().copy_dir_out(
            &format!("{}/docs", zip_path.display()),
            &out.join("docs"),
            true,
            &|| false,
        );

        assert!(result.is_err());
        assert!(!tmp.path().join("escaped.txt").exists());
        assert!(!out.join("escaped.txt").exists());
    }
    #[test]
    fn real_folders_with_archive_names_stay_local() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("photos.zip");
        std::fs::create_dir(&dir).unwrap();
        assert!(!is_virtual(&dir));
        assert!(!is_archive_file(&dir));
        let file = tmp.path().join("real.zip");
        std::fs::write(&file, b"x").unwrap();
        assert!(is_archive_file(&file));
        assert!(!is_virtual(&file));
        assert!(is_virtual(&file.join("inner")));
        assert!(!is_virtual(tmp.path()));
        let inside = dir.join("notes.txt");
        std::fs::write(&inside, b"x").unwrap();
        assert!(!is_archive_file(&inside));
        assert!(!is_virtual(&dir.join("missing.txt")));
    }

    #[test]
    fn plain_paths_are_local() {
        assert_eq!(route_kind("/Users/me/Documents"), RouteKind::Local);
        assert_eq!(route_kind("/tmp/file.json"), RouteKind::Local);
        assert_eq!(route_kind("C:\\Users\\me"), RouteKind::Local);
        assert_eq!(route_kind("C:\\me\\a.zip\\b.txt"), RouteKind::Zip);
        assert_eq!(route_kind("C:\\me\\a.tar.gz\\b"), RouteKind::Tar);
    }

    #[test]
    fn zip_paths_route_to_zip() {
        assert_eq!(route_kind("/tmp/archive.zip"), RouteKind::Zip);
        assert_eq!(route_kind("/tmp/Archive.ZIP"), RouteKind::Zip);
        assert_eq!(route_kind("/tmp/archive.zip/inner/dir"), RouteKind::Zip);
    }

    #[test]
    fn tar_paths_route_to_tar() {
        assert_eq!(route_kind("/tmp/a.tar"), RouteKind::Tar);
        assert_eq!(route_kind("/tmp/a.tar.gz"), RouteKind::Tar);
        assert_eq!(route_kind("/tmp/a.tgz/inner"), RouteKind::Tar);
        assert_eq!(route_kind("/tmp/a.tar.zst/x/y"), RouteKind::Tar);
    }

    #[test]
    fn lookalike_extensions_stay_local() {
        assert_eq!(route_kind("/tmp/file.zipx"), RouteKind::Local);
        assert_eq!(route_kind("/tmp/tarball.txt"), RouteKind::Local);
    }
}
