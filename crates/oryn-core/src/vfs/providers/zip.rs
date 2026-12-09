use anyhow::{anyhow, Result};
use std::fs::{self, File};
use zip::ZipArchive;

use crate::services::zip_lock::{self, Locked};
use crate::vfs::split_archive;
use crate::vfs::types::{ArchiveEntry, FileItem, VirtualFileSystem};

fn entry_mtime_iso<R: std::io::Read + ?Sized>(file: &zip::read::ZipFile<'_, R>) -> String {
    use chrono::TimeZone;
    file.last_modified()
        .and_then(|dt| {
            chrono::NaiveDate::from_ymd_opt(dt.year().into(), dt.month().into(), dt.day().into())?
                .and_hms_opt(dt.hour().into(), dt.minute().into(), dt.second().into())
        })
        .map(|naive| local_or_utc(naive, chrono::Local.from_local_datetime(&naive)))
        .unwrap_or_default()
}

fn local_or_utc(
    naive: chrono::NaiveDateTime,
    local: chrono::LocalResult<chrono::DateTime<chrono::Local>>,
) -> String {
    local
        .earliest()
        .map(|d| d.to_rfc3339())
        .unwrap_or_else(|| naive.and_utc().to_rfc3339())
}

pub struct ZipProvider;

impl VirtualFileSystem for ZipProvider {
    fn walk_under(
        &self,
        src_path: &str,
        cancelled: &dyn Fn() -> bool,
        visit: &mut dyn FnMut(&str, ArchiveEntry<'_>) -> Result<()>,
    ) -> Result<()> {
        let (host_path, inner_path) =
            split_archive(src_path).ok_or_else(|| anyhow!("Not a zip path"))?;
        let prefix = format!("{}/", inner_path.trim_matches('/'));
        let mut archive = ZipArchive::new(File::open(host_path)?)?;
        let host = std::path::Path::new(host_path);
        let keys = zip_lock::keys(host);
        zip_lock::opens_under(&mut archive, host, &prefix, &keys)?;
        for index in 0..archive.len() {
            if cancelled() {
                break;
            }
            let entry = archive.by_index_data(index)?;
            let name = entry.name()?.replace('\\', "/");
            let Some(rel) = name.strip_prefix(&prefix) else {
                continue;
            };
            let rel = rel.trim_end_matches('/').to_string();
            if rel.is_empty() || entry.is_symlink() {
                continue;
            }
            if entry.is_dir() {
                visit(&rel, ArchiveEntry::Dir)?;
            } else {
                let mut file = zip_lock::entry(&mut archive, host, index, &keys)?;
                visit(&rel, ArchiveEntry::File(&mut file))?;
            }
        }
        Ok(())
    }

    fn read_dir(&self, path: &str) -> Result<Vec<FileItem>> {
        let (host_path, mut inner_path) =
            split_archive(path).ok_or_else(|| anyhow!("Not a zip path"))?;

        inner_path = inner_path.trim_matches('/').to_string();

        let inner_prefix = if inner_path.is_empty() {
            "".to_string()
        } else {
            format!("{}/", inner_path)
        };

        let file = File::open(host_path)?;
        let mut archive = ZipArchive::new(file)?;
        if zip_lock::still_locked(&archive, std::path::Path::new(host_path)) {
            return Err(Locked {
                archive: host_path.into(),
                entry: None,
            }
            .into());
        }

        let mut dirs: Vec<FileItem> = Vec::new();
        let mut files: Vec<FileItem> = Vec::new();
        let mut seen_dirs: std::collections::HashMap<String, usize> = Default::default();

        for index in 0..archive.len() {
            let file = archive.by_index_raw(index)?;
            let name = file.name()?.to_string();

            if name.starts_with(&inner_prefix) && name != inner_prefix {
                let remainder = &name[inner_prefix.len()..];
                if remainder.is_empty() {
                    continue;
                }

                if let Some(slash_idx) = remainder.find('/') {
                    let dir_name = remainder[..slash_idx].to_string();
                    let own_entry = slash_idx + 1 == remainder.len();
                    let date = if own_entry {
                        entry_mtime_iso(&file)
                    } else {
                        String::new()
                    };
                    if let Some(known) = seen_dirs.get(&dir_name).map(|&i| &mut dirs[i]) {
                        if own_entry {
                            known.mtime = date;
                        }
                    } else {
                        seen_dirs.insert(dir_name.clone(), dirs.len());
                        dirs.push(FileItem {
                            display: format!("/{}", dir_name),
                            base: dir_name,
                            is_dir: true,
                            size: None,
                            mtime: date,
                        });
                    }
                } else if file.is_dir() {
                    let dir_name = remainder.trim_end_matches('/').to_string();
                    let mtime = entry_mtime_iso(&file);
                    if let Some(known) = seen_dirs.get(&dir_name).map(|&i| &mut dirs[i]) {
                        known.mtime = mtime;
                    } else {
                        seen_dirs.insert(dir_name.clone(), dirs.len());
                        dirs.push(FileItem {
                            display: format!("/{}", dir_name),
                            base: dir_name,
                            is_dir: true,
                            size: None,
                            mtime,
                        });
                    }
                } else {
                    files.push(FileItem {
                        display: remainder.to_string(),
                        base: remainder.to_string(),
                        is_dir: false,
                        size: Some(file.size()),
                        mtime: entry_mtime_iso(&file),
                    });
                }
            }
        }

        dirs.sort_by_key(|item| item.base.to_lowercase());
        files.sort_by_key(|item| item.base.to_lowercase());
        dirs.extend(files);

        Ok(dirs)
    }

    fn extract_to(&self, src_path: &str, dst: &std::path::Path) -> Result<()> {
        let (host_path, mut inner_path) =
            split_archive(src_path).ok_or_else(|| anyhow!("Not a zip path"))?;

        inner_path = inner_path.trim_matches('/').to_string();

        let file = File::open(host_path)?;
        let mut archive = ZipArchive::new(file)?;
        let host = std::path::Path::new(host_path);
        let keys = zip_lock::keys(host);
        let index = archive
            .index_for_name(&inner_path)
            .ok_or(zip::result::ZipError::FileNotFound)?;
        let mut zip_file = zip_lock::entry(&mut archive, host, index, &keys)?;
        if zip_file.is_dir() {
            return Err(anyhow!(
                "Cannot extract a directory using extract_to directly"
            ));
        }

        let parent = dst.parent().unwrap_or_else(|| std::path::Path::new("."));
        if !parent.exists() {
            fs::create_dir_all(parent)?;
        }
        let name = dst
            .file_name()
            .ok_or_else(|| anyhow!("Invalid destination file name"))?;

        let root = crate::fs_safe::SafeRoot::open(parent)?;
        root.write_file(
            std::path::Path::new(name),
            &mut zip_file,
            crate::vfs::types::MAX_VFS_EXTRACT_BYTES,
            None,
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::types::VirtualFileSystem;
    use std::io::Write;

    fn make_zip(dir: &std::path::Path) -> std::path::PathBuf {
        let zip_path = dir.join("test.zip");
        let file = File::create(&zip_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer.start_file("readme.txt", opts).unwrap();
        writer.write_all(b"hello").unwrap();
        writer.start_file("docs/guide.md", opts).unwrap();
        writer.write_all(b"# guide").unwrap();
        writer.start_file("docs/img/logo.png", opts).unwrap();
        writer.write_all(&[1u8, 2, 3]).unwrap();
        writer.finish().unwrap();
        zip_path
    }

    #[test]
    fn zip_entries_carry_readable_dates() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("dated.zip");
        let mut writer = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        let when = zip::DateTime::from_date_and_time(2025, 3, 14, 15, 9, 26).unwrap();
        let opts = zip::write::SimpleFileOptions::default().last_modified_time(when);
        writer.add_directory("docs/", opts).unwrap();
        writer.start_file("docs/a.txt", opts).unwrap();
        writer.write_all(b"a").unwrap();
        writer.start_file("top.txt", opts).unwrap();
        writer.write_all(b"t").unwrap();
        writer.finish().unwrap();

        let items = ZipProvider.read_dir(zip_path.to_str().unwrap()).unwrap();
        for item in &items {
            let d = chrono::DateTime::parse_from_rfc3339(&item.mtime)
                .unwrap_or_else(|_| panic!("{} has date {:?}", item.base, item.mtime))
                .with_timezone(&chrono::Local);
            assert_eq!(
                d.format("%Y-%m-%d %H:%M:%S").to_string(),
                "2025-03-14 15:09:26"
            );
        }
        assert_eq!(items.len(), 2);
    }

    #[test]
    fn a_time_skipped_by_daylight_saving_keeps_its_date() {
        let naive = chrono::NaiveDate::from_ymd_opt(2025, 3, 9)
            .unwrap()
            .and_hms_opt(2, 30, 0)
            .unwrap();
        assert_eq!(
            local_or_utc(naive, chrono::LocalResult::None),
            "2025-03-09T02:30:00+00:00"
        );
    }

    #[test]
    fn lists_zip_root() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = make_zip(tmp.path());
        let items = ZipProvider.read_dir(zip_path.to_str().unwrap()).unwrap();
        let names: Vec<&str> = items.iter().map(|i| i.base.as_str()).collect();
        assert_eq!(names, vec!["docs", "readme.txt"]);
        assert!(items[0].is_dir);
        assert_eq!(items[1].size, Some(5));
    }

    #[test]
    fn lists_zip_subdir() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = make_zip(tmp.path());
        let inner = format!("{}/docs", zip_path.to_str().unwrap());
        let items = ZipProvider.read_dir(&inner).unwrap();
        let names: Vec<&str> = items.iter().map(|i| i.base.as_str()).collect();
        assert_eq!(names, vec!["img", "guide.md"]);
    }

    #[test]
    fn extracts_single_file() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = make_zip(tmp.path());
        let src = format!("{}/readme.txt", zip_path.to_str().unwrap());
        let dst = tmp.path().join("out.txt");
        ZipProvider.extract_to(&src, &dst).unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"hello");
    }

    #[test]
    fn invalid_zip_path_errors() {
        assert!(ZipProvider
            .read_dir("/path/to/some/random/file.txt")
            .is_err());
        assert!(ZipProvider
            .extract_to("/path/to/random/file.txt", std::path::Path::new("out"))
            .is_err());
    }

    #[test]
    fn zip_extract_dir_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = make_zip(tmp.path());
        let src = format!("{}/docs", zip_path.to_str().unwrap());
        let dst = tmp.path().join("out_dir");
        assert!(ZipProvider.extract_to(&src, &dst).is_err());
    }

    #[test]
    fn lists_zip_with_backslash() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = make_zip(tmp.path());
        let inner = format!("{}\\docs", zip_path.to_str().unwrap());
        let items = ZipProvider.read_dir(&inner).unwrap();
        let names: Vec<&str> = items.iter().map(|i| i.base.as_str()).collect();
        assert_eq!(names, vec!["img", "guide.md"]);
    }

    #[test]
    fn a_locked_zip_lists_reads_and_walks_only_with_its_password() {
        use crate::services::zip_lock::{self, tests::locked_zip, tests::made_up, Cipher};
        let _serial = zip_lock::tests::serial();
        let tmp = tempfile::tempdir().unwrap();
        for cipher in [Cipher::Aes256, Cipher::ZipCrypto] {
            let zip_path = tmp.path().join(format!("{cipher:?}.zip"));
            let password = made_up();
            locked_zip(&zip_path, cipher, &password);
            let root = zip_path.to_str().unwrap();
            let secret = format!("{root}/docs/secret.txt");
            let dst = tmp.path().join(format!("{cipher:?}.txt"));

            let error = ZipProvider.read_dir(root).unwrap_err();
            assert_eq!(error.to_string(), "This archive needs a password.");
            assert_eq!(
                error.downcast_ref::<Locked>(),
                Some(&zip_lock::tests::whole(&zip_path))
            );
            let error = ZipProvider.extract_to(&secret, &dst).unwrap_err();
            assert_eq!(
                error.downcast::<Locked>().unwrap().entry.as_deref(),
                Some("docs/secret.txt")
            );

            zip_lock::remember(&zip_path, &password);
            let items = ZipProvider.read_dir(root).unwrap();
            let names: Vec<&str> = items.iter().map(|i| i.base.as_str()).collect();
            assert_eq!(names, vec!["docs", "big.txt", "open.txt"]);
            ZipProvider.extract_to(&secret, &dst).unwrap();
            assert_eq!(std::fs::read(&dst).unwrap(), b"secret words");
            let mut walked = Vec::new();
            ZipProvider
                .walk_under(&format!("{root}/docs"), &|| false, &mut |name, entry| {
                    let mut text = String::new();
                    match entry {
                        ArchiveEntry::File(reader) => {
                            text.push_str(&std::io::read_to_string(reader)?)
                        }
                        _ => text.push('/'),
                    };
                    walked.push(format!("{name}={text}"));
                    Ok(())
                })
                .unwrap();
            assert_eq!(walked, vec!["inner=/", "secret.txt=secret words"]);
            assert!(ZipProvider
                .extract_to(&format!("{root}/missing.txt"), &dst)
                .is_err());
            zip_lock::keep_only(&[]);
        }
    }
}
