use anyhow::{anyhow, Result};
use flate2::read::GzDecoder;
use std::fs::File;
use tar::Archive;

use crate::vfs::types::{ArchiveEntry, FileItem, VirtualFileSystem};

fn split_tar_path(full_path: &str) -> Option<(String, String)> {
    let lower = full_path.to_lowercase();
    let extensions = [
        ".tar.gz/",
        ".tar.gz\\",
        ".tar.gz",
        ".tar.bz2/",
        ".tar.bz2\\",
        ".tar.bz2",
        ".tar.xz/",
        ".tar.xz\\",
        ".tar.xz",
        ".tar.zst/",
        ".tar.zst\\",
        ".tar.zst",
        ".tgz/",
        ".tgz\\",
        ".tgz",
        ".tar/",
        ".tar\\",
        ".tar",
    ];

    for ext in extensions {
        if let Some(idx) = lower.find(ext) {
            let clean_ext = ext.trim_end_matches(['/', '\\']);
            let split_idx = idx + clean_ext.len();
            let host_path = &full_path[..split_idx];
            let inner_path = if full_path.len() > split_idx {
                let rest = &full_path[split_idx..];
                rest.trim_start_matches(['/', '\\'])
            } else {
                ""
            };
            return Some((host_path.to_string(), inner_path.replace('\\', "/")));
        }
    }

    None
}

pub struct TarProvider;

impl VirtualFileSystem for TarProvider {
    fn read_dir(&self, path: &str) -> Result<Vec<FileItem>> {
        let (host_path, mut inner_path) =
            split_tar_path(path).ok_or_else(|| anyhow!("Not a tar path"))?;

        inner_path = inner_path.trim_matches('/').to_string();
        let inner_prefix = if inner_path.is_empty() {
            "".to_string()
        } else {
            format!("{}/", inner_path)
        };

        let file = File::open(&host_path)?;
        let mut archive = if host_path.ends_with(".gz") || host_path.ends_with(".tgz") {
            Archive::new(Box::new(GzDecoder::new(file)) as Box<dyn std::io::Read>)
        } else {
            Archive::new(Box::new(file) as Box<dyn std::io::Read>)
        };

        let mut dirs: Vec<FileItem> = Vec::new();
        let mut files: Vec<FileItem> = Vec::new();
        let mut seen_dirs: std::collections::HashMap<String, usize> = Default::default();

        for entry in archive.entries()? {
            let entry = entry?;
            let path_buf = entry.path()?;
            let name = path_buf.to_string_lossy().to_string();
            let mtime = entry
                .header()
                .mtime()
                .ok()
                .and_then(|secs| chrono::DateTime::from_timestamp(secs as i64, 0))
                .map(|d| d.to_rfc3339())
                .unwrap_or_default();

            if name.starts_with(&inner_prefix) && name != inner_prefix {
                let remainder = &name[inner_prefix.len()..];
                if remainder.is_empty() {
                    continue;
                }

                if let Some(slash_idx) = remainder.find('/') {
                    let dir_name = remainder[..slash_idx].to_string();
                    let own_entry = slash_idx + 1 == remainder.len();
                    let date = if own_entry {
                        mtime.clone()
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
                } else {
                    let is_dir = entry.header().entry_type().is_dir();
                    let base_name = remainder.to_string();

                    if is_dir {
                        let base_name = base_name.trim_end_matches('/').to_string();
                        if let Some(known) = seen_dirs.get(&base_name).map(|&i| &mut dirs[i]) {
                            known.mtime = mtime;
                        } else {
                            seen_dirs.insert(base_name.clone(), dirs.len());
                            dirs.push(FileItem {
                                display: format!("/{}", base_name),
                                base: base_name,
                                is_dir: true,
                                size: None,
                                mtime,
                            });
                        }
                    } else {
                        files.push(FileItem {
                            display: base_name.clone(),
                            base: base_name,
                            is_dir: false,
                            size: Some(entry.header().size()?),
                            mtime,
                        });
                    }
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
            split_tar_path(src_path).ok_or_else(|| anyhow!("Not a tar path"))?;

        inner_path = inner_path.trim_matches('/').to_string();
        let file = File::open(&host_path)?;

        let mut archive = if host_path.ends_with(".gz") || host_path.ends_with(".tgz") {
            Archive::new(Box::new(GzDecoder::new(file)) as Box<dyn std::io::Read>)
        } else {
            Archive::new(Box::new(file) as Box<dyn std::io::Read>)
        };

        for entry in archive.entries()? {
            let mut entry = entry?;
            let path_buf = entry.path()?;
            if path_buf.to_string_lossy() == inner_path {
                let parent = dst.parent().unwrap_or_else(|| std::path::Path::new("."));
                std::fs::create_dir_all(parent)?;
                let name = dst
                    .file_name()
                    .ok_or_else(|| anyhow!("Invalid destination file name"))?;
                let root = crate::fs_safe::SafeRoot::open(parent)?;
                root.write_file(
                    std::path::Path::new(name),
                    &mut entry,
                    crate::vfs::types::MAX_VFS_EXTRACT_BYTES,
                    None,
                )?;
                return Ok(());
            }
        }

        Err(anyhow!("File not found in tar archive"))
    }

    fn walk_under(
        &self,
        src_path: &str,
        cancelled: &dyn Fn() -> bool,
        visit: &mut dyn FnMut(&str, ArchiveEntry<'_>) -> Result<()>,
    ) -> Result<()> {
        let (host_path, inner_path) =
            split_tar_path(src_path).ok_or_else(|| anyhow!("Not a tar path"))?;
        let prefix = format!("{}/", inner_path.trim_matches('/'));
        let file = File::open(&host_path)?;
        let mut archive = if host_path.ends_with(".gz") || host_path.ends_with(".tgz") {
            Archive::new(Box::new(GzDecoder::new(file)) as Box<dyn std::io::Read>)
        } else {
            Archive::new(Box::new(file) as Box<dyn std::io::Read>)
        };
        for entry in archive.entries()? {
            if cancelled() {
                break;
            }
            let mut entry = entry?;
            let name = entry.path()?.to_string_lossy().replace('\\', "/");
            let Some(rel) = name.strip_prefix(&prefix) else {
                continue;
            };
            let slash_dir = rel.ends_with('/');
            let rel = rel.trim_end_matches('/').to_string();
            if rel.is_empty() {
                continue;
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
                visit(&rel, ArchiveEntry::File(&mut entry))?;
            }
        }
        Ok(())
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
    fn invalid_tar_path_fails() {
        assert!(TarProvider.read_dir("nonexistent.tar.gz").is_err());
        assert!(TarProvider.read_dir("not_a_tar.txt").is_err());
        assert!(TarProvider
            .extract_to("not_tar.txt", std::path::Path::new("out"))
            .is_err());
    }
}
