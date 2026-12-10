use anyhow::{anyhow, Result};
use sevenz_rust2::EntryDecision;
use std::io::Read;
use std::path::Path;

use crate::fs_safe::SafeRoot;
use crate::services::fs_archive::sevenz::{is_link, modified, open, plain_error};
use crate::services::fs_archive::{Cancelled, Guard};
use crate::vfs::providers::listing::Listing;
use crate::vfs::split_archive;
use crate::vfs::types::{ArchiveEntry, FileItem, VirtualFileSystem, MAX_VFS_EXTRACT_BYTES};

pub struct SevenZProvider;

fn parts(path: &str) -> Result<(&str, String)> {
    let (host, inner) = split_archive(path).ok_or_else(|| anyhow!("Not a 7z path"))?;
    Ok((host, inner.trim_matches('/').to_string()))
}

fn member(entry: &sevenz_rust2::ArchiveEntry) -> String {
    let name = entry.name().replace('\\', "/");
    name.trim_start_matches('/').to_string()
}

impl VirtualFileSystem for SevenZProvider {
    fn read_dir(&self, path: &str) -> Result<Vec<FileItem>> {
        let (host, inner) = parts(path)?;
        let reader = open(Path::new(host))?;
        let mut listing = Listing::under(&inner);
        for entry in &reader.archive().files {
            if entry.is_anti_item() {
                continue;
            }
            let name = member(entry);
            listing.add(&name, entry.is_directory(), entry.size(), || {
                modified(entry)
                    .map(|time| chrono::DateTime::<chrono::Utc>::from(time).to_rfc3339())
                    .unwrap_or_default()
            });
        }
        Ok(listing.finish())
    }

    fn extract_to(&self, src_path: &str, dst: &Path) -> Result<()> {
        self.extract_to_with(src_path, dst, &|| false)
    }

    fn extract_to_with(
        &self,
        src_path: &str,
        dst: &Path,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<()> {
        let (host, inner) = parts(src_path)?;
        let (Some(parent), Some(name)) = (dst.parent(), dst.file_name()) else {
            return Err(anyhow!("Invalid destination file name"));
        };
        std::fs::create_dir_all(parent)?;
        let root = SafeRoot::open(parent)?;
        let mut found = false;
        each(host, cancelled, |entry, data| {
            if entry.is_directory() || entry.is_anti_item() || member(entry) != inner {
                return Ok(false);
            }
            root.write_file(
                Path::new(name),
                &mut &mut *data,
                MAX_VFS_EXTRACT_BYTES,
                None,
            )?;
            found = true;
            Ok(true)
        })?;
        match found {
            true => Ok(()),
            false if cancelled() => Err(anyhow!(Cancelled)),
            false => Err(anyhow!("File not found in 7z archive")),
        }
    }

    fn walk_under(
        &self,
        src_path: &str,
        cancelled: &dyn Fn() -> bool,
        visit: &mut dyn FnMut(&str, ArchiveEntry<'_>) -> Result<()>,
    ) -> Result<()> {
        let (host, inner) = parts(src_path)?;
        let prefix = format!("{inner}/");
        each(host, cancelled, |entry, data| {
            let name = member(entry);
            let Some(rel) = name.strip_prefix(&prefix) else {
                return Ok(false);
            };
            let rel = rel.trim_end_matches('/');
            if rel.is_empty() || entry.is_anti_item() || is_link(entry) {
                return Ok(false);
            }
            if entry.is_directory() {
                visit(rel, ArchiveEntry::Dir)?;
            } else {
                visit(rel, ArchiveEntry::File(data))?;
            }
            Ok(false)
        })
    }
}

fn each(
    host: &str,
    cancelled: &dyn Fn() -> bool,
    mut visit: impl FnMut(&sevenz_rust2::ArchiveEntry, &mut dyn Read) -> Result<bool>,
) -> Result<()> {
    let guard = Guard::new(std::fs::metadata(host)?.len(), cancelled);
    let mut failed = None;
    let walked = open(Path::new(host))?.for_each_entries_with_decision(|entry, data| {
        let mut data = guard.stream(data);
        let visited = guard
            .entry()
            .and_then(|()| visit(entry, &mut data))
            .and_then(|stop| {
                if !stop {
                    let drained = std::io::copy(&mut data, &mut std::io::sink());
                    guard.check()?;
                    drained?;
                }
                Ok(stop)
            });
        Ok(match visited {
            Ok(false) => EntryDecision::Continue,
            Ok(true) => EntryDecision::Stop,
            Err(error) => {
                failed = Some(guard.check().err().unwrap_or(error));
                EntryDecision::Stop
            }
        })
    });
    match failed {
        Some(error) if error.is::<Cancelled>() => Ok(()),
        Some(error) => Err(error),
        None => walked.map_err(plain_error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::fs_archive::test_archives::{seven_z, Item};
    use crate::vfs::VfsRouter;

    fn pack(dir: &Path) -> String {
        let path = dir.join("pack.7z");
        seven_z(
            &path,
            &[
                Item::Dir("docs"),
                Item::Dir("docs/deep"),
                Item::File("docs/a.txt", b"alpha"),
                Item::File("docs/deep/b.txt", b"bee"),
                Item::File("top.txt", b"top"),
                Item::Link("docs/link", "a.txt"),
                Item::Anti("gone.txt"),
            ],
        );
        path.to_string_lossy().into_owned()
    }

    fn names(items: &[FileItem]) -> Vec<(&str, bool, Option<u64>)> {
        items
            .iter()
            .map(|i| (i.base.as_str(), i.is_dir, i.size))
            .collect()
    }

    #[test]
    fn a_7z_lists_like_a_folder_with_sizes_and_dates() {
        let tmp = tempfile::tempdir().unwrap();
        let pack = pack(tmp.path());
        let router = VfsRouter::new();
        let root = router.read_dir(&pack).unwrap();
        assert_eq!(
            names(&root),
            [("docs", true, None), ("top.txt", false, Some(3))]
        );
        assert_eq!(
            chrono::DateTime::parse_from_rfc3339(&root[1].mtime)
                .unwrap()
                .timestamp(),
            1_625_134_200
        );
        let docs = router.read_dir(&format!("{pack}/docs/")).unwrap();
        assert_eq!(
            names(&docs),
            [
                ("deep", true, None),
                ("a.txt", false, Some(5)),
                ("link", false, Some(5))
            ]
        );
    }

    #[test]
    fn one_file_comes_out_of_a_7z() {
        let tmp = tempfile::tempdir().unwrap();
        let pack = pack(tmp.path());
        let dst = tmp.path().join("out").join("b.txt");
        VfsRouter::new()
            .extract_to(&format!("{pack}/docs/deep/b.txt"), &dst)
            .unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"bee");

        let err = SevenZProvider
            .extract_to(&format!("{pack}/docs/none.txt"), &dst)
            .unwrap_err();
        assert_eq!(err.to_string(), "File not found in 7z archive");
        let err = SevenZProvider
            .extract_to_with(&format!("{pack}/top.txt"), &dst, &|| true)
            .unwrap_err();
        assert!(err.is::<crate::services::fs_archive::Cancelled>());
        assert!(SevenZProvider.extract_to(&pack, Path::new("/")).is_err());
        assert!(SevenZProvider.read_dir("/no/such.7z").is_err());
    }

    #[test]
    fn a_folder_inside_a_7z_copies_out_without_its_links() {
        let tmp = tempfile::tempdir().unwrap();
        let pack = pack(tmp.path());
        let out = tmp.path().join("docs");
        let count = VfsRouter::new()
            .copy_dir_out(&format!("{pack}/docs"), &out, true, &|| false)
            .unwrap();
        assert_eq!(count, 2);
        assert_eq!(std::fs::read(out.join("a.txt")).unwrap(), b"alpha");
        assert_eq!(std::fs::read(out.join("deep/b.txt")).unwrap(), b"bee");
        assert!(out.join("link").symlink_metadata().is_err());

        let cut = tmp.path().join("cut");
        let count = VfsRouter::new()
            .copy_dir_out(&format!("{pack}/docs"), &cut, true, &|| true)
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn a_failed_copy_out_of_a_7z_stops_with_its_reason() {
        let tmp = tempfile::tempdir().unwrap();
        let pack = pack(tmp.path());
        let err = SevenZProvider
            .walk_under(&format!("{pack}/docs"), &|| false, &mut |_, _| {
                Err(anyhow!("disk full"))
            })
            .unwrap_err();
        assert_eq!(err.to_string(), "disk full");
    }

    #[test]
    fn a_rooted_name_is_browsed_and_an_anti_item_is_never_given_out() {
        let tmp = tempfile::tempdir().unwrap();
        let pack = pack(tmp.path());
        let rooted = tmp.path().join("rooted.7z");
        seven_z(&rooted, &[Item::File("/abs/rooted.txt", b"r")]);
        let rooted = rooted.display().to_string();
        let router = VfsRouter::new();
        assert_eq!(
            names(&router.read_dir(&rooted).unwrap()),
            [("abs", true, None)]
        );
        let dst = tmp.path().join("r.txt");
        router
            .extract_to(&format!("{rooted}/abs/rooted.txt"), &dst)
            .unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"r");

        let kept = tmp.path().join("gone.txt");
        std::fs::write(&kept, b"mine").unwrap();
        let err = router
            .extract_to(&format!("{pack}/gone.txt"), &kept)
            .unwrap_err();
        assert_eq!(err.to_string(), "File not found in 7z archive");
        assert_eq!(std::fs::read(&kept).unwrap(), b"mine");
    }
}
