use anyhow::{anyhow, Result};
use std::fs::File;
use std::io::Read;
use tar::Archive;

use crate::services::archive_format::{kind_of, tar_stream, ArchiveKind};
use crate::services::fs_archive::{each_tar_entry, Cancelled, Exact, Guard, Metered};
use crate::vfs::providers::listing::Listing;
use crate::vfs::split_archive;
use crate::vfs::types::{ArchiveEntry, FileItem, VirtualFileSystem};

pub struct TarProvider;

fn each(
    host_path: &str,
    cancelled: &dyn Fn() -> bool,
    mut visit: impl FnMut(&mut tar::Entry<'_, Metered<'_, '_, Box<dyn Read>>>) -> Result<bool>,
) -> Result<()> {
    let Some(ArchiveKind::Tar(codec)) = kind_of(host_path) else {
        return Err(anyhow!("Not a tar path"));
    };
    let file = File::open(host_path)?;
    let guard = Guard::new(file.metadata()?.len(), cancelled);
    let mut archive = Archive::new(guard.stream(tar_stream(codec, file)?));
    let walked = each_tar_entry(&mut archive, &guard, &mut visit);
    match walked.map_err(|error| guard.check().err().unwrap_or(error)) {
        Err(error) if error.is::<Cancelled>() => Ok(()),
        done => done,
    }
}

impl VirtualFileSystem for TarProvider {
    fn read_dir(&self, path: &str) -> Result<Vec<FileItem>> {
        let (host_path, inner_path) =
            split_archive(path).ok_or_else(|| anyhow!("Not a tar path"))?;
        let mut listing = Listing::under(&inner_path);
        each(host_path, &|| false, |entry| {
            let name = entry.path()?.to_string_lossy().to_string();
            let header = entry.header();
            listing.add(&name, header.entry_type().is_dir(), header.size()?, || {
                header
                    .mtime()
                    .ok()
                    .and_then(|secs| chrono::DateTime::from_timestamp(secs as i64, 0))
                    .map(|d| d.to_rfc3339())
                    .unwrap_or_default()
            });
            Ok(false)
        })?;
        Ok(listing.finish())
    }

    fn extract_to(&self, src_path: &str, dst: &std::path::Path) -> Result<()> {
        self.extract_to_with(src_path, dst, &|| false)
    }

    fn extract_to_with(
        &self,
        src_path: &str,
        dst: &std::path::Path,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<()> {
        let (host_path, inner_path) =
            split_archive(src_path).ok_or_else(|| anyhow!("Not a tar path"))?;
        let inner_path = inner_path.trim_matches('/').to_string();
        let (Some(parent), Some(name)) = (dst.parent(), dst.file_name()) else {
            return Err(anyhow!("Invalid destination file name"));
        };
        let mut found = false;
        each(host_path, cancelled, |entry| {
            if entry.path()?.to_string_lossy() != inner_path {
                return Ok(false);
            }
            std::fs::create_dir_all(parent)?;
            let root = crate::fs_safe::SafeRoot::open(parent)?;
            let size = entry.size();
            root.write_file(
                std::path::Path::new(name),
                &mut Exact::new(entry, size),
                crate::vfs::types::MAX_VFS_EXTRACT_BYTES,
                None,
            )?;
            found = true;
            Ok(true)
        })?;
        match found {
            true => Ok(()),
            false if cancelled() => Err(anyhow!(Cancelled)),
            false => Err(anyhow!("File not found in tar archive")),
        }
    }

    fn walk_under(
        &self,
        src_path: &str,
        cancelled: &dyn Fn() -> bool,
        visit: &mut dyn FnMut(&str, ArchiveEntry<'_>) -> Result<()>,
    ) -> Result<()> {
        let (host_path, inner_path) =
            split_archive(src_path).ok_or_else(|| anyhow!("Not a tar path"))?;
        let prefix = format!("{}/", inner_path.trim_matches('/'));
        each(host_path, cancelled, |entry| {
            let name = entry.path()?.to_string_lossy().replace('\\', "/");
            let Some(rel) = name.strip_prefix(&prefix) else {
                return Ok(false);
            };
            let slash_dir = rel.ends_with('/');
            let rel = rel.trim_end_matches('/').to_string();
            if rel.is_empty() {
                return Ok(false);
            }
            let kind = entry.header().entry_type();
            if kind.is_dir() || slash_dir {
                visit(&rel, ArchiveEntry::Dir)?;
            } else if kind.is_hard_link() {
                let target = entry
                    .link_name()?
                    .map(|t| t.to_string_lossy().replace('\\', "/"))
                    .and_then(|t| t.strip_prefix(&prefix).map(str::to_string));
                visit(&rel, ArchiveEntry::HardLink(target))?;
            } else if kind.is_file() {
                visit(&rel, ArchiveEntry::File(entry))?;
            }
            Ok(false)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::types::VirtualFileSystem;

    fn make_targz(dir: &std::path::Path) -> std::path::PathBuf {
        let tar_path = dir.join("demo.tar.gz");
        let file = File::create(&tar_path).unwrap();
        let enc = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut builder = tar::Builder::new(enc);

        let mut header = tar::Header::new_gnu();
        header.set_size(5);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, "readme.txt", &b"hello"[..])
            .unwrap();

        let mut header2 = tar::Header::new_gnu();
        header2.set_size(3);
        header2.set_mode(0o644);
        header2.set_cksum();
        builder
            .append_data(&mut header2, "docs/a.md", &b"abc"[..])
            .unwrap();

        builder.into_inner().unwrap().finish().unwrap();
        tar_path
    }

    #[test]
    fn tar_entries_carry_their_dates() {
        let tmp = tempfile::tempdir().unwrap();
        let tar_path = tmp.path().join("dated.tar");
        let mut builder = tar::Builder::new(File::create(&tar_path).unwrap());
        for (name, kind, body) in [
            ("docs/", tar::EntryType::Directory, &b""[..]),
            ("docs/a.txt", tar::EntryType::Regular, &b"a"[..]),
            ("top.txt", tar::EntryType::Regular, &b"t"[..]),
        ] {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(kind);
            header.set_size(body.len() as u64);
            header.set_mode(0o755);
            header.set_mtime(1_700_000_000);
            header.set_cksum();
            builder.append_data(&mut header, name, body).unwrap();
        }
        builder.into_inner().unwrap();

        let items = TarProvider.read_dir(tar_path.to_str().unwrap()).unwrap();
        let names: Vec<&str> = items.iter().map(|i| i.base.as_str()).collect();
        assert_eq!(names, vec!["docs", "top.txt"]);
        for item in &items {
            let d = chrono::DateTime::parse_from_rfc3339(&item.mtime)
                .unwrap_or_else(|_| panic!("{} has date {:?}", item.base, item.mtime));
            assert_eq!(d.timestamp(), 1_700_000_000);
        }
    }

    #[test]
    fn lists_targz_root() {
        let tmp = tempfile::tempdir().unwrap();
        let tar_path = make_targz(tmp.path());
        let items = TarProvider.read_dir(tar_path.to_str().unwrap()).unwrap();
        let names: Vec<&str> = items.iter().map(|i| i.base.as_str()).collect();
        assert_eq!(names, vec!["docs", "readme.txt"]);
        assert!(items[0].is_dir);
        assert_eq!(items[1].size, Some(5));
    }

    #[test]
    fn lists_targz_subdir() {
        let tmp = tempfile::tempdir().unwrap();
        let tar_path = make_targz(tmp.path());
        let inner = format!("{}/docs", tar_path.to_str().unwrap());
        let items = TarProvider.read_dir(&inner).unwrap();
        let names: Vec<&str> = items.iter().map(|i| i.base.as_str()).collect();
        assert_eq!(names, vec!["a.md"]);
    }

    #[test]
    fn extracts_from_targz() {
        let tmp = tempfile::tempdir().unwrap();
        let tar_path = make_targz(tmp.path());
        let src = format!("{}/readme.txt", tar_path.to_str().unwrap());
        let dst = tmp.path().join("out_readme.txt");
        TarProvider.extract_to(&src, &dst).unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"hello");
    }

    #[test]
    fn uncompressed_tar_read_and_extract() {
        let tmp = tempfile::tempdir().unwrap();
        let tar_path = tmp.path().join("plain.tar");
        let file = File::create(&tar_path).unwrap();
        let mut builder = tar::Builder::new(file);

        let mut header = tar::Header::new_gnu();
        header.set_size(4);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, "test.txt", &b"data"[..])
            .unwrap();
        builder.finish().unwrap();

        let items = TarProvider.read_dir(tar_path.to_str().unwrap()).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].base, "test.txt");

        let dst = tmp.path().join("out_test.txt");
        let src = format!("{}/test.txt", tar_path.to_str().unwrap());
        TarProvider.extract_to(&src, &dst).unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"data");
    }

    #[test]
    fn tar_bz2_xz_and_zst_list_and_give_out_a_file() {
        use crate::services::archive_format::Codec;
        use crate::services::fs_archive::test_archives::{tar_as, Item};
        let tmp = tempfile::tempdir().unwrap();
        for (codec, name) in [
            (Codec::Bzip2, "a.tar.bz2"),
            (Codec::Xz, "a.tar.xz"),
            (Codec::Zstd, "a.tar.zst"),
        ] {
            let path = tmp.path().join(name);
            tar_as(
                &path,
                codec,
                &[Item::Dir("docs/"), Item::File("docs/a.md", b"abc")],
            );
            let host = path.to_str().unwrap();
            let items = TarProvider.read_dir(host).unwrap();
            assert_eq!(items.len(), 1, "{name}");
            assert!(items[0].is_dir);
            let items = TarProvider.read_dir(&format!("{host}/docs")).unwrap();
            assert_eq!(items[0].base, "a.md");
            assert_eq!(items[0].size, Some(3));
            let dst = tmp.path().join(format!("{name}.md"));
            TarProvider
                .extract_to(&format!("{host}/docs/a.md"), &dst)
                .unwrap();
            assert_eq!(std::fs::read(&dst).unwrap(), b"abc");
        }
        let host = tmp.path().join("a.tar.zst").display().to_string();
        let err = TarProvider
            .extract_to(&format!("{host}/docs/a.md"), std::path::Path::new("/"))
            .unwrap_err();
        assert_eq!(err.to_string(), "Invalid destination file name");
        let dst = tmp.path().join("never.md");
        let err = TarProvider
            .extract_to_with(&format!("{host}/docs/a.md"), &dst, &|| true)
            .unwrap_err();
        assert!(err.is::<crate::services::fs_archive::Cancelled>());
        assert!(!dst.exists());
        let err = TarProvider
            .extract_to(&format!("{host}/docs/gone.md"), &dst)
            .unwrap_err();
        assert_eq!(err.to_string(), "File not found in tar archive");
        let mut seen = Vec::new();
        TarProvider
            .walk_under(&format!("{host}/docs"), &|| false, &mut |rel, _| {
                seen.push(rel.to_string());
                Ok(())
            })
            .unwrap();
        assert_eq!(seen, ["a.md"]);
    }

    #[test]
    fn invalid_tar_path_fails() {
        assert!(TarProvider.read_dir("nonexistent.tar.gz").is_err());
        assert!(TarProvider.read_dir("not_a_tar.txt").is_err());
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("a.zip");
        std::fs::write(&zip_path, b"PK").unwrap();
        let err = TarProvider
            .read_dir(zip_path.to_str().unwrap())
            .unwrap_err();
        assert_eq!(err.to_string(), "Not a tar path");
        assert!(TarProvider
            .extract_to("not_tar.txt", std::path::Path::new("out"))
            .is_err());
    }
}
