use std::fs::{self, File};
use std::io::Write;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::*;

const NOON_2021: u64 = 1_625_134_200;

fn at(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs)
}

fn stamp_file(path: &Path, secs: u64) {
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(at(secs))
        .unwrap();
}

#[cfg(unix)]
fn open_folder(path: &Path) -> File {
    File::open(path).unwrap()
}

#[cfg(windows)]
fn open_folder(path: &Path) -> File {
    use std::os::windows::fs::OpenOptionsExt;
    File::options()
        .access_mode(0x0100)
        .custom_flags(0x0200_0000)
        .open(path)
        .unwrap()
}

fn stamp_folder(path: &Path, secs: u64) {
    open_folder(path).set_modified(at(secs)).unwrap();
}

fn mtime(path: &Path) -> SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

fn write_zip(path: &Path) {
    let mut writer = zip::ZipWriter::new(File::create(path).unwrap());
    let folder = zip::write::SimpleFileOptions::default()
        .with_extended_timestamp(Some(NOON_2021 as u32 - 3600), None, None)
        .unwrap();
    writer.add_directory("docs/", folder).unwrap();
    let file = zip::write::SimpleFileOptions::default()
        .with_extended_timestamp(Some(NOON_2021 as u32), None, None)
        .unwrap();
    writer.start_file("docs/guide.txt", file).unwrap();
    writer.write_all(b"guide").unwrap();
    writer.finish().unwrap();
}

#[gpui_kit::test]
pub(crate) fn compress_keeps_the_date_of_a_file(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    stamp_file(&a.join("notes.txt"), NOON_2021);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "notes.txt");
    send(cx, window, crate::actions::CompressZip);

    let zip_path = a.join("notes.zip");
    assert!(zip_path.is_file());
    let mut archive = zip::ZipArchive::new(File::open(&zip_path).unwrap()).unwrap();
    let stored = archive.by_name("notes.txt").unwrap().last_modified();
    assert_ne!(stored, Some(zip::DateTime::default()));

    let out = tempfile::tempdir().unwrap();
    oryn_core::services::fs_archive::extract_archive(&zip_path, out.path()).unwrap();
    assert_eq!(mtime(&out.path().join("notes.txt")), at(NOON_2021));
}

#[gpui_kit::test]
pub(crate) fn compress_keeps_the_date_of_a_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    fs::create_dir_all(a.join("photos")).unwrap();
    fs::write(a.join("photos").join("pic.txt"), "pic").unwrap();
    stamp_file(&a.join("photos").join("pic.txt"), NOON_2021);
    stamp_folder(&a.join("photos"), NOON_2021 - 3600);
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "photos");
    send(cx, window, crate::actions::CompressZip);

    let zip_path = a.join("photos.zip");
    assert!(zip_path.is_file());
    let out = tempfile::tempdir().unwrap();
    oryn_core::services::fs_archive::extract_archive(&zip_path, out.path()).unwrap();
    assert_eq!(mtime(&out.path().join("photos")), at(NOON_2021 - 3600));
    assert_eq!(
        mtime(&out.path().join("photos").join("pic.txt")),
        at(NOON_2021)
    );
}

#[gpui_kit::test]
pub(crate) fn extract_gives_the_stored_dates_to_zip_files_and_folders(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    write_zip(&a.join("pack.zip"));
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "pack.zip");
    send(cx, window, crate::actions::ExtractHere);

    assert_eq!(
        mtime(&a.join("pack").join("docs").join("guide.txt")),
        at(NOON_2021)
    );
    assert_eq!(mtime(&a.join("pack").join("docs")), at(NOON_2021 - 3600));
}

#[gpui_kit::test]
pub(crate) fn extract_gives_the_stored_dates_to_tar_gz_files_and_folders(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    fs::create_dir_all(a.join("docs")).unwrap();
    fs::write(a.join("docs").join("guide.txt"), "guide").unwrap();
    stamp_file(&a.join("docs").join("guide.txt"), NOON_2021);
    stamp_folder(&a.join("docs"), NOON_2021 - 3600);
    let status = Command::new("tar")
        .arg("-czf")
        .arg(a.join("pack.tar.gz"))
        .arg("-C")
        .arg(&a)
        .arg("docs")
        .status()
        .unwrap();
    assert!(status.success());
    fs::remove_dir_all(a.join("docs")).unwrap();

    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "pack.tar.gz");
    send(cx, window, crate::actions::ExtractHere);

    assert_eq!(
        mtime(&a.join("pack").join("docs").join("guide.txt")),
        at(NOON_2021)
    );
    assert_eq!(mtime(&a.join("pack").join("docs")), at(NOON_2021 - 3600));
}
