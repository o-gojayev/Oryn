use std::fs::{self, File};
use std::io::Write;

use super::*;

fn apple_double(path: &Path) {
    fs::write(path, [0x00, 0x05, 0x16, 0x07, 0x00, 0x02]).unwrap();
}

fn stored_names(zip_path: &Path) -> Vec<String> {
    let archive = zip::ZipArchive::new(File::open(zip_path).unwrap()).unwrap();
    let mut names: Vec<String> = archive
        .file_names()
        .map(|n| n.unwrap().into_owned())
        .collect();
    names.sort();
    names
}

fn only_zip(dir: &Path) -> PathBuf {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "zip"))
        .unwrap()
}

fn zip_with(path: &Path, names: &[&str]) {
    let mut writer = zip::ZipWriter::new(File::create(path).unwrap());
    for name in names {
        if name.ends_with('/') {
            writer
                .add_directory(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
        } else {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"x").unwrap();
        }
    }
    writer.finish().unwrap();
}

#[gpui_kit::test]
pub(crate) fn compress_of_a_folder_leaves_out_ds_store_and_thumbs_db_at_any_depth_in_any_case(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    fs::create_dir_all(a.join("docs").join("sub")).unwrap();
    fs::write(a.join("docs").join("readme.txt"), "r").unwrap();
    fs::write(a.join("docs").join(".DS_Store"), "x").unwrap();
    fs::write(a.join("docs").join("Thumbs.db"), "x").unwrap();
    fs::write(a.join("docs").join("sub").join("thumbs.DB"), "x").unwrap();
    fs::write(a.join("docs").join("sub").join(".ds_store"), "x").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "docs");
    send(cx, window, crate::actions::CompressZip);

    assert_eq!(
        stored_names(&a.join("docs.zip")),
        ["docs/", "docs/readme.txt", "docs/sub/"]
    );
}

#[gpui_kit::test]
pub(crate) fn compress_of_a_folder_leaves_out_apple_double_files_and_keeps_other_dot_underscore_files(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    fs::create_dir_all(a.join("docs")).unwrap();
    apple_double(&a.join("docs").join("._photo.jpg"));
    fs::write(a.join("docs").join("._note.txt"), "plain").unwrap();
    fs::write(a.join("docs").join("photo.jpg"), "p").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "docs");
    send(cx, window, crate::actions::CompressZip);

    assert_eq!(
        stored_names(&a.join("docs.zip")),
        ["docs/", "docs/._note.txt", "docs/photo.jpg"]
    );
}

#[gpui_kit::test]
pub(crate) fn compress_of_a_selected_system_file_stores_it_whatever_its_name(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    apple_double(&a.join("._photo.jpg"));
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "._photo.jpg");
    send(cx, window, crate::actions::CompressZip);

    assert_eq!(stored_names(&only_zip(&a)), ["._photo.jpg"]);
}

#[gpui_kit::test]
pub(crate) fn compress_of_a_folder_with_only_system_files_keeps_the_folder_in_the_zip(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    fs::create_dir_all(a.join("docs").join("empty")).unwrap();
    fs::write(a.join("docs").join("empty").join(".DS_Store"), "x").unwrap();
    fs::write(a.join("docs").join("empty").join("Thumbs.db"), "x").unwrap();
    apple_double(&a.join("docs").join("empty").join("._x"));
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "docs");
    send(cx, window, crate::actions::CompressZip);

    assert_eq!(stored_names(&a.join("docs.zip")), ["docs/", "docs/empty/"]);
}

#[gpui_kit::test]
pub(crate) fn compress_and_extract_keep_desktop_ini_and_other_hidden_files(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    fs::create_dir_all(a.join("docs")).unwrap();
    fs::write(a.join("docs").join("desktop.ini"), "d").unwrap();
    fs::write(a.join("docs").join(".hidden"), "h").unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "docs");
    send(cx, window, crate::actions::CompressZip);
    fs::remove_dir_all(a.join("docs")).unwrap();
    cursor_to(cx, &ws, "docs.zip");
    send(cx, window, crate::actions::ExtractHere);

    let out = a.join("docs").join("docs");
    assert_eq!(fs::read_to_string(out.join("desktop.ini")).unwrap(), "d");
    assert_eq!(fs::read_to_string(out.join(".hidden")).unwrap(), "h");
}

#[gpui_kit::test]
pub(crate) fn extract_of_a_zip_leaves_out_the_macosx_folder_at_its_top(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    zip_with(
        &a.join("photos.zip"),
        &[
            "__MACOSX/",
            "__MACOSX/._a.txt",
            "photos/",
            "photos/a.txt",
            "photos/__MACOSX/x.txt",
        ],
    );
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "photos.zip");
    send(cx, window, crate::actions::ExtractHere);

    let out = a.join("photos");
    assert!(!out.join("__MACOSX").exists());
    assert_eq!(
        fs::read_to_string(out.join("photos").join("a.txt")).unwrap(),
        "x"
    );
    assert!(out.join("photos").join("__MACOSX").join("x.txt").is_file());
}
