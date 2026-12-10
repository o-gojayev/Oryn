use anyhow::{anyhow, Result};
use std::path::Path;

use crate::fs_safe::SafeRoot;
use crate::vfs::types::{ArchiveEntry, MAX_VFS_EXTRACT_BYTES};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;

use crate::services::archive_format::{kind_of, ArchiveKind};
use crate::services::remote::mount;
use crate::vfs::providers::{
    local::LocalProvider, remote::RemoteProvider, sevenz::SevenZProvider, tar::TarProvider,
    zip::ZipProvider,
};
use crate::vfs::types::{FileItem, VirtualFileSystem};

pub struct VfsRouter {
    local: LocalProvider,
    zip: ZipProvider,
    tar: TarProvider,
    sevenz: SevenZProvider,
    remote: RemoteProvider,
}

impl VfsRouter {
    pub fn new() -> Self {
        Self {
            local: LocalProvider,
            zip: ZipProvider,
            tar: TarProvider,
            sevenz: SevenZProvider,
            remote: RemoteProvider,
        }
    }

    fn provider(&self, path: &str) -> &dyn VirtualFileSystem {
        match route_kind(path) {
            RouteKind::Zip => &self.zip,
            RouteKind::Tar => &self.tar,
            RouteKind::SevenZ => &self.sevenz,
            RouteKind::Remote => &self.remote,
            RouteKind::Local => &self.local,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CopiedOut {
    pub copied: u64,
    pub kept: u64,
}

pub trait SameEntry {
    fn same(&self, a: &Path, b: &Path) -> bool;
}

pub struct DiskIdentity;

impl SameEntry for DiskIdentity {
    fn same(&self, a: &Path, b: &Path) -> bool {
        same_file::is_same_file(a, b).unwrap_or(false)
    }
}

struct Landed<'a> {
    identity: &'a dyn SameEntry,
    names: HashMap<String, String>,
}

impl<'a> Landed<'a> {
    fn new(identity: &'a dyn SameEntry) -> Self {
        Self {
            identity,
            names: HashMap::new(),
        }
    }

    fn note(&mut self, name: &str) {
        self.names
            .entry(name.to_lowercase())
            .or_insert_with(|| name.to_string());
    }

    fn clash(&self, root: &SafeRoot, top: &Path, name: &str) -> Result<Option<String>> {
        let Some(other) = self.names.get(&name.to_lowercase()) else {
            return Ok(None);
        };
        if other == name {
            return Ok(None);
        }
        let first = root.resolved_path(&top.join(other))?;
        let next = root.resolved_path(&top.join(name))?;
        Ok(self.identity.same(&first, &next).then(|| other.clone()))
    }
}

struct OutCopy<'a> {
    root: SafeRoot,
    top: &'a Path,
    overwrite: bool,
    landed: Landed<'a>,
    written: HashSet<String>,
    kept: HashSet<String>,
    count: CopiedOut,
}

impl OutCopy<'_> {
    fn visit(&mut self, name: &str, entry: ArchiveEntry<'_>) -> Result<()> {
        if !name.split('/').all(is_plain_name) {
            return Err(anyhow!("Unsafe name inside the archive: {name}"));
        }
        let rel = self.top.join(name);
        let mut linked;
        let reader: &mut dyn Read = match entry {
            ArchiveEntry::Dir => return self.folder(&rel),
            ArchiveEntry::File(reader) => reader,
            ArchiveEntry::Link(target) => {
                return self.place(name, &rel, |root, rel| root.write_link(rel, &target));
            }
            ArchiveEntry::HardLink(Some(target)) if self.written.contains(&target) => {
                linked = File::open(self.root.resolved_path(&self.top.join(&target))?)?;
                &mut linked
            }
            ArchiveEntry::HardLink(Some(target)) if self.kept.contains(&target) => {
                self.keep(name);
                return Ok(());
            }
            ArchiveEntry::HardLink(_) => {
                return Err(anyhow!(
                    "{name} is a hard link to a file outside this folder"
                ));
            }
        };
        self.place(name, &rel, |root, rel| {
            root.write_file(rel, &mut &mut *reader, MAX_VFS_EXTRACT_BYTES, None)
                .map(drop)
        })
    }

    fn folder(&self, rel: &Path) -> Result<()> {
        if self.overwrite || !blocked_by_file(&self.root, rel)? {
            self.root.create_dir_all(rel)?;
        }
        Ok(())
    }

    fn place(
        &mut self,
        name: &str,
        rel: &Path,
        write: impl FnOnce(&SafeRoot, &Path) -> Result<()>,
    ) -> Result<()> {
        if let Some(other) = self.landed.clash(&self.root, self.top, name)? {
            return Err(anyhow!(
                "{name} and {other} would be the same file here, because this disk ignores case"
            ));
        }
        if !self.overwrite && self.occupied(rel)? {
            self.keep(name);
            return Ok(());
        }
        write(&self.root, rel)?;
        self.written.insert(name.to_string());
        self.landed.note(name);
        self.count.copied += 1;
        Ok(())
    }

    fn occupied(&self, rel: &Path) -> Result<bool> {
        Ok(self.root.resolved_path(rel)?.symlink_metadata().is_ok()
            || rel
                .parent()
                .is_some_and(|dir| blocked_by_file(&self.root, dir).unwrap_or(true)))
    }

    fn keep(&mut self, name: &str) {
        self.kept.insert(name.to_string());
        self.count.kept += 1;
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
        self.copy_dir_out_counted(src, dst, overwrite, cancelled)
            .map(|count| count.copied)
    }

    pub fn copy_dir_out_counted(
        &self,
        src: &str,
        dst: &Path,
        overwrite: bool,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<CopiedOut> {
        self.copy_dir_out_as(src, dst, overwrite, cancelled, &DiskIdentity)
    }

    fn copy_dir_out_as(
        &self,
        src: &str,
        dst: &Path,
        overwrite: bool,
        cancelled: &dyn Fn() -> bool,
        identity: &dyn SameEntry,
    ) -> Result<CopiedOut> {
        let (Some(parent), Some(name)) = (dst.parent(), dst.file_name()) else {
            return Err(anyhow!("Invalid destination {}", dst.display()));
        };
        let root = SafeRoot::open(parent)?;
        let top = Path::new(name);
        if blocked_by_file(&root, top)? {
            if overwrite {
                return Err(anyhow!("A file named {} is already there", top.display()));
            }
            return Ok(CopiedOut { copied: 0, kept: 1 });
        }
        root.create_dir_all(top)?;
        let mut copy = OutCopy {
            root,
            top,
            overwrite,
            landed: Landed::new(identity),
            written: HashSet::new(),
            kept: HashSet::new(),
            count: CopiedOut::default(),
        };
        self.provider(src)
            .walk_under(src, cancelled, &mut |name, entry| copy.visit(name, entry))?;
        Ok(copy.count)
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

pub(crate) fn is_plain_name(name: &str) -> bool {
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
    SevenZ,
    Remote,
    Local,
}

pub(crate) fn route_kind(path: &str) -> RouteKind {
    if mount::parse(Path::new(path)).is_some() {
        return RouteKind::Remote;
    }
    split_archive(path)
        .and_then(|(host, _)| archive_kind(host))
        .unwrap_or(RouteKind::Local)
}

fn archive_kind(name: &str) -> Option<RouteKind> {
    kind_of(name).map(|kind| match kind {
        ArchiveKind::Zip => RouteKind::Zip,
        ArchiveKind::Tar(_) => RouteKind::Tar,
        ArchiveKind::SevenZ => RouteKind::SevenZ,
    })
}

pub(crate) fn split_archive(path: &str) -> Option<(&str, String)> {
    let mut name_at = 0;
    for (at, c) in path.char_indices().chain([(path.len(), '/')]) {
        if c != '/' && c != '\\' {
            continue;
        }
        let host = &path[..at];
        let name = &host[name_at..];
        name_at = at + 1;
        if archive_kind(name).is_some() && Path::new(host).is_file() {
            let inner = path.get(at + 1..).unwrap_or("");
            return Some((host, inner.replace('\\', "/")));
        }
    }
    None
}

pub fn is_virtual(path: &std::path::Path) -> bool {
    mount::parse(path).is_some()
        || split_archive(&path.to_string_lossy()).is_some_and(|(_, inner)| !inner.is_empty())
}

pub fn is_archive_file(path: &std::path::Path) -> bool {
    path.file_name()
        .is_some_and(|n| archive_kind(&n.to_string_lossy()).is_some())
        && path.is_file()
}

impl VirtualFileSystem for VfsRouter {
    fn read_dir(&self, path: &str) -> Result<Vec<FileItem>> {
        self.provider(path).read_dir(path)
    }

    fn extract_to(&self, src_path: &str, dst: &std::path::Path) -> Result<()> {
        self.provider(src_path).extract_to(src_path, dst)
    }

    fn extract_to_with(
        &self,
        src_path: &str,
        dst: &std::path::Path,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<()> {
        self.provider(src_path)
            .extract_to_with(src_path, dst, cancelled)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        is_archive_file, is_virtual, route_kind, CopiedOut, DiskIdentity, RouteKind, SameEntry,
        VfsRouter,
    };
    use crate::vfs::providers::remote::CLOSED;
    use crate::vfs::types::VirtualFileSystem;
    use std::path::Path;

    fn read(path: &std::path::Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    struct IgnoresCase;

    impl SameEntry for IgnoresCase {
        fn same(&self, a: &Path, b: &Path) -> bool {
            a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
        }
    }

    fn zip_of(path: &Path, files: &[(&str, &str)]) {
        use std::io::Write;
        let mut w = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        for (name, body) in files {
            w.start_file(*name, opts).unwrap();
            w.write_all(body.as_bytes()).unwrap();
        }
        w.finish().unwrap();
    }

    #[test]
    fn names_that_differ_only_in_case_stop_the_copy_on_a_disk_that_ignores_case() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("pack.zip");
        zip_of(
            &zip_path,
            &[
                ("box/a.txt", "small"),
                ("box/A.txt", "CAPITAL"),
                ("box/b.txt", "bee"),
            ],
        );
        let out = tmp.path().join("box");
        let err = VfsRouter::new()
            .copy_dir_out_as(
                &format!("{}/box", zip_path.display()),
                &out,
                true,
                &|| false,
                &IgnoresCase,
            )
            .unwrap_err()
            .to_string();
        assert!(err.contains("A.txt and a.txt"), "{err}");
        assert_eq!(read(&out.join("a.txt")), "small");
    }

    #[test]
    fn names_that_differ_only_in_case_land_as_the_disk_allows() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("probe"), "").unwrap();
        let ignores_case = tmp.path().join("PROBE").exists();
        let zip_path = tmp.path().join("pack.zip");
        zip_of(
            &zip_path,
            &[("box/a.txt", "small"), ("box/A.txt", "CAPITAL")],
        );
        let out = tmp.path().join("box");
        let result = VfsRouter::new().copy_dir_out_counted(
            &format!("{}/box", zip_path.display()),
            &out,
            true,
            &|| false,
        );
        assert_eq!(read(&out.join("a.txt")), "small");
        if ignores_case {
            let err = result.unwrap_err().to_string();
            assert!(err.contains("A.txt and a.txt"), "{err}");
        } else {
            assert_eq!(result.unwrap(), CopiedOut { copied: 2, kept: 0 });
            assert_eq!(read(&out.join("A.txt")), "CAPITAL");
        }
    }

    #[test]
    fn the_disk_tells_whether_two_paths_are_one_file() {
        let tmp = tempfile::tempdir().unwrap();
        let one = tmp.path().join("one");
        std::fs::write(&one, "1").unwrap();
        std::fs::write(tmp.path().join("two"), "2").unwrap();
        assert!(DiskIdentity.same(&one, &one));
        assert!(!DiskIdentity.same(&one, &tmp.path().join("two")));
        assert!(!DiskIdentity.same(&one, &tmp.path().join("missing")));
    }

    #[test]
    fn a_kept_copy_counts_what_stayed_as_it_was() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("pack.zip");
        zip_of(&zip_path, &[("box/a.txt", "new"), ("box/b.txt", "bee")]);
        let out = tmp.path().join("box");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("a.txt"), "mine").unwrap();
        let count = VfsRouter::new()
            .copy_dir_out_counted(&format!("{}/box", zip_path.display()), &out, false, &|| {
                false
            })
            .unwrap();
        assert_eq!(count, CopiedOut { copied: 1, kept: 1 });
        assert_eq!(read(&out.join("a.txt")), "mine");

        let blocked = tmp.path().join("file");
        std::fs::write(&blocked, "a file").unwrap();
        let count = VfsRouter::new()
            .copy_dir_out_counted(
                &format!("{}/box", zip_path.display()),
                &blocked,
                false,
                &|| false,
            )
            .unwrap();
        assert_eq!(count, CopiedOut { copied: 0, kept: 1 });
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
        let n = VfsRouter::new()
            .copy_dir_out(
                &format!("{}/box", tar_path.display()),
                &out.join("box"),
                true,
                &|| out.join("box/1.txt").exists(),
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

    fn tar_with(
        entries: &[(&str, tar::EntryType, &str, Option<&str>)],
    ) -> (tempfile::TempDir, String) {
        let tmp = tempfile::tempdir().unwrap();
        let tar_path = tmp.path().join("t.tar");
        let mut b = tar::Builder::new(std::fs::File::create(&tar_path).unwrap());
        for (name, kind, body, link) in entries {
            let mut h = tar::Header::new_old();
            h.set_entry_type(*kind);
            h.set_size(body.len() as u64);
            h.set_mode(0o644);
            if let Some(link) = link {
                h.set_link_name(link).unwrap();
            }
            h.set_path(name).unwrap();
            h.set_cksum();
            b.append(&h, body.as_bytes()).unwrap();
        }
        b.into_inner().unwrap();
        let src = format!("{}/docs", tar_path.display());
        (tmp, src)
    }

    #[test]
    fn old_tar_folders_with_a_slash_stay_folders() {
        let (tmp, src) = tar_with(&[("docs/empty/", tar::EntryType::Regular, "", None)]);
        let out = tmp.path().join("docs");
        VfsRouter::new()
            .copy_dir_out(&src, &out, true, &|| false)
            .unwrap();
        assert!(out.join("empty").is_dir());
    }

    #[test]
    fn hard_links_copy_the_linked_file() {
        let (tmp, src) = tar_with(&[
            ("docs/a.txt", tar::EntryType::Regular, "same", None),
            ("docs/b.txt", tar::EntryType::Link, "", Some("docs/a.txt")),
        ]);
        let out = tmp.path().join("docs");
        let n = VfsRouter::new()
            .copy_dir_out(&src, &out, true, &|| false)
            .unwrap();
        assert_eq!(n, 2);
        assert_eq!(read(&out.join("b.txt")), "same");
    }

    #[test]
    fn a_hard_link_out_of_the_folder_is_an_error() {
        let (tmp, src) = tar_with(&[
            ("other.txt", tar::EntryType::Regular, "x", None),
            ("docs/b.txt", tar::EntryType::Link, "", Some("other.txt")),
        ]);
        let err = VfsRouter::new()
            .copy_dir_out(&src, &tmp.path().join("docs"), true, &|| false)
            .unwrap_err();
        assert!(err.to_string().contains("hard link"), "{err}");
    }

    #[test]
    fn replace_reports_a_file_where_the_folder_goes() {
        let (tmp, src) = tar_with(&[("docs/a.txt", tar::EntryType::Regular, "a", None)]);
        let out = tmp.path().join("docs");
        std::fs::write(&out, "file").unwrap();
        let router = VfsRouter::new();
        assert!(router.copy_dir_out(&src, &out, true, &|| false).is_err());
        assert_eq!(
            router.copy_dir_out(&src, &out, false, &|| false).unwrap(),
            0
        );
        assert_eq!(read(&out), "file");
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

    fn archives_in(dir: &Path, names: &[&str]) -> String {
        for name in names {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        dir.to_string_lossy().into_owned()
    }

    #[test]
    fn plain_paths_are_local() {
        assert_eq!(route_kind("/Users/me/Documents"), RouteKind::Local);
        assert_eq!(route_kind("/tmp/file.json"), RouteKind::Local);
        assert_eq!(route_kind("C:\\Users\\me"), RouteKind::Local);
    }

    #[test]
    fn zip_paths_route_to_zip() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = archives_in(tmp.path(), &["archive.zip", "Archive.ZIP"]);
        assert_eq!(route_kind(&format!("{dir}/archive.zip")), RouteKind::Zip);
        assert_eq!(route_kind(&format!("{dir}/Archive.ZIP")), RouteKind::Zip);
        assert_eq!(
            route_kind(&format!("{dir}/archive.zip/inner/dir")),
            RouteKind::Zip
        );
        assert_eq!(
            route_kind(&format!("{dir}/archive.zip\\b.txt")),
            RouteKind::Zip
        );
    }

    #[test]
    fn tar_paths_route_to_tar() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = archives_in(tmp.path(), &["a.tar", "a.tar.gz", "a.tgz", "a.tar.zst"]);
        assert_eq!(route_kind(&format!("{dir}/a.tar")), RouteKind::Tar);
        assert_eq!(route_kind(&format!("{dir}/a.tar.gz")), RouteKind::Tar);
        assert_eq!(route_kind(&format!("{dir}/a.tgz/inner")), RouteKind::Tar);
        assert_eq!(route_kind(&format!("{dir}/a.tar.zst/x/y")), RouteKind::Tar);
    }

    #[test]
    fn seven_z_paths_route_to_seven_z() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = archives_in(tmp.path(), &["a.7z"]);
        assert_eq!(route_kind(&format!("{dir}/a.7z")), RouteKind::SevenZ);
        assert_eq!(route_kind(&format!("{dir}/a.7z/inner")), RouteKind::SevenZ);
    }

    #[test]
    fn lookalike_extensions_and_missing_archives_stay_local() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = archives_in(tmp.path(), &["file.zipx", "tarball.txt"]);
        assert_eq!(route_kind(&format!("{dir}/file.zipx")), RouteKind::Local);
        assert_eq!(route_kind(&format!("{dir}/tarball.txt")), RouteKind::Local);
        assert_eq!(
            route_kind(&format!("{dir}/gone.zip/inner")),
            RouteKind::Local
        );
    }

    #[test]
    fn a_folder_with_a_dotted_capital_i_above_an_archive_splits_at_the_archive() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("\u{130}stanbul");
        std::fs::create_dir(&folder).unwrap();
        let dir = archives_in(&folder, &["trip.zip"]);
        let inner = format!("{dir}/trip.zip/day 1/photo.jpg");
        let (host, rest) = super::split_archive(&inner).unwrap();
        assert_eq!(host, format!("{dir}/trip.zip"));
        assert_eq!(rest, "day 1/photo.jpg");
    }

    #[test]
    fn a_real_folder_with_an_archive_name_is_not_split() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("photos.zip/inner.tar")).unwrap();
        let dir = archives_in(&tmp.path().join("photos.zip/inner.tar"), &["deep.zip"]);
        let path = format!("{dir}/deep.zip/a.txt");
        let (host, rest) = super::split_archive(&path).unwrap();
        assert_eq!(host, format!("{dir}/deep.zip"));
        assert_eq!(rest, "a.txt");
        assert_eq!(super::split_archive(&format!("{dir}/x.txt")), None);
    }

    #[test]
    fn server_folders_route_to_remote_even_with_archive_names() {
        assert_eq!(route_kind("sftp:/abc/x.zip/"), RouteKind::Remote);
        assert_eq!(route_kind("sftp:/abc/a.tar.gz/inner"), RouteKind::Remote);
        assert_eq!(route_kind("sftp:/abc/docs"), RouteKind::Remote);
        assert_eq!(route_kind("sftp:/"), RouteKind::Local);
        assert!(is_virtual(Path::new("sftp:/abc/docs")));
        assert!(is_virtual(Path::new("sftp:/abc/")));
        assert!(!is_archive_file(Path::new("sftp:/abc/x.zip")));
    }

    #[test]
    fn an_unmounted_server_reports_that_the_connection_closed() {
        let err = VfsRouter::new()
            .read_dir("sftp:/never-mounted/")
            .unwrap_err();
        assert_eq!(err.to_string(), CLOSED);
    }

    #[test]
    fn a_server_file_needs_a_named_destination() {
        let err = VfsRouter::new()
            .extract_to_with("sftp:/never-mounted/a.txt", Path::new("/"), &|| false)
            .unwrap_err();
        assert_eq!(err.to_string(), "Invalid destination /");
    }
}
