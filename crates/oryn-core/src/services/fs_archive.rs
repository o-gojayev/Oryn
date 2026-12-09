use crate::fs_safe::SafeRoot;
use crate::services::zip_lock::{self, Cipher, ZipLock};
use anyhow::{anyhow, Result};
use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use walkdir::WalkDir;
use zip::extra_fields::ExtraField;
use zip::read::ZipFile;
use zip::unstable::write::FileOptionsExt;
use zip::write::{FileOptions, SimpleFileOptions};
use zip::{AesMode, CompressionMethod, DateTime as ZipDate};

const FILE_MODE: u32 = 0o644;
const FOLDER_MODE: u32 = 0o755;

pub fn compress_zip(sources: &[PathBuf], destination_zip: &Path) -> Result<()> {
    compress_zip_locked(sources, destination_zip, None)
}

pub fn compress_zip_locked(
    sources: &[PathBuf],
    destination_zip: &Path,
    lock: Option<&ZipLock>,
) -> Result<()> {
    if sources.is_empty() {
        return Err(anyhow!("No files selected for compression"));
    }

    if let Some(parent) = destination_zip.parent() {
        fs::create_dir_all(parent)?;
    }

    let file = File::create(destination_zip)?;
    let written = write_zip(sources, file, lock);
    if written.is_err() {
        let _ = fs::remove_file(destination_zip);
    }
    written
}

fn write_zip(sources: &[PathBuf], file: File, lock: Option<&ZipLock>) -> Result<()> {
    let mut zip_writer = zip::write::ZipWriter::new(file);
    let mut buffer = vec![0u8; 64 * 1024];

    for src in sources {
        if !src.exists() {
            return Err(anyhow!("Cannot find {}", src.display()));
        }

        let base_name = src
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "item".to_string());

        if src.is_file() {
            add_file(&mut zip_writer, &mut buffer, &base_name, src, lock)?;
        } else if src.is_dir() {
            let parent_dir = src.parent().unwrap_or(src);
            for entry in WalkDir::new(src) {
                let entry = entry?;
                let path = entry.path();
                let Ok(rel_path) = path.strip_prefix(parent_dir) else {
                    continue;
                };

                let rel_str = rel_path
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                if rel_str.is_empty() {
                    continue;
                }

                if entry.file_type().is_dir() {
                    let dir_entry = if rel_str.ends_with('/') {
                        rel_str
                    } else {
                        format!("{rel_str}/")
                    };
                    zip_writer.add_directory(&dir_entry, entry_options(path, FOLDER_MODE))?;
                } else if entry.file_type().is_file() && !is_system_file(path)? {
                    add_file(&mut zip_writer, &mut buffer, &rel_str, path, lock)?;
                } else if entry.file_type().is_symlink() {
                    let target = fs::read_link(path).map_err(|e| unreadable(path, e))?;
                    let options =
                        locked(SimpleFileOptions::default().system(zip::System::Unix), lock)?;
                    zip_writer.add_symlink(rel_str, target.to_string_lossy(), options)?;
                }
            }
        }
    }

    zip_writer.finish()?;
    Ok(())
}

fn add_file(
    zip_writer: &mut zip::write::ZipWriter<File>,
    buffer: &mut [u8],
    name: &str,
    path: &Path,
    lock: Option<&ZipLock>,
) -> Result<()> {
    let mut f = File::open(path).map_err(|e| unreadable(path, e))?;
    zip_writer.start_file(name, locked(entry_options(path, FILE_MODE), lock)?)?;
    loop {
        let count = f.read(buffer).map_err(|e| unreadable(path, e))?;
        if count == 0 {
            break;
        }
        zip_writer.write_all(&buffer[..count])?;
    }
    Ok(())
}

fn locked(
    options: SimpleFileOptions,
    lock: Option<&ZipLock>,
) -> Result<FileOptions<'_, 'static, ()>> {
    Ok(match lock {
        None => options,
        Some(ZipLock {
            cipher: Cipher::Aes256,
            password,
        }) => options.with_aes_encryption(AesMode::Aes256, password),
        Some(ZipLock {
            cipher: Cipher::ZipCrypto,
            password,
        }) => options.with_deprecated_encryption(password.as_bytes())?,
    })
}

fn is_system_file(path: &Path) -> Result<bool> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if name.eq_ignore_ascii_case(".DS_Store") || name.eq_ignore_ascii_case("Thumbs.db") {
        return Ok(true);
    }
    if !name.starts_with("._") {
        return Ok(false);
    }
    let mut head = Vec::with_capacity(4);
    File::open(path)
        .and_then(|file| file.take(4).read_to_end(&mut head))
        .map_err(|e| unreadable(path, e))?;
    Ok(head == [0x00, 0x05, 0x16, 0x07])
}

fn unreadable(path: &Path, error: std::io::Error) -> anyhow::Error {
    anyhow!("Cannot read {}: {error}", path.display())
}

fn entry_options(path: &Path, fallback_mode: u32) -> SimpleFileOptions {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .system(zip::System::Unix)
        .unix_permissions(permission_bits(path).unwrap_or(fallback_mode));
    dated(options, path)
}

#[cfg(unix)]
fn permission_bits(path: &Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).ok().map(|m| m.permissions().mode())
}

#[cfg(not(unix))]
fn permission_bits(_: &Path) -> Option<u32> {
    None
}

const MAX_EXTRACT_ENTRIES: usize = 50_000;
const MAX_TOTAL_EXTRACT_BYTES: u64 = 5 * 1024 * 1024 * 1024;
const MAX_SINGLE_ENTRY_BYTES: u64 = 2 * 1024 * 1024 * 1024;

pub fn extract_archive(archive_path: &Path, destination_dir: &Path) -> Result<()> {
    if !archive_path.exists() {
        return Err(anyhow!("Archive not found: {:?}", archive_path));
    }

    fs::create_dir_all(destination_dir)?;
    let root = SafeRoot::open(destination_dir)?;
    let path_str = archive_path.to_string_lossy().to_lowercase();
    let mut out = Landing::default();

    if path_str.ends_with(".zip") {
        let file = File::open(archive_path)?;
        let mut archive = zip::ZipArchive::new(file)?;
        let keys = zip_lock::keys(archive_path);

        if archive.len() > MAX_EXTRACT_ENTRIES {
            return Err(anyhow!(
                "Archive exceeds maximum allowed entries limit ({})",
                MAX_EXTRACT_ENTRIES
            ));
        }

        let mut total: u64 = 0;
        let mut dates = HashMap::new();
        let mut opened: Option<(PathBuf, SafeRoot)> = None;
        for i in 0..archive.len() {
            let mut file = zip_lock::entry(&mut archive, archive_path, i, &keys)?;
            let name = file.name()?.replace('\\', "/");
            let Some(rel) = out.plain(&name) else {
                continue;
            };
            if is_finder_folder(&rel, file.is_dir()) {
                continue;
            }
            let modified = zip_modified(&file);
            if file.is_dir() || name.ends_with('/') {
                out.note(&name, root.create_dir_all(&rel).map(drop));
                dates.insert(plain(&rel), modified);
            } else if out.clashes(&root, &name, &rel) {
                continue;
            } else if file.is_symlink() {
                let mut target = String::new();
                let linked = file
                    .read_to_string(&mut target)
                    .map_err(anyhow::Error::from)
                    .and_then(|_| root.write_link(&rel, Path::new(&target)));
                out.note(&name, linked);
            } else {
                #[cfg(unix)]
                let mode = file.unix_mode();
                #[cfg(not(unix))]
                let mode: Option<u32> = None;

                let parent = rel.parent().unwrap_or(Path::new("")).to_path_buf();
                let leaf = rel.file_name().map(Path::new).unwrap_or(&rel);
                let folder = match opened.take_if(|(path, _)| *path == parent) {
                    Some((_, folder)) => folder,
                    None => root.folder(&parent)?,
                };
                let written =
                    folder.write_dated(leaf, &mut file, MAX_SINGLE_ENTRY_BYTES, mode, modified);
                opened = Some((parent, folder));
                total += out.note(&name, written).unwrap_or(0);
                if total > MAX_TOTAL_EXTRACT_BYTES {
                    return Err(anyhow!("Archive total extracted size exceeds safety limit"));
                }
            }
        }
        apply_dates(&root, &dates);
        out.finish()
    } else if path_str.ends_with(".tar.gz") || path_str.ends_with(".tgz") {
        let tar_gz = File::open(archive_path)?;
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(tar_gz));
        extract_tar_entries(&mut archive, &root, &mut out)?;
        out.finish()
    } else if path_str.ends_with(".tar") {
        let file = File::open(archive_path)?;
        let mut archive = tar::Archive::new(file);
        extract_tar_entries(&mut archive, &root, &mut out)?;
        out.finish()
    } else {
        Err(anyhow!("Unsupported archive format: {:?}", archive_path))
    }
}

#[derive(Default)]
struct Landing {
    seen: HashMap<String, String>,
    missing: Vec<String>,
}

impl Landing {
    fn plain(&mut self, name: &str) -> Option<PathBuf> {
        let parts: Vec<&str> = name
            .split('/')
            .filter(|part| !part.is_empty() && *part != ".")
            .collect();
        if parts.is_empty() {
            return None;
        }
        if parts.iter().all(|part| crate::vfs::is_plain_name(part)) {
            return Some(parts.iter().collect());
        }
        self.missing
            .push(format!("{name} (a name this disk cannot store)"));
        None
    }

    fn clashes(&mut self, root: &SafeRoot, name: &str, rel: &Path) -> bool {
        let key = rel.to_string_lossy().to_lowercase();
        let first = self.seen.entry(key).or_insert_with(|| name.to_string());
        let landed = root
            .resolved_path(rel)
            .is_ok_and(|path| path.symlink_metadata().is_ok());
        if *first == name || !landed {
            return false;
        }
        let first = first.clone();
        self.missing
            .push(format!("{name} (the same name as {first} on this disk)"));
        true
    }

    fn note<T>(&mut self, name: &str, done: Result<T>) -> Option<T> {
        done.map_err(|e| self.missing.push(format!("{name} ({e})")))
            .ok()
    }

    fn finish(self) -> Result<()> {
        if self.missing.is_empty() {
            return Ok(());
        }
        Err(anyhow!("Not extracted: {}", self.missing.join(", ")))
    }
}

fn extract_tar_entries<R: Read>(
    archive: &mut tar::Archive<R>,
    root: &SafeRoot,
    out: &mut Landing,
) -> Result<()> {
    let mut entry_count = 0usize;
    let mut total: u64 = 0;
    let mut dates = HashMap::new();

    for entry_res in archive.entries()? {
        let mut entry = entry_res?;
        entry_count += 1;
        if entry_count > MAX_EXTRACT_ENTRIES {
            return Err(anyhow!(
                "Tar archive exceeds entry count limit ({})",
                MAX_EXTRACT_ENTRIES
            ));
        }

        let entry_type = entry.header().entry_type();
        if entry_type.is_pax_global_extensions() {
            continue;
        }
        let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let Some(rel) = out.plain(&name) else {
            continue;
        };
        if is_finder_folder(&rel, entry_type.is_dir()) {
            continue;
        }
        let link = entry
            .link_name_bytes()
            .map(|target| PathBuf::from(String::from_utf8_lossy(&target).into_owned()))
            .unwrap_or_default();

        if entry_type.is_dir() {
            out.note(&name, root.create_dir_all(&rel).map(drop));
            dates.insert(plain(&rel), tar_modified(&mut entry));
        } else if out.clashes(root, &name, &rel) {
            continue;
        } else if entry_type.is_file() {
            #[cfg(unix)]
            let mode = entry.header().mode().ok().map(|m| m & 0o7777);
            #[cfg(not(unix))]
            let mode: Option<u32> = None;

            let written = root.write_file(&rel, &mut entry, MAX_SINGLE_ENTRY_BYTES, mode);
            total += out.note(&name, written).unwrap_or(0);
            dates.insert(plain(&rel), tar_modified(&mut entry));
            if total > MAX_TOTAL_EXTRACT_BYTES {
                return Err(anyhow!(
                    "Tar archive total extracted size exceeds safety limit"
                ));
            }
        } else if entry_type.is_symlink() {
            out.note(&name, root.write_link(&rel, &link));
        } else if entry_type.is_hard_link() {
            out.note(&name, root.hard_link(&link, &rel));
        } else {
            out.missing.push(format!("{name} (a special file)"));
        }
    }
    apply_dates(root, &dates);
    Ok(())
}

fn is_finder_folder(rel: &Path, is_dir: bool) -> bool {
    let mut names = rel
        .components()
        .filter(|part| matches!(part, Component::Normal(_)))
        .map(|part| part.as_os_str());
    names.next().is_some_and(|top| top == "__MACOSX") && (is_dir || names.next().is_some())
}

fn plain(rel: &Path) -> PathBuf {
    rel.components()
        .filter(|part| *part != Component::CurDir)
        .collect()
}

fn apply_dates(root: &SafeRoot, dates: &HashMap<PathBuf, Option<SystemTime>>) {
    for (rel, time) in dates {
        if let Some(time) = time {
            let _ = root.set_modified(rel, *time);
        }
    }
}

fn dated(options: SimpleFileOptions, path: &Path) -> SimpleFileOptions {
    zip_time(path).map_or(options, |date| options.last_modified_time(date))
}

fn zip_time(path: &Path) -> Option<ZipDate> {
    let modified = fs::metadata(path).and_then(|m| m.modified()).ok()?;
    Some(zip_date(modified, &Local))
}

fn zip_date<Tz: TimeZone>(time: SystemTime, zone: &Tz) -> ZipDate {
    let utc: chrono::DateTime<Utc> = time.into();
    let local = utc
        .with_timezone(zone)
        .naive_local()
        .clamp(first_zip_moment(), last_zip_moment());
    ZipDate::from_date_and_time(
        local.year() as u16,
        local.month() as u8,
        local.day() as u8,
        local.hour() as u8,
        local.minute() as u8,
        local.second() as u8,
    )
    .unwrap_or_default()
}

fn first_zip_moment() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(1980, 1, 1)
        .and_then(|day| day.and_hms_opt(0, 0, 0))
        .expect("1980-01-01 00:00:00 is a valid moment")
}

fn last_zip_moment() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2107, 12, 31)
        .and_then(|day| day.and_hms_opt(23, 59, 58))
        .expect("2107-12-31 23:59:58 is a valid moment")
}

fn zip_modified<R: Read>(file: &ZipFile<'_, R>) -> Option<SystemTime> {
    let exact = file.extra_data_fields().find_map(|field| match field {
        ExtraField::ExtendedTimestamp(ts) => ts.mod_time(),
        _ => None,
    });
    exact.map(exact_time).or_else(|| {
        file.last_modified()
            .filter(|date| *date != ZipDate::default())
            .and_then(|date| dos_modified(date, &Local))
    })
}

fn exact_time(secs: u32) -> SystemTime {
    let signed = secs as i32;
    let delta = Duration::from_secs(u64::from(signed.unsigned_abs()));
    if signed < 0 {
        UNIX_EPOCH - delta
    } else {
        UNIX_EPOCH + delta
    }
}

fn dos_modified<Tz: TimeZone>(date: ZipDate, zone: &Tz) -> Option<SystemTime> {
    let day = NaiveDate::from_ymd_opt(
        i32::from(date.year()),
        u32::from(date.month()),
        u32::from(date.day()),
    )?;
    let moment = day.and_hms_opt(
        u32::from(date.hour()),
        u32::from(date.minute()),
        u32::from(date.second()),
    )?;
    let local = zone.from_local_datetime(&moment).earliest()?;
    Some(local.with_timezone(&Utc).into())
}

fn tar_modified<R: Read>(entry: &mut tar::Entry<'_, R>) -> Option<SystemTime> {
    let pax = pax_modified(entry);
    pax.or_else(|| header_modified(entry.header()))
}

fn pax_modified<R: Read>(entry: &mut tar::Entry<'_, R>) -> Option<SystemTime> {
    let extensions = entry.pax_extensions().ok()??;
    extensions
        .filter_map(Result::ok)
        .filter(|ext| ext.key() == Ok("mtime"))
        .last()
        .and_then(|ext| parse_pax_time(ext.value().ok()?))
}

fn parse_pax_time(text: &str) -> Option<SystemTime> {
    let (whole, fraction) = text.split_once('.').unwrap_or((text, "0"));
    let is_digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if !is_digits(whole) || !is_digits(fraction) {
        return None;
    }
    let secs = whole.parse::<u64>().ok()?;
    let nanos = format!("{:0<9}", &fraction[..fraction.len().min(9)])
        .parse::<u32>()
        .ok()?;
    UNIX_EPOCH.checked_add(Duration::new(secs, nanos))
}

fn header_modified(header: &tar::Header) -> Option<SystemTime> {
    let secs = header.mtime().ok().filter(|secs| *secs != 0)?;
    UNIX_EPOCH.checked_add(Duration::from_secs(secs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;
    use filetime::FileTime;
    use tempfile::tempdir;

    #[test]
    fn test_zip_compress_and_extract() {
        let tmp = tempdir().unwrap();
        let src_dir = tmp.path().join("src");
        fs::create_dir_all(&src_dir).unwrap();
        fs::write(src_dir.join("hello.txt"), b"Hello World").unwrap();
        fs::create_dir_all(src_dir.join("sub")).unwrap();
        fs::write(src_dir.join("sub").join("nested.txt"), b"Nested content").unwrap();

        let zip_path = tmp.path().join("output.zip");
        compress_zip(&[src_dir], &zip_path).unwrap();
        assert!(zip_path.exists());
        assert!(zip_path.metadata().unwrap().len() > 0);

        let out_dir = tmp.path().join("extracted");
        extract_archive(&zip_path, &out_dir).unwrap();

        assert_eq!(
            fs::read(out_dir.join("src").join("hello.txt")).unwrap(),
            b"Hello World"
        );
        assert_eq!(
            fs::read(out_dir.join("src").join("sub").join("nested.txt")).unwrap(),
            b"Nested content"
        );
    }

    #[test]
    fn test_compress_zip_edge_cases() {
        let tmp = tempdir().unwrap();
        let zip_path = tmp.path().join("test.zip");
        assert!(compress_zip(&[], &zip_path).is_err());

        let file = tmp.path().join("single.txt");
        fs::write(&file, b"content").unwrap();
        assert!(compress_zip(&[file], &zip_path).is_ok());
        assert!(zip_path.exists());
    }

    #[test]
    fn test_extract_archive_errors_and_tar() {
        let tmp = tempdir().unwrap();
        let nonexistent = tmp.path().join("missing.zip");
        let dest = tmp.path().join("out");
        assert!(extract_archive(&nonexistent, &dest).is_err());

        let invalid_fmt = tmp.path().join("bad.xyz");
        fs::write(&invalid_fmt, b"invalid").unwrap();
        assert!(extract_archive(&invalid_fmt, &dest).is_err());

        let tar_path = tmp.path().join("test.tar");
        let file = File::create(&tar_path).unwrap();
        let mut builder = tar::Builder::new(file);
        let mut header = tar::Header::new_gnu();
        header.set_size(7);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, "test.txt", &b"tar dir"[..])
            .unwrap();
        builder.finish().unwrap();

        let tar_out = tmp.path().join("tar_out");
        extract_archive(&tar_path, &tar_out).unwrap();
        assert_eq!(fs::read(tar_out.join("test.txt")).unwrap(), b"tar dir");
    }

    const NOON_2021: u64 = 1_625_134_200;

    fn at(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs)
    }

    fn stamp(path: &Path, secs: u64) {
        filetime::set_file_mtime(path, FileTime::from_system_time(at(secs))).unwrap();
    }

    fn mtime(path: &Path) -> SystemTime {
        fs::metadata(path).unwrap().modified().unwrap()
    }

    fn stored(zip_path: &Path, name: &str) -> ZipDate {
        let mut archive = zip::ZipArchive::new(File::open(zip_path).unwrap()).unwrap();
        let date = archive.by_name(name).unwrap().last_modified();
        date.unwrap()
    }

    fn local_dos(secs: i64) -> ZipDate {
        let t = Local.timestamp_opt(secs, 0).single().unwrap().naive_local();
        ZipDate::from_date_and_time(
            t.year() as u16,
            t.month() as u8,
            t.day() as u8,
            t.hour() as u8,
            t.minute() as u8,
            t.second() as u8,
        )
        .unwrap()
    }

    fn photos_tree(root: &Path) -> PathBuf {
        let photos = root.join("photos");
        fs::create_dir_all(photos.join("inner")).unwrap();
        fs::write(photos.join("a.txt"), b"a").unwrap();
        fs::write(photos.join("inner").join("b.txt"), b"b").unwrap();
        stamp(&photos.join("a.txt"), NOON_2021 + 1);
        stamp(&photos.join("inner").join("b.txt"), NOON_2021 - 600);
        stamp(&photos.join("inner"), NOON_2021 - 1200);
        stamp(&photos, NOON_2021 - 3600);
        photos
    }

    fn tar_entry<W: Write>(
        builder: &mut tar::Builder<W>,
        path: &str,
        kind: tar::EntryType,
        secs: u64,
        body: &[u8],
    ) {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(kind);
        header.set_mode(0o644);
        header.set_size(body.len() as u64);
        header.set_mtime(secs);
        header.set_cksum();
        builder.append_data(&mut header, path, body).unwrap();
    }

    #[cfg(unix)]
    fn tar_link<W: Write>(
        builder: &mut tar::Builder<W>,
        path: &str,
        kind: tar::EntryType,
        to: &str,
    ) {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(kind);
        header.set_mode(0o777);
        header.set_size(0);
        builder.append_link(&mut header, path, to).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn extract_names_every_tar_item_it_could_not_write_and_writes_the_rest() {
        let tmp = tempdir().unwrap();
        let tar_path = tmp.path().join("mixed.tar");
        let mut builder = tar::Builder::new(File::create(&tar_path).unwrap());
        let mut global = tar::Header::new_ustar();
        global.set_entry_type(tar::EntryType::XGlobalHeader);
        global.set_size(0);
        global.set_cksum();
        builder
            .append_data(&mut global, "pax_global_header", &b""[..])
            .unwrap();
        for (name, body) in [("./", &b""[..]), ("a.txt", b"a"), ("A.TXT", b"b")] {
            let kind = if body.is_empty() {
                tar::EntryType::Directory
            } else {
                tar::EntryType::Regular
            };
            tar_entry(&mut builder, name, kind, NOON_2021, body);
        }
        tar_entry(&mut builder, "pipe", tar::EntryType::Fifo, NOON_2021, b"");
        tar_link(&mut builder, "same.txt", tar::EntryType::Link, "a.txt");
        tar_link(&mut builder, "lost.txt", tar::EntryType::Link, "gone.txt");
        tar_link(&mut builder, "up.txt", tar::EntryType::Link, "../a.txt");
        tar_link(&mut builder, "short", tar::EntryType::Symlink, "a.txt");
        builder.finish().unwrap();
        drop(builder);

        let out = tmp.path().join("out");
        let error = extract_archive(&tar_path, &out).unwrap_err().to_string();

        let ignores_case = tmp.path().join("MIXED.TAR").exists();
        let clash =
            ["", "A.TXT (the same name as a.txt on this disk), "][usize::from(ignores_case)];
        assert_eq!(fs::read(out.join("a.txt")).unwrap(), b"a");
        assert_eq!(fs::read(out.join("same.txt")).unwrap(), b"a");
        assert_eq!(
            fs::read_link(out.join("short")).unwrap(),
            Path::new("a.txt")
        );
        let head = format!("Not extracted: {clash}pipe (a special file), lost.txt (");
        assert!(error.starts_with(&head), "{error}");
        assert!(error.contains("), up.txt ("), "{error}");
        assert!(!out.join("pipe").exists() && !out.join("lost.txt").exists());
    }

    #[test]
    fn extract_names_a_zip_item_whose_name_cannot_be_stored() {
        let tmp = tempdir().unwrap();
        let zip_path = tmp.path().join("odd.zip");
        let mut writer = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        for name in ["./", "../out.txt", "kept.txt"] {
            writer
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"x").unwrap();
        }
        writer.finish().unwrap();

        let out = tmp.path().join("out");
        let error = extract_archive(&zip_path, &out).unwrap_err().to_string();

        assert_eq!(
            error,
            "Not extracted: ../out.txt (a name this disk cannot store)"
        );
        assert_eq!(fs::read(out.join("kept.txt")).unwrap(), b"x");
        assert!(!tmp.path().join("out.txt").exists());
    }

    fn tar_photos<W: Write>(sink: W, folder_secs: u64, file_secs: u64) -> W {
        let mut builder = tar::Builder::new(sink);
        tar_entry(
            &mut builder,
            "photos/",
            tar::EntryType::Directory,
            folder_secs,
            b"",
        );
        tar_entry(
            &mut builder,
            "photos/a.txt",
            tar::EntryType::Regular,
            file_secs,
            b"a",
        );
        builder.into_inner().unwrap()
    }

    #[test]
    fn compress_stores_the_modified_date_of_each_file_and_folder() {
        let tmp = tempdir().unwrap();
        let photos = photos_tree(tmp.path());
        let zip_path = tmp.path().join("photos.zip");
        compress_zip(&[photos], &zip_path).unwrap();

        assert_eq!(
            stored(&zip_path, "photos/a.txt"),
            local_dos(NOON_2021 as i64)
        );
        assert_eq!(
            stored(&zip_path, "photos/inner/b.txt"),
            local_dos(NOON_2021 as i64 - 600)
        );
        assert_eq!(
            stored(&zip_path, "photos/inner/"),
            local_dos(NOON_2021 as i64 - 1200)
        );
        assert_eq!(
            stored(&zip_path, "photos/"),
            local_dos(NOON_2021 as i64 - 3600)
        );
    }

    #[test]
    fn extract_gives_zip_files_and_nested_folders_their_stored_dates() {
        let tmp = tempdir().unwrap();
        let photos = photos_tree(tmp.path());
        let zip_path = tmp.path().join("photos.zip");
        compress_zip(&[photos], &zip_path).unwrap();

        let out = tmp.path().join("out");
        extract_archive(&zip_path, &out).unwrap();

        assert_eq!(mtime(&out.join("photos/a.txt")), at(NOON_2021));
        assert_eq!(mtime(&out.join("photos/inner/b.txt")), at(NOON_2021 - 600));
        assert_eq!(mtime(&out.join("photos/inner")), at(NOON_2021 - 1200));
        assert_eq!(mtime(&out.join("photos")), at(NOON_2021 - 3600));
    }

    #[test]
    fn extract_uses_the_exact_utc_time_of_a_zip_entry() {
        let tmp = tempdir().unwrap();
        let zip_path = tmp.path().join("exact.zip");
        let mut writer = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        let options = SimpleFileOptions::default()
            .last_modified_time(ZipDate::from_date_and_time(2000, 1, 1, 0, 0, 0).unwrap())
            .with_ntfs_times(0, 0, 0)
            .unwrap()
            .with_extended_timestamp(Some(NOON_2021 as u32 + 1), None, None)
            .unwrap();
        writer.start_file("exact.txt", options).unwrap();
        writer.write_all(b"x").unwrap();
        writer.finish().unwrap();

        let out = tmp.path().join("out");
        extract_archive(&zip_path, &out).unwrap();
        assert_eq!(mtime(&out.join("exact.txt")), at(NOON_2021 + 1));
    }

    #[test]
    fn a_zip_entry_listed_twice_ends_as_its_last_copy_with_its_date() {
        let tmp = tempdir().unwrap();
        let zip_path = tmp.path().join("twice-dated.zip");
        let mut writer = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        for (name, body, secs) in [
            ("dup.txt", "first", NOON_2021),
            ("dxp.txt", "second", NOON_2021 + 60),
        ] {
            let options = SimpleFileOptions::default()
                .with_ntfs_times(0, 0, 0)
                .unwrap()
                .with_extended_timestamp(Some(secs as u32), None, None)
                .unwrap();
            writer.start_file(name, options).unwrap();
            writer.write_all(body.as_bytes()).unwrap();
        }
        writer.finish().unwrap();
        let mut bytes = fs::read(&zip_path).unwrap();
        for start in 0..=bytes.len() - 7 {
            if bytes[start..].starts_with(b"dxp.txt") {
                bytes[start..start + 7].copy_from_slice(b"dup.txt");
            }
        }
        fs::write(&zip_path, bytes).unwrap();

        let out = tmp.path().join("out");
        extract_archive(&zip_path, &out).unwrap();
        assert_eq!(fs::read_to_string(out.join("dup.txt")).unwrap(), "second");
        assert_eq!(mtime(&out.join("dup.txt")), at(NOON_2021 + 60));
    }

    #[test]
    fn extract_reads_an_exact_time_before_1970_as_signed() {
        let tmp = tempdir().unwrap();
        let zip_path = tmp.path().join("old.zip");
        let mut writer = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        let options = SimpleFileOptions::default()
            .with_extended_timestamp(Some((-31_536_000i32) as u32), None, None)
            .unwrap();
        writer.start_file("old.txt", options).unwrap();
        writer.write_all(b"x").unwrap();
        writer.finish().unwrap();

        let out = tmp.path().join("out");
        extract_archive(&zip_path, &out).unwrap();
        assert_eq!(
            mtime(&out.join("old.txt")),
            UNIX_EPOCH - Duration::from_secs(31_536_000)
        );
    }

    #[test]
    fn extract_gives_tar_and_tar_gz_entries_their_dates() {
        let tmp = tempdir().unwrap();
        let tar_path = tmp.path().join("photos.tar");
        let tar_bytes = tar_photos(Vec::new(), NOON_2021 - 3600, NOON_2021);
        fs::write(&tar_path, tar_bytes).unwrap();
        let tgz_path = tmp.path().join("photos.tar.gz");
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let gz_bytes = tar_photos(gz, NOON_2021 - 3600, NOON_2021)
            .finish()
            .unwrap();
        fs::write(&tgz_path, gz_bytes).unwrap();

        let out_tar = tmp.path().join("out_tar");
        extract_archive(&tar_path, &out_tar).unwrap();
        assert_eq!(mtime(&out_tar.join("photos/a.txt")), at(NOON_2021));
        assert_eq!(mtime(&out_tar.join("photos")), at(NOON_2021 - 3600));

        let out_tgz = tmp.path().join("out_tgz");
        extract_archive(&tgz_path, &out_tgz).unwrap();
        assert_eq!(mtime(&out_tgz.join("photos/a.txt")), at(NOON_2021));
        assert_eq!(mtime(&out_tgz.join("photos")), at(NOON_2021 - 3600));
    }

    fn pax_record(key: &str, value: &str) -> Vec<u8> {
        let body = format!(" {key}={value}\n");
        let mut len = body.len();
        loop {
            let next = len.to_string().len() + body.len();
            if next == len {
                break;
            }
            len = next;
        }
        format!("{len}{body}").into_bytes()
    }

    fn tar_pax_header<W: Write>(builder: &mut tar::Builder<W>, records: &[(&str, &str)]) {
        let body: Vec<u8> = records
            .iter()
            .flat_map(|(key, value)| pax_record(key, value))
            .collect();
        let mut header = tar::Header::new_ustar();
        header.set_entry_type(tar::EntryType::XHeader);
        header.set_mode(0o644);
        header.set_size(body.len() as u64);
        header.set_cksum();
        builder
            .append_data(&mut header, "PaxHeader/entry", body.as_slice())
            .unwrap();
    }

    #[test]
    fn extract_gives_tar_entries_the_exact_time_of_their_pax_mtime() {
        let tmp = tempdir().unwrap();
        let tar_path = tmp.path().join("exact.tar");
        let mut builder = tar::Builder::new(Vec::new());
        tar_pax_header(&mut builder, &[("mtime", "1625130000.5")]);
        tar_entry(
            &mut builder,
            "photos/",
            tar::EntryType::Directory,
            NOON_2021 - 3600,
            b"",
        );
        tar_pax_header(&mut builder, &[("mtime", "1625134200.25")]);
        tar_entry(
            &mut builder,
            "photos/a.txt",
            tar::EntryType::Regular,
            NOON_2021 - 600,
            b"a",
        );
        fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();

        let out = tmp.path().join("out");
        extract_archive(&tar_path, &out).unwrap();
        assert_eq!(
            mtime(&out.join("photos/a.txt")),
            UNIX_EPOCH + Duration::new(NOON_2021, 250_000_000)
        );
        assert_eq!(
            mtime(&out.join("photos")),
            UNIX_EPOCH + Duration::new(1_625_130_000, 500_000_000)
        );
    }

    #[test]
    fn a_broken_pax_mtime_falls_back_to_the_header_date() {
        let tmp = tempdir().unwrap();
        let tar_path = tmp.path().join("broken.tar");
        let values = [
            "-1625134200",
            "1625134200.",
            ".5",
            "abc",
            "1625134200.x",
            "99999999999999999999999",
            "18446744073709551615",
        ];
        let mut builder = tar::Builder::new(Vec::new());
        for (i, value) in values.iter().enumerate() {
            tar_pax_header(&mut builder, &[("mtime", value)]);
            tar_entry(
                &mut builder,
                &format!("f{i}.txt"),
                tar::EntryType::Regular,
                NOON_2021,
                b"x",
            );
        }
        fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();

        let out = tmp.path().join("out");
        extract_archive(&tar_path, &out).unwrap();
        for i in 0..values.len() {
            assert_eq!(mtime(&out.join(format!("f{i}.txt"))), at(NOON_2021));
        }
    }

    #[test]
    fn a_later_tar_entry_without_a_date_leaves_the_extraction_time() {
        let tmp = tempdir().unwrap();
        let tar_path = tmp.path().join("twice.tar");
        let mut builder = tar::Builder::new(Vec::new());
        tar_entry(
            &mut builder,
            "a.txt",
            tar::EntryType::Regular,
            NOON_2021,
            b"first",
        );
        tar_entry(
            &mut builder,
            "./a.txt",
            tar::EntryType::Regular,
            0,
            b"second",
        );
        fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();

        let before = SystemTime::now() - Duration::from_secs(2);
        let out = tmp.path().join("out");
        extract_archive(&tar_path, &out).unwrap();
        assert_eq!(fs::read(out.join("a.txt")).unwrap(), b"second");
        assert!(mtime(&out.join("a.txt")) >= before);
    }

    #[test]
    fn a_later_tar_entry_with_a_date_replaces_the_date_of_an_earlier_one() {
        let tmp = tempdir().unwrap();
        let tar_path = tmp.path().join("redated.tar");
        let mut builder = tar::Builder::new(Vec::new());
        tar_entry(
            &mut builder,
            "a.txt",
            tar::EntryType::Regular,
            NOON_2021 - 600,
            b"first",
        );
        tar_entry(
            &mut builder,
            "a.txt",
            tar::EntryType::Regular,
            NOON_2021,
            b"second",
        );
        fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();

        let out = tmp.path().join("out");
        extract_archive(&tar_path, &out).unwrap();
        assert_eq!(mtime(&out.join("a.txt")), at(NOON_2021));
    }

    #[test]
    fn a_later_zip_entry_without_a_date_leaves_the_extraction_time() {
        let tmp = tempdir().unwrap();
        let zip_path = tmp.path().join("twice.zip");
        let mut writer = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        let dated = SimpleFileOptions::default()
            .last_modified_time(ZipDate::from_date_and_time(2021, 7, 1, 12, 0, 0).unwrap());
        writer.start_file("a.txt", dated).unwrap();
        writer.write_all(b"first").unwrap();
        writer
            .start_file("b.txt", SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"second").unwrap();
        writer.finish().unwrap();
        let mut bytes = fs::read(&zip_path).unwrap();
        let names: Vec<usize> = bytes
            .windows(5)
            .enumerate()
            .filter(|(_, name)| *name == b"b.txt")
            .map(|(i, _)| i)
            .collect();
        for i in names {
            bytes[i] = b'a';
        }
        fs::write(&zip_path, bytes).unwrap();

        let before = SystemTime::now() - Duration::from_secs(2);
        let out = tmp.path().join("out");
        extract_archive(&zip_path, &out).unwrap();
        assert_eq!(fs::read(out.join("a.txt")).unwrap(), b"second");
        assert!(mtime(&out.join("a.txt")) >= before);
    }

    #[test]
    fn a_pax_mtime_keeps_its_fraction_to_the_nanosecond() {
        assert_eq!(
            parse_pax_time("1625134200"),
            Some(UNIX_EPOCH + Duration::from_secs(1_625_134_200))
        );
        assert_eq!(
            parse_pax_time("1625134200.5"),
            Some(UNIX_EPOCH + Duration::new(1_625_134_200, 500_000_000))
        );
        assert_eq!(
            parse_pax_time("1625134200.1234567899"),
            Some(UNIX_EPOCH + Duration::new(1_625_134_200, 123_456_789))
        );
        assert_eq!(parse_pax_time("1625134200.1.2"), None);
    }

    #[test]
    fn zip_dates_before_1980_and_after_2107_are_stored_at_the_nearest_date() {
        let tmp = tempdir().unwrap();
        let old = tmp.path().join("old.txt");
        let new = tmp.path().join("new.txt");
        fs::write(&old, b"o").unwrap();
        fs::write(&new, b"n").unwrap();
        stamp(&old, 1_000_000);
        stamp(&new, 4_500_000_000);
        let zip_path = tmp.path().join("range.zip");
        compress_zip(&[old, new], &zip_path).unwrap();

        assert_eq!(
            stored(&zip_path, "old.txt"),
            ZipDate::from_date_and_time(1980, 1, 1, 0, 0, 0).unwrap()
        );
        assert_eq!(
            stored(&zip_path, "new.txt"),
            ZipDate::from_date_and_time(2107, 12, 31, 23, 59, 58).unwrap()
        );
    }

    #[test]
    fn a_zip_entry_dated_1980_and_a_tar_entry_dated_1970_get_the_extraction_time() {
        let tmp = tempdir().unwrap();
        let zip_path = tmp.path().join("nodate.zip");
        let mut writer = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        writer
            .start_file("zip.txt", SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"z").unwrap();
        writer.finish().unwrap();
        let tar_path = tmp.path().join("nodate.tar");
        fs::write(&tar_path, tar_photos(Vec::new(), 0, 0)).unwrap();

        let before = SystemTime::now() - Duration::from_secs(2);
        let out = tmp.path().join("out");
        extract_archive(&zip_path, &out).unwrap();
        extract_archive(&tar_path, &out).unwrap();
        assert!(mtime(&out.join("zip.txt")) >= before);
        assert!(mtime(&out.join("photos/a.txt")) >= before);
        assert!(mtime(&out.join("photos")) >= before);
    }

    #[test]
    fn an_impossible_zip_date_extracts_without_a_date() {
        let tmp = tempdir().unwrap();
        let zip_path = tmp.path().join("bad.zip");
        let mut writer = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        let options = SimpleFileOptions::default()
            .last_modified_time(ZipDate::from_date_and_time(2021, 1, 15, 0, 0, 0).unwrap());
        writer.start_file("bad.txt", options).unwrap();
        writer.write_all(b"x").unwrap();
        writer.finish().unwrap();

        let mut bytes = fs::read(&zip_path).unwrap();
        let central = bytes
            .windows(4)
            .rposition(|w| w == [0x50, 0x4b, 0x01, 0x02])
            .unwrap();
        let feb_31_2021 = 31u16 | (2 << 5) | ((2021 - 1980) << 9);
        bytes[central + 14..central + 16].copy_from_slice(&feb_31_2021.to_le_bytes());
        fs::write(&zip_path, bytes).unwrap();

        let before = SystemTime::now() - Duration::from_secs(2);
        let out = tmp.path().join("out");
        extract_archive(&zip_path, &out).unwrap();
        assert_eq!(fs::read(out.join("bad.txt")).unwrap(), b"x");
        assert!(mtime(&out.join("bad.txt")) >= before);
    }

    #[cfg(unix)]
    #[test]
    fn a_date_that_cannot_be_set_does_not_stop_the_extraction() {
        let tmp = tempdir().unwrap();
        let zip_path = tmp.path().join("locked.zip");
        let mut writer = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        let options = SimpleFileOptions::default().unix_permissions(0o000);
        writer.start_file("locked.txt", options).unwrap();
        writer.write_all(b"x").unwrap();
        writer.finish().unwrap();

        let out = tmp.path().join("out");
        extract_archive(&zip_path, &out).unwrap();
        assert!(out.join("locked.txt").exists());
    }

    #[test]
    fn zip_dates_follow_the_zone_they_are_written_in() {
        let east = FixedOffset::east_opt(5 * 3600).unwrap();
        assert_eq!(
            zip_date(at(NOON_2021), &east),
            ZipDate::from_date_and_time(2021, 7, 1, 15, 10, 0).unwrap()
        );
        assert_eq!(
            zip_date(at(NOON_2021), &Utc),
            ZipDate::from_date_and_time(2021, 7, 1, 10, 10, 0).unwrap()
        );
    }

    #[test]
    fn zip_date_clamps_to_the_range_a_zip_can_store() {
        assert_eq!(
            zip_date(at(0), &Utc),
            ZipDate::from_date_and_time(1980, 1, 1, 0, 0, 0).unwrap()
        );
        assert_eq!(
            zip_date(at(4_500_000_000), &Utc),
            ZipDate::from_date_and_time(2107, 12, 31, 23, 59, 58).unwrap()
        );
    }

    #[test]
    fn zip_time_is_none_for_a_path_without_a_date() {
        assert_eq!(zip_time(Path::new("/no/such/oryn/file")), None);
        assert!(zip_time(Path::new("/")).is_some());
    }

    fn stored_mode(zip_path: &Path, name: &str) -> Option<u32> {
        let mut archive = zip::ZipArchive::new(File::open(zip_path).unwrap()).unwrap();
        let mode = archive.by_name(name).unwrap().unix_mode();
        mode.map(|m| m & 0o777)
    }

    fn zip_names(zip_path: &Path) -> Vec<String> {
        let archive = zip::ZipArchive::new(File::open(zip_path).unwrap()).unwrap();
        let mut names: Vec<String> = archive
            .file_names()
            .map(|n| n.unwrap().into_owned())
            .collect();
        names.sort();
        names
    }

    fn apple_double(path: &Path) {
        fs::write(path, [0x00, 0x05, 0x16, 0x07, 0x00, 0x02]).unwrap();
    }

    fn zip_of(path: &Path, names: &[&str]) {
        let mut writer = zip::ZipWriter::new(File::create(path).unwrap());
        for name in names {
            if name.ends_with('/') {
                writer
                    .add_directory(*name, SimpleFileOptions::default())
                    .unwrap();
            } else {
                writer
                    .start_file(*name, SimpleFileOptions::default())
                    .unwrap();
                writer.write_all(b"x").unwrap();
            }
        }
        writer.finish().unwrap();
    }

    fn tar_of(path: &Path, names: &[&str]) {
        let mut builder = tar::Builder::new(File::create(path).unwrap());
        for name in names {
            let mut header = tar::Header::new_gnu();
            header.set_mode(0o644);
            if name.ends_with('/') {
                header.set_entry_type(tar::EntryType::Directory);
                header.set_size(0);
                header.set_cksum();
                builder.append_data(&mut header, name, &[][..]).unwrap();
            } else {
                header.set_size(1);
                header.set_cksum();
                builder.append_data(&mut header, name, &b"x"[..]).unwrap();
            }
        }
        builder.finish().unwrap();
    }

    #[cfg(unix)]
    fn set_mode(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[cfg(unix)]
    struct Locked {
        path: PathBuf,
        mode: u32,
    }

    #[cfg(unix)]
    impl Locked {
        fn lock(path: &Path) -> Self {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(path).unwrap().permissions().mode();
            set_mode(path, 0);
            Self {
                path: path.to_path_buf(),
                mode,
            }
        }
    }

    #[cfg(unix)]
    impl Drop for Locked {
        fn drop(&mut self) {
            set_mode(&self.path, self.mode);
        }
    }

    #[cfg(unix)]
    #[test]
    fn compress_keeps_the_permission_bits_of_each_file_and_folder() {
        let tmp = tempdir().unwrap();
        let tools = tmp.path().join("tools");
        fs::create_dir_all(tools.join("inner")).unwrap();
        fs::write(tools.join("notes.txt"), b"notes").unwrap();
        fs::write(tools.join("inner").join("run.sh"), b"#!/bin/sh").unwrap();
        set_mode(&tools.join("notes.txt"), 0o640);
        set_mode(&tools.join("inner").join("run.sh"), 0o4751);
        set_mode(&tools.join("inner"), 0o750);
        set_mode(&tools, 0o700);

        let zip_path = tmp.path().join("tools.zip");
        compress_zip(&[tools], &zip_path).unwrap();

        assert_eq!(stored_mode(&zip_path, "tools/notes.txt"), Some(0o640));
        assert_eq!(stored_mode(&zip_path, "tools/inner/run.sh"), Some(0o751));
        assert_eq!(stored_mode(&zip_path, "tools/inner/"), Some(0o750));
        assert_eq!(stored_mode(&zip_path, "tools/"), Some(0o700));
    }

    #[cfg(windows)]
    #[test]
    fn compress_stores_the_fixed_modes_on_windows() {
        let tmp = tempdir().unwrap();
        let tools = tmp.path().join("tools");
        fs::create_dir_all(tools.join("inner")).unwrap();
        fs::write(tools.join("notes.txt"), b"notes").unwrap();
        fs::write(tools.join("inner").join("run.bat"), b"echo").unwrap();

        let zip_path = tmp.path().join("tools.zip");
        compress_zip(&[tools], &zip_path).unwrap();

        assert_eq!(stored_mode(&zip_path, "tools/notes.txt"), Some(0o644));
        assert_eq!(stored_mode(&zip_path, "tools/inner/run.bat"), Some(0o644));
        assert_eq!(stored_mode(&zip_path, "tools/inner/"), Some(0o755));
        assert_eq!(stored_mode(&zip_path, "tools/"), Some(0o755));
    }

    #[cfg(unix)]
    #[test]
    fn compress_fails_for_a_folder_that_cannot_be_read() {
        let tmp = tempdir().unwrap();
        let folder = tmp.path().join("locked-folder");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("a.txt"), b"a").unwrap();
        let _locked = Locked::lock(&folder);

        let zip_path = tmp.path().join("out.zip");
        let err = compress_zip(std::slice::from_ref(&folder), &zip_path).unwrap_err();
        assert!(err.to_string().contains("locked-folder"), "{err}");
        assert!(!zip_path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn compress_fails_for_a_nested_folder_that_cannot_be_read() {
        let tmp = tempdir().unwrap();
        let tree = tmp.path().join("tree");
        fs::create_dir_all(tree.join("secret-folder")).unwrap();
        fs::write(tree.join("a.txt"), b"a").unwrap();
        fs::write(tree.join("secret-folder").join("b.txt"), b"b").unwrap();
        let _locked = Locked::lock(&tree.join("secret-folder"));

        let zip_path = tmp.path().join("out.zip");
        let err = compress_zip(&[tree], &zip_path).unwrap_err();
        assert!(err.to_string().contains("secret-folder"), "{err}");
        assert!(!zip_path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn compress_fails_for_a_file_that_cannot_be_read() {
        let tmp = tempdir().unwrap();
        let file = tmp.path().join("secret.txt");
        fs::write(&file, b"s").unwrap();
        let _locked = Locked::lock(&file);

        let zip_path = tmp.path().join("out.zip");
        let err = compress_zip(&[file], &zip_path).unwrap_err();
        assert!(err.to_string().contains("secret.txt"), "{err}");
        assert!(!zip_path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn compress_fails_for_a_file_inside_a_folder_that_cannot_be_read() {
        let tmp = tempdir().unwrap();
        let tree = tmp.path().join("tree");
        fs::create_dir_all(&tree).unwrap();
        fs::write(tree.join("a.txt"), b"a").unwrap();
        fs::write(tree.join("b.txt"), b"b").unwrap();
        let _locked = Locked::lock(&tree.join("b.txt"));

        let zip_path = tmp.path().join("out.zip");
        let err = compress_zip(&[tree], &zip_path).unwrap_err();
        assert!(err.to_string().contains("b.txt"), "{err}");
        assert!(!zip_path.exists());
    }

    #[cfg(windows)]
    #[test]
    fn compress_fails_for_a_file_held_without_sharing() {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp = tempdir().unwrap();
        let file = tmp.path().join("held.txt");
        fs::write(&file, b"h").unwrap();
        let _held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file)
            .unwrap();

        let zip_path = tmp.path().join("out.zip");
        let err = compress_zip(&[file], &zip_path).unwrap_err();
        assert!(err.to_string().contains("held.txt"), "{err}");
        assert!(!zip_path.exists());
    }

    #[test]
    fn compress_fails_for_a_missing_source_between_two_good_ones() {
        let tmp = tempdir().unwrap();
        let first = tmp.path().join("first.txt");
        let second = tmp.path().join("second.txt");
        let gone = tmp.path().join("gone.txt");
        fs::write(&first, b"1").unwrap();
        fs::write(&second, b"2").unwrap();

        let zip_path = tmp.path().join("out.zip");
        let err = compress_zip(&[first, gone, second], &zip_path).unwrap_err();
        assert!(err.to_string().contains("gone.txt"), "{err}");
        assert!(!zip_path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn compress_fails_for_a_selected_link_whose_target_is_gone() {
        let tmp = tempdir().unwrap();
        let link = tmp.path().join("link.txt");
        std::os::unix::fs::symlink(tmp.path().join("nowhere.txt"), &link).unwrap();

        let zip_path = tmp.path().join("out.zip");
        let err = compress_zip(&[link], &zip_path).unwrap_err();
        assert!(err.to_string().contains("link.txt"), "{err}");
        assert!(!zip_path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn compress_stores_links_inside_a_folder_as_links() {
        let tmp = tempdir().unwrap();
        let tree = tmp.path().join("tree");
        fs::create_dir_all(&tree).unwrap();
        fs::write(tree.join("real.txt"), b"r").unwrap();
        std::os::unix::fs::symlink(tree.join("real.txt"), tree.join("link.txt")).unwrap();

        let zip_path = tmp.path().join("out.zip");
        compress_zip(&[tree], &zip_path).unwrap();
        assert_eq!(
            zip_names(&zip_path),
            ["tree/", "tree/link.txt", "tree/real.txt"]
        );
        let mut archive = zip::ZipArchive::new(File::open(&zip_path).unwrap()).unwrap();
        assert!(archive.by_name("tree/link.txt").unwrap().is_symlink());
    }

    #[test]
    fn entries_are_marked_as_unix_on_every_system() {
        let tmp = tempdir().unwrap();
        let tree = tmp.path().join("tree");
        fs::create_dir_all(tree.join("inner")).unwrap();
        fs::write(tree.join("inner").join("a.txt"), b"a").unwrap();
        let zip_path = tmp.path().join("out.zip");
        compress_zip(&[tree], &zip_path).unwrap();

        let mut archive = zip::ZipArchive::new(File::open(&zip_path).unwrap()).unwrap();
        for name in ["tree/", "tree/inner/", "tree/inner/a.txt"] {
            let system = archive.by_name(name).unwrap().system();
            assert_eq!(system, zip::System::Unix, "{name}");
        }
    }

    #[test]
    fn an_entry_without_permissions_of_its_own_gets_the_fallback_modes() {
        let tmp = tempdir().unwrap();
        let missing = tmp.path().join("no-such-entry");
        let zip_path = tmp.path().join("fallback.zip");
        let mut writer = zip::write::ZipWriter::new(File::create(&zip_path).unwrap());
        writer
            .add_directory("folder/", entry_options(&missing, FOLDER_MODE))
            .unwrap();
        writer
            .start_file("folder/file.txt", entry_options(&missing, FILE_MODE))
            .unwrap();
        writer.write_all(b"f").unwrap();
        writer.finish().unwrap();

        assert_eq!(stored_mode(&zip_path, "folder/file.txt"), Some(0o644));
        assert_eq!(stored_mode(&zip_path, "folder/"), Some(0o755));
    }

    #[test]
    fn non_ascii_names_and_dates_survive_the_unix_marking() {
        let tmp = tempdir().unwrap();
        let folder = tmp.path().join("café");
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("naïve.txt");
        fs::write(&file, b"n").unwrap();
        stamp(&file, NOON_2021);
        stamp(&folder, NOON_2021 - 3600);

        let zip_path = tmp.path().join("out.zip");
        compress_zip(&[folder], &zip_path).unwrap();
        assert_eq!(
            stored(&zip_path, "café/naïve.txt"),
            local_dos(NOON_2021 as i64)
        );
        assert_eq!(
            stored(&zip_path, "café/"),
            local_dos(NOON_2021 as i64 - 3600)
        );
        assert_eq!(stored_mode(&zip_path, "café/naïve.txt"), Some(0o644));
    }

    #[cfg(unix)]
    #[test]
    fn a_backslash_in_a_unix_name_stays_part_of_the_name() {
        let tmp = tempdir().unwrap();
        let tree = tmp.path().join("tree");
        fs::create_dir_all(&tree).unwrap();
        fs::write(tree.join("back\\slash.txt"), b"b").unwrap();
        let zip_path = tmp.path().join("out.zip");
        compress_zip(&[tree], &zip_path).unwrap();
        assert_eq!(zip_names(&zip_path), ["tree/", "tree/back\\slash.txt"]);
    }

    #[test]
    fn compress_leaves_out_ds_store_and_thumbs_db_at_any_depth_in_any_case() {
        let tmp = tempdir().unwrap();
        let tree = tmp.path().join("tree");
        fs::create_dir_all(tree.join("sub")).unwrap();
        fs::write(tree.join(".DS_Store"), b"x").unwrap();
        fs::write(tree.join("Thumbs.db"), b"x").unwrap();
        fs::write(tree.join("sub").join(".ds_store"), b"x").unwrap();
        fs::write(tree.join("sub").join("THUMBS.DB"), b"x").unwrap();
        fs::write(tree.join("sub").join("keep.txt"), b"k").unwrap();
        let zip_path = tmp.path().join("out.zip");
        compress_zip(&[tree], &zip_path).unwrap();
        assert_eq!(
            zip_names(&zip_path),
            ["tree/", "tree/sub/", "tree/sub/keep.txt"]
        );
    }

    #[test]
    fn compress_leaves_out_apple_double_files_and_keeps_other_dot_underscore_files() {
        let tmp = tempdir().unwrap();
        let tree = tmp.path().join("tree");
        fs::create_dir_all(&tree).unwrap();
        apple_double(&tree.join("._photo.jpg"));
        fs::write(tree.join("._note.txt"), b"plain").unwrap();
        fs::write(tree.join("._short"), [0x00]).unwrap();
        fs::write(tree.join("photo.jpg"), b"p").unwrap();
        let zip_path = tmp.path().join("out.zip");
        compress_zip(&[tree], &zip_path).unwrap();
        assert_eq!(
            zip_names(&zip_path),
            ["tree/", "tree/._note.txt", "tree/._short", "tree/photo.jpg"]
        );
    }

    #[test]
    fn compress_stores_system_files_that_are_selected_themselves() {
        let tmp = tempdir().unwrap();
        let ds_store = tmp.path().join(".DS_Store");
        let thumbs = tmp.path().join("Thumbs.db");
        let apple = tmp.path().join("._photo.jpg");
        fs::write(&ds_store, b"x").unwrap();
        fs::write(&thumbs, b"x").unwrap();
        apple_double(&apple);
        let zip_path = tmp.path().join("out.zip");
        compress_zip(&[ds_store, thumbs, apple], &zip_path).unwrap();
        assert_eq!(
            zip_names(&zip_path),
            [".DS_Store", "._photo.jpg", "Thumbs.db"]
        );
    }

    #[test]
    fn a_selected_folder_named_like_a_system_file_keeps_its_files_and_drops_only_the_junk() {
        let tmp = tempdir().unwrap();
        let tree = tmp.path().join("Thumbs.db");
        fs::create_dir_all(tree.join(".DS_Store")).unwrap();
        fs::write(tree.join(".DS_Store").join("inner.txt"), b"i").unwrap();
        fs::write(tree.join("a.txt"), b"a").unwrap();
        apple_double(&tree.join("._x"));
        let zip_path = tmp.path().join("out.zip");
        compress_zip(&[tree], &zip_path).unwrap();
        assert_eq!(
            zip_names(&zip_path),
            [
                "Thumbs.db/",
                "Thumbs.db/.DS_Store/",
                "Thumbs.db/.DS_Store/inner.txt",
                "Thumbs.db/a.txt",
            ]
        );
    }

    #[test]
    fn a_folder_that_holds_only_system_files_stays_in_the_zip() {
        let tmp = tempdir().unwrap();
        let tree = tmp.path().join("tree");
        let empty = tree.join("empty");
        fs::create_dir_all(&empty).unwrap();
        fs::write(empty.join(".DS_Store"), b"x").unwrap();
        fs::write(empty.join("Thumbs.db"), b"x").unwrap();
        apple_double(&empty.join("._x"));
        let zip_path = tmp.path().join("out.zip");
        compress_zip(&[tree], &zip_path).unwrap();
        assert_eq!(zip_names(&zip_path), ["tree/", "tree/empty/"]);
    }

    #[test]
    fn compress_keeps_desktop_ini_and_other_hidden_files() {
        let tmp = tempdir().unwrap();
        let tree = tmp.path().join("tree");
        fs::create_dir_all(&tree).unwrap();
        fs::write(tree.join("desktop.ini"), b"d").unwrap();
        fs::write(tree.join(".hidden"), b"h").unwrap();
        fs::write(tree.join(".gitignore"), b"g").unwrap();
        let zip_path = tmp.path().join("out.zip");
        compress_zip(&[tree], &zip_path).unwrap();
        assert_eq!(
            zip_names(&zip_path),
            [
                "tree/",
                "tree/.gitignore",
                "tree/.hidden",
                "tree/desktop.ini"
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn compress_fails_for_an_apple_double_file_that_cannot_be_read() {
        let tmp = tempdir().unwrap();
        let tree = tmp.path().join("tree");
        fs::create_dir_all(&tree).unwrap();
        let apple = tree.join("._photo.jpg");
        apple_double(&apple);
        let _locked = Locked::lock(&apple);
        let zip_path = tmp.path().join("out.zip");
        assert!(compress_zip(&[tree], &zip_path).is_err());
        assert!(!zip_path.exists());
    }

    #[test]
    fn extract_leaves_out_the_macosx_folder_at_the_top_of_a_zip() {
        let tmp = tempdir().unwrap();
        let zip_path = tmp.path().join("finder.zip");
        zip_of(
            &zip_path,
            &[
                "__MACOSX/",
                "__MACOSX/._a.txt",
                "a.txt",
                "docs/",
                "docs/__MACOSX/x.txt",
            ],
        );
        let out = tmp.path().join("out");
        extract_archive(&zip_path, &out).unwrap();
        assert!(!out.join("__MACOSX").exists());
        assert_eq!(fs::read(out.join("a.txt")).unwrap(), b"x");
        assert_eq!(
            fs::read(out.join("docs").join("__MACOSX").join("x.txt")).unwrap(),
            b"x"
        );
    }

    #[test]
    fn extract_keeps_a_plain_file_named_macosx_at_the_top_of_a_zip() {
        let tmp = tempdir().unwrap();
        let zip_path = tmp.path().join("plain.zip");
        zip_of(&zip_path, &["__MACOSX"]);
        let out = tmp.path().join("out");
        extract_archive(&zip_path, &out).unwrap();
        assert_eq!(fs::read(out.join("__MACOSX")).unwrap(), b"x");
    }

    #[test]
    fn extract_leaves_out_the_macosx_folder_at_the_top_of_a_tar() {
        let tmp = tempdir().unwrap();
        let tar_path = tmp.path().join("finder.tar");
        tar_of(
            &tar_path,
            &[
                "./__MACOSX/",
                "./__MACOSX/._a.txt",
                "./a.txt",
                "docs/__MACOSX/x.txt",
            ],
        );
        let out = tmp.path().join("out");
        extract_archive(&tar_path, &out).unwrap();
        assert!(!out.join("__MACOSX").exists());
        assert_eq!(fs::read(out.join("a.txt")).unwrap(), b"x");
        assert_eq!(
            fs::read(out.join("docs").join("__MACOSX").join("x.txt")).unwrap(),
            b"x"
        );
    }

    fn lock(cipher: Cipher, password: &str) -> ZipLock {
        ZipLock {
            cipher,
            password: password.to_string().into(),
        }
    }

    #[test]
    fn a_locked_zip_hides_its_files_until_its_password_is_known() {
        let _serial = zip_lock::tests::serial();
        let tmp = tempdir().unwrap();
        let src = tmp.path().join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("plan.txt"), b"the plan").unwrap();
        fs::write(src.join("sub").join("deep.txt"), b"deep").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("plan.txt", src.join("link.txt")).unwrap();

        for cipher in [Cipher::Aes256, Cipher::ZipCrypto] {
            let password = zip_lock::tests::made_up();
            let zip_path = tmp.path().join(format!("{cipher:?}.zip"));
            let lock = lock(cipher, &password);
            compress_zip_locked(std::slice::from_ref(&src), &zip_path, Some(&lock)).unwrap();

            let mut archive = zip::ZipArchive::new(File::open(&zip_path).unwrap()).unwrap();
            assert!(archive.by_name("src/plan.txt").is_err());
            let mut found = String::new();
            archive
                .by_name_decrypt("src/plan.txt", password.as_bytes())
                .unwrap()
                .read_to_string(&mut found)
                .unwrap();
            assert_eq!(found, "the plan");
            assert!(zip_lock::needs_password(&zip_path));
            let whole = zip_lock::tests::whole(&zip_path);
            assert!(!zip_lock::unlocks(&whole, &format!("{password}x")).unwrap());

            let shut = tmp.path().join(format!("{cipher:?}-shut"));
            let error = extract_archive(&zip_path, &shut).unwrap_err();
            assert!(error.is::<zip_lock::Locked>());

            zip_lock::remember(&zip_path, &password);
            let out = tmp.path().join(format!("{cipher:?}-out"));
            extract_archive(&zip_path, &out).unwrap();
            assert_eq!(
                fs::read(out.join("src").join("plan.txt")).unwrap(),
                b"the plan"
            );
            assert_eq!(
                fs::read(out.join("src").join("sub").join("deep.txt")).unwrap(),
                b"deep"
            );
            #[cfg(unix)]
            assert_eq!(
                fs::read_link(out.join("src").join("link.txt")).unwrap(),
                Path::new("plan.txt")
            );
            zip_lock::keep_only(&[]);
        }
    }

    #[test]
    fn a_zipcrypto_lock_refuses_an_empty_password_and_leaves_no_zip() {
        let tmp = tempdir().unwrap();
        let file = tmp.path().join("a.txt");
        fs::write(&file, b"a").unwrap();
        let zip_path = tmp.path().join("a.zip");
        let empty = ZipLock {
            cipher: Cipher::ZipCrypto,
            password: String::new().into(),
        };
        let made = compress_zip_locked(&[file], &zip_path, Some(&empty));
        assert!(made.is_err());
        assert!(!zip_path.exists());
    }
}
