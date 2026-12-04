#![cfg(unix)]

use std::io::Write;

use super::*;

fn extract(cx: &mut TestAppContext, a: &Path, b: &Path, archive: &str) -> Option<Vec<String>> {
    let (window, ws) = open(cx, a, b);
    cursor_to(cx, &ws, archive);
    send(cx, window, crate::actions::ExtractHere);
    cx.run_until_parked();
    failed_lines(cx, &ws)
}

#[gpui_kit::test]
fn compress_and_extract_keep_the_links_in_a_folder(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    std::fs::create_dir(a.join("docs")).unwrap();
    std::fs::write(a.join("docs/real.txt"), "real").unwrap();
    std::os::unix::fs::symlink("real.txt", a.join("docs/link.txt")).unwrap();
    let (window, ws) = open(cx, &a, &b);
    cursor_to(cx, &ws, "docs");
    send(cx, window, crate::actions::CompressZip);
    std::fs::remove_dir_all(a.join("docs")).unwrap();
    cursor_to(cx, &ws, "docs.zip");
    send(cx, window, crate::actions::ExtractHere);
    cx.run_until_parked();

    let out = a.join("docs/docs");
    assert_eq!(failed_lines(cx, &ws), None);
    assert_eq!(
        std::fs::read_link(out.join("link.txt")).unwrap(),
        Path::new("real.txt")
    );
    assert_eq!(
        std::fs::read_to_string(out.join("link.txt")).unwrap(),
        "real"
    );
}

#[gpui_kit::test]
fn extract_of_a_tar_writes_its_hard_links_and_symlinks(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let src = a.join("src");
    std::fs::create_dir(&src).unwrap();
    std::fs::write(src.join("real.txt"), "real").unwrap();
    std::fs::hard_link(src.join("real.txt"), src.join("hard.txt")).unwrap();
    std::os::unix::fs::symlink("real.txt", src.join("soft.txt")).unwrap();
    let packed = std::process::Command::new("tar")
        .arg("-cf")
        .arg(a.join("pack.tar"))
        .arg("-C")
        .arg(&src)
        .args(["real.txt", "hard.txt", "soft.txt"])
        .status()
        .unwrap();
    assert!(packed.success());

    assert_eq!(extract(cx, &a, &b, "pack.tar"), None);

    let out = a.join("pack");
    assert_eq!(
        std::fs::read_to_string(out.join("hard.txt")).unwrap(),
        "real"
    );
    let inode = |name: &str| {
        std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(out.join(name)).unwrap())
    };
    assert_eq!(inode("hard.txt"), inode("real.txt"));
    assert_eq!(
        std::fs::read_link(out.join("soft.txt")).unwrap(),
        Path::new("real.txt")
    );
}

#[gpui_kit::test]
fn extract_of_names_that_differ_only_in_case_writes_both_or_names_the_one_left_out(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let (_tmp, a, b) = dirs();
    let mut writer = zip::ZipWriter::new(std::fs::File::create(a.join("case.zip")).unwrap());
    for name in ["A.txt", "a.txt", "C:x", "a:b?"] {
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(name.as_bytes()).unwrap();
    }
    writer.finish().unwrap();
    let ignores_case = a.join("NOTES.TXT").exists();

    let failed = extract(cx, &a, &b, "case.zip");

    let out = a.join("case");
    assert_eq!(std::fs::read_to_string(out.join("A.txt")).unwrap(), "A.txt");
    assert_eq!(std::fs::read_to_string(out.join("C:x")).unwrap(), "C:x");
    assert_eq!(std::fs::read_to_string(out.join("a:b?")).unwrap(), "a:b?");
    let expected = ignores_case.then_some("A.txt");
    let named = failed.map(|lines| lines.join(" "));
    assert_eq!(
        named.is_some_and(|text| text.contains("a.txt (the same name as A.txt on this disk)")),
        ignores_case
    );
    assert_eq!(
        std::fs::read_to_string(out.join("a.txt")).unwrap(),
        expected.unwrap_or("a.txt")
    );
}
