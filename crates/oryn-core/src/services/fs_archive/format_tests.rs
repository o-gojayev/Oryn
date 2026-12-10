use super::test_archives::{seven_z, tar_as, Item};
use super::*;
use crate::services::archive_format::{Codec, Format, Level, Packing};
use std::cell::Cell;
use std::time::{Duration, UNIX_EPOCH};
use tempfile::tempdir;

fn tree(root: &Path) -> PathBuf {
    let photos = root.join("photos");
    fs::create_dir_all(photos.join("inner")).unwrap();
    fs::write(photos.join("a.txt"), b"alpha").unwrap();
    fs::write(photos.join("inner").join("b.txt"), vec![7u8; 200_000]).unwrap();
    fs::write(photos.join(".DS_Store"), b"junk").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("a.txt", photos.join("link")).unwrap();
    photos
}

fn same_tree(out: &Path) {
    assert_eq!(fs::read(out.join("photos/a.txt")).unwrap(), b"alpha");
    assert_eq!(
        fs::read(out.join("photos/inner/b.txt")).unwrap(),
        vec![7u8; 200_000]
    );
    assert!(!out.join("photos/.DS_Store").exists());
    #[cfg(unix)]
    assert_eq!(
        fs::read_link(out.join("photos/link")).unwrap(),
        Path::new("a.txt")
    );
}

#[test]
fn every_format_and_level_round_trips_a_folder() {
    let tmp = tempdir().unwrap();
    let photos = tree(tmp.path());
    for format in Format::ALL {
        for level in Level::ALL {
            let target = tmp.path().join(format!("{level:?}{}", format.extension()));
            let packing = Packing { format, level };
            compress_as(std::slice::from_ref(&photos), &target, packing, &|| false).unwrap();
            assert!(kind_of(&target.to_string_lossy()).is_some());

            let out = tmp.path().join(format!("out-{level:?}-{}", format.label()));
            extract_archive(&target, &out).unwrap();
            same_tree(&out);
        }
    }
}

#[cfg(unix)]
#[test]
fn a_tar_keeps_the_modes_and_dates_of_its_files() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempdir().unwrap();
    let photos = tree(tmp.path());
    fs::set_permissions(photos.join("a.txt"), fs::Permissions::from_mode(0o751)).unwrap();
    let when = UNIX_EPOCH + Duration::from_secs(1_625_134_200);
    filetime::set_file_mtime(
        photos.join("a.txt"),
        filetime::FileTime::from_system_time(when),
    )
    .unwrap();
    let target = tmp.path().join("photos.tar.zst");
    let packing = Packing {
        format: Format::TarZst,
        level: Level::Fast,
    };
    compress_as(&[photos], &target, packing, &|| false).unwrap();

    let out = tmp.path().join("out");
    extract_archive(&target, &out).unwrap();
    let meta = fs::metadata(out.join("photos/a.txt")).unwrap();
    assert_eq!(meta.permissions().mode() & 0o777, 0o751);
    assert_eq!(meta.modified().unwrap(), when);
}

#[test]
fn a_smaller_level_makes_a_smaller_archive() {
    let tmp = tempdir().unwrap();
    let words = [
        "copy", "folder", "the", "archive", "moved", "error", "file", "size",
    ];
    let mut seed = 7u64;
    let text: String = (0..120_000)
        .map(|_| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            words[(seed >> 33) as usize % words.len()]
        })
        .collect::<Vec<_>>()
        .join(" ");
    let log = tmp.path().join("log.txt");
    fs::write(&log, text).unwrap();
    for format in [Format::Zip, Format::TarGz, Format::TarXz, Format::TarZst] {
        let size = |level| {
            let target = tmp.path().join(format!("{level:?}{}", format.extension()));
            compress_as(
                std::slice::from_ref(&log),
                &target,
                Packing { format, level },
                &|| false,
            )
            .unwrap();
            fs::metadata(target).unwrap().len()
        };
        let (best, fast) = (size(Level::Best), size(Level::Fast));
        assert!(best < fast, "{format:?} {best} {fast}");
    }
}

#[test]
fn a_cancel_in_the_middle_of_a_file_leaves_no_archive() {
    let tmp = tempdir().unwrap();
    let big = tmp.path().join("big.bin");
    fs::write(&big, vec![7u8; 1024 * 1024]).unwrap();
    for format in Format::ALL {
        let target = tmp.path().join(format!("mid{}", format.extension()));
        let asked = Cell::new(0);
        let cancelled = || {
            asked.set(asked.get() + 1);
            asked.get() > 2
        };
        let packing = Packing {
            format,
            level: Level::Fast,
        };
        let err =
            compress_as(std::slice::from_ref(&big), &target, packing, &cancelled).unwrap_err();
        assert!(err.is::<Cancelled>(), "{format:?}: {err}");
        assert!(!target.exists());
    }
}

#[test]
fn a_cancelled_compress_leaves_no_archive() {
    let tmp = tempdir().unwrap();
    let photos = tree(tmp.path());
    for format in Format::ALL {
        let target = tmp.path().join(format!("cut{}", format.extension()));
        let packing = Packing {
            format,
            level: Level::Fast,
        };
        let err =
            compress_as(std::slice::from_ref(&photos), &target, packing, &|| true).unwrap_err();
        assert!(err.is::<Cancelled>(), "{format:?}: {err}");
        assert!(!target.exists());
    }
}

#[test]
fn a_failed_compress_names_the_missing_source_and_leaves_no_archive() {
    let tmp = tempdir().unwrap();
    let target = tmp.path().join("gone.tar.xz");
    let packing = Packing {
        format: Format::TarXz,
        level: Level::Fast,
    };
    let err = compress_as(&[tmp.path().join("gone")], &target, packing, &|| false)
        .unwrap_err()
        .to_string();
    assert!(err.starts_with("Cannot find"), "{err}");
    assert!(!target.exists());
    assert!(compress_as(&[], &target, packing, &|| false).is_err());
}

#[test]
fn tar_bz2_tar_xz_and_tar_zst_extract_with_their_dates() {
    let tmp = tempdir().unwrap();
    for (codec, name) in [
        (Codec::Bzip2, "a.tar.bz2"),
        (Codec::Xz, "a.txz"),
        (Codec::Zstd, "a.tar.zst"),
        (Codec::Gzip, "a.tgz"),
        (Codec::Plain, "a.tar"),
    ] {
        let path = tmp.path().join(name);
        tar_as(
            &path,
            codec,
            &[
                Item::Dir("docs/"),
                Item::File("docs/a.txt", b"hello"),
                Item::Anti("skipped"),
            ],
        );
        let out = tmp.path().join(format!("out-{name}"));
        extract_archive(&path, &out).unwrap();
        assert_eq!(fs::read(out.join("docs/a.txt")).unwrap(), b"hello");
        assert_eq!(
            fs::metadata(out.join("docs/a.txt"))
                .unwrap()
                .modified()
                .unwrap(),
            UNIX_EPOCH + Duration::from_secs(1_625_134_200)
        );
    }
}

#[test]
fn a_7z_extracts_files_folders_links_and_dates() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("pack.7z");
    seven_z(
        &path,
        &[
            Item::Dir("docs"),
            Item::Dir("empty"),
            Item::File("docs/a.txt", b"hello"),
            Item::File("docs\\b.txt", b"bee"),
            Item::File("top.txt", b""),
            Item::Link("docs/link", "a.txt"),
            Item::File("__MACOSX/docs/._a.txt", b"junk"),
            Item::Anti("gone.txt"),
        ],
    );
    let out = tmp.path().join("out");
    extract_archive(&path, &out).unwrap();
    assert_eq!(fs::read(out.join("docs/a.txt")).unwrap(), b"hello");
    assert_eq!(fs::read(out.join("docs/b.txt")).unwrap(), b"bee");
    assert_eq!(fs::read(out.join("top.txt")).unwrap(), b"");
    assert!(out.join("empty").is_dir());
    assert!(!out.join("__MACOSX").exists());
    assert!(!out.join("gone.txt").exists());
    assert_eq!(
        fs::metadata(out.join("docs/a.txt"))
            .unwrap()
            .modified()
            .unwrap(),
        UNIX_EPOCH + Duration::from_secs(1_625_134_200)
    );
    #[cfg(unix)]
    assert_eq!(
        fs::read_link(out.join("docs/link")).unwrap(),
        Path::new("a.txt")
    );
}

#[test]
fn a_7z_names_items_it_could_not_write_and_keeps_the_rest() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("odd.7z");
    seven_z(
        &path,
        &[
            Item::File("../escape.txt", b"x"),
            Item::File("kept.txt", b"k"),
            Item::File("/abs/rooted.txt", b"r"),
            Item::File("twin", b"1"),
            Item::File("./twin", b"2"),
        ],
    );
    let out = tmp.path().join("out");
    let err = extract_archive(&path, &out).unwrap_err().to_string();
    assert_eq!(
        err,
        "Not extracted: ../escape.txt (a name this disk cannot store), ./twin (the same name as twin on this disk)"
    );
    assert_eq!(fs::read(out.join("twin")).unwrap(), b"1");
    assert!(!tmp.path().join("escape.txt").exists());
    assert_eq!(fs::read(out.join("kept.txt")).unwrap(), b"k");
    assert_eq!(fs::read(out.join("abs/rooted.txt")).unwrap(), b"r");
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_folder_never_carries_a_later_file_outside() {
    let tmp = tempdir().unwrap();
    let outside = tmp.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    let up = outside.to_string_lossy().into_owned();
    let seven = tmp.path().join("evil.7z");
    seven_z(
        &seven,
        &[Item::Link("up", &up), Item::File("up/planted.txt", b"x")],
    );
    let tarred = tmp.path().join("evil.tar.xz");
    tar_as(
        &tarred,
        Codec::Xz,
        &[
            Item::Link("up", "../outside"),
            Item::File("up/planted.txt", b"x"),
        ],
    );
    for archive in [seven, tarred] {
        let out = tmp.path().join("out");
        let err = extract_archive(&archive, &out).unwrap_err().to_string();
        assert_eq!(
            err,
            "Not extracted: up (a link that points outside this folder)"
        );
        assert!(!out.join("up").is_symlink());
        assert!(!outside.join("planted.txt").exists());
        fs::remove_dir_all(&out).unwrap();
    }
}

#[test]
fn a_device_file_in_a_tar_xz_is_named_and_not_made() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("dev.tar.xz");
    let encoder = crate::services::archive_format::tar_encoder(
        Codec::Xz,
        Level::Fast,
        File::create(&path).unwrap(),
    )
    .unwrap();
    let mut builder = tar::Builder::new(encoder);
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Char);
    header.set_size(0);
    header.set_mode(0o666);
    builder.append_data(&mut header, "null", &b""[..]).unwrap();
    builder.into_inner().unwrap().finish().unwrap();

    let out = tmp.path().join("out");
    let err = extract_archive(&path, &out).unwrap_err().to_string();
    assert_eq!(err, "Not extracted: null (a special file)");
    assert!(out.join("null").symlink_metadata().is_err());
}

const BOMB: u64 = 300 * 1024 * 1024;

fn zst_bomb(path: &Path) {
    let encoder = crate::services::archive_format::tar_encoder(
        Codec::Zstd,
        Level::Fast,
        File::create(path).unwrap(),
    )
    .unwrap();
    let mut builder = tar::Builder::new(encoder);
    for name in ["zeros.bin", "after.txt"] {
        let mut header = tar::Header::new_gnu();
        header.set_size(BOMB);
        header.set_mode(0o644);
        builder
            .append_data(&mut header, name, std::io::repeat(0).take(BOMB))
            .unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap();
    assert!(fs::metadata(path).unwrap().len() < 1024 * 1024);
}

fn is_stopped(err: anyhow::Error) {
    let err = err.to_string();
    assert!(
        err.starts_with("Stopped: the archive unpacks to more than"),
        "{err}"
    );
}

#[test]
fn a_tar_zst_or_7z_bomb_stops_and_leaves_no_folder() {
    let tmp = tempdir().unwrap();
    let zst = tmp.path().join("bomb.tar.zst");
    zst_bomb(&zst);
    let seven = tmp.path().join("bomb.7z");
    let zeros = vec![0u8; BOMB as usize];
    seven_z(&seven, &[Item::File("zeros.bin", &zeros)]);
    drop(zeros);
    assert!(fs::metadata(&seven).unwrap().len() < 1024 * 1024);
    for path in [zst, seven] {
        let out = tmp.path().join("out");
        is_stopped(extract_archive(&path, &out).unwrap_err());
        assert!(!out.exists());
    }
}

#[test]
fn browsing_or_copying_out_of_a_bomb_stops_too() {
    use crate::vfs::types::VirtualFileSystem;
    let router = crate::vfs::VfsRouter::new();
    let tmp = tempdir().unwrap();
    let zst = tmp.path().join("bomb.tar.zst");
    zst_bomb(&zst);
    let host = zst.display().to_string();
    is_stopped(router.read_dir(&host).unwrap_err());
    let out = tmp.path().join("after.txt");
    is_stopped(
        router
            .extract_to(&format!("{host}/after.txt"), &out)
            .unwrap_err(),
    );

    let seven = tmp.path().join("bomb.7z");
    let zeros = vec![0u8; BOMB as usize];
    seven_z(
        &seven,
        &[
            Item::File("box/zeros.bin", &zeros),
            Item::File("box/after.txt", b"late"),
        ],
    );
    drop(zeros);
    let host = seven.display().to_string();
    is_stopped(
        router
            .extract_to(&format!("{host}/box/after.txt"), &out)
            .unwrap_err(),
    );
    let copy = tmp.path().join("copy");
    is_stopped(
        router
            .copy_dir_out(&format!("{host}/box"), &copy, true, &|| false)
            .unwrap_err(),
    );
    assert!(!copy.join("after.txt").exists());
}

#[test]
fn a_tar_bz2_keeps_bad_names_and_outward_links_out() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("evil.tar.bz2");
    tar_as(
        &path,
        Codec::Bzip2,
        &[
            Item::File("../escape.txt", b"x"),
            Item::Link("abs", "/etc"),
            Item::Link("sib", "docs/../../x"),
            Item::Link("ok", "docs/a.txt"),
            Item::File("docs/a.txt", b"a"),
        ],
    );
    let out = tmp.path().join("out");
    let err = extract_archive(&path, &out).unwrap_err().to_string();
    assert_eq!(
        err,
        "Not extracted: ../escape.txt (a name this disk cannot store), abs (a link that points outside this folder), sib (a link that points outside this folder)"
    );
    assert!(!tmp.path().join("escape.txt").exists());
    assert_eq!(fs::read(out.join("docs/a.txt")).unwrap(), b"a");
    #[cfg(unix)]
    assert_eq!(fs::read(out.join("ok")).unwrap(), b"a");
}

#[test]
fn a_link_target_counts_its_own_folder() {
    let inside = |rel: &str, target: &str| points_inside(Path::new(rel), Path::new(target));
    assert!(inside("a", "b"));
    assert!(inside("d/a", "../b"));
    assert!(inside("d/a", "./x/../y"));
    assert!(!inside("a", "../b"));
    assert!(!inside("d/a", "../../b"));
    assert!(!inside("a", "x/../../b"));
    assert!(!inside("a", "/etc"));
}

#[test]
fn a_damaged_archive_fails_and_leaves_no_folder() {
    let tmp = tempdir().unwrap();
    for name in ["cut.tar.zst", "cut.tar.xz", "cut.7z"] {
        let path = tmp.path().join(name);
        let body: Vec<u8> = (0..400_000u32).map(|i| (i * 7919 % 251) as u8).collect();
        let items = [Item::File("a.bin", &body), Item::File("b.bin", &body)];
        if name.ends_with(".7z") {
            seven_z(&path, &items);
        } else {
            let codec = if name.ends_with(".zst") {
                Codec::Zstd
            } else {
                Codec::Xz
            };
            tar_as(&path, codec, &items);
        }
        let bytes = fs::read(&path).unwrap();
        let mut damaged = bytes.clone();
        let middle = damaged.len() / 2;
        damaged[middle..middle + 64]
            .iter_mut()
            .for_each(|b| *b ^= 0x5a);
        fs::write(&path, damaged).unwrap();

        let out = tmp.path().join(format!("out-{name}"));
        assert!(extract_archive(&path, &out).is_err(), "{name}");
        assert!(!out.exists(), "{name}");
    }
}

#[test]
fn a_cancel_stops_each_kind_and_removes_its_new_folder() {
    let tmp = tempdir().unwrap();
    let photos = tree(tmp.path());
    let seven = tmp.path().join("pack.7z");
    seven_z(
        &seven,
        &[Item::File("a.txt", b"a"), Item::File("b.txt", b"b")],
    );
    let zip = tmp.path().join("pack.zip");
    compress_zip(std::slice::from_ref(&photos), &zip).unwrap();
    let zst = tmp.path().join("pack.tar.zst");
    let packing = Packing {
        format: Format::TarZst,
        level: Level::Fast,
    };
    compress_as(std::slice::from_ref(&photos), &zst, packing, &|| false).unwrap();

    for archive in [seven, zip, zst] {
        let calls = Cell::new(0);
        let after_one = || {
            calls.set(calls.get() + 1);
            calls.get() > 2
        };
        let out = tmp.path().join("out");
        let err = extract_archive_with(&archive, &out, &after_one).unwrap_err();
        assert!(err.is::<Cancelled>(), "{}: {err}", archive.display());
        assert!(!out.exists());
    }
}

#[test]
fn a_failed_extract_into_a_folder_that_was_there_keeps_the_folder() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("pack.7z");
    seven_z(&path, &[Item::File("a.txt", b"a")]);
    let out = tmp.path().join("out");
    fs::create_dir_all(&out).unwrap();
    fs::write(out.join("mine.txt"), b"mine").unwrap();
    assert!(extract_archive_with(&path, &out, &|| true).is_err());
    assert_eq!(fs::read(out.join("mine.txt")).unwrap(), b"mine");
}

#[test]
fn a_locked_or_fake_7z_gets_a_plain_reason() {
    let tmp = tempdir().unwrap();
    let fake = tmp.path().join("fake.7z");
    fs::write(&fake, b"not a seven zip archive at all").unwrap();
    let err = extract_archive(&fake, &tmp.path().join("out"))
        .unwrap_err()
        .to_string();
    assert_eq!(err, "This file is not a 7z archive, or it is damaged.");

    let locked = tmp.path().join("locked.7z");
    let mut writer = sevenz_rust2::ArchiveWriter::create(&locked).unwrap();
    writer.set_content_methods(vec![
        sevenz_rust2::encoder_options::AesEncoderOptions::new("pw".into()).into(),
        sevenz_rust2::EncoderMethod::LZMA2.into(),
    ]);
    writer
        .push_archive_entry(
            sevenz_rust2::ArchiveEntry::new_file("a.txt"),
            Some(&b"a"[..]),
        )
        .unwrap();
    writer.finish().unwrap();
    let err = extract_archive(&locked, &tmp.path().join("out2"))
        .unwrap_err()
        .to_string();
    assert!(
        err.starts_with("This 7z archive is locked with a password."),
        "{err}"
    );

    let err = sevenz::plain_error(sevenz_rust2::Error::FileNotFound).to_string();
    assert!(err.starts_with("Can't read the 7z archive: "), "{err}");
}

#[cfg(unix)]
#[test]
fn a_link_placed_through_an_earlier_link_is_refused() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("chain.tar.gz");
    tar_as(
        &path,
        Codec::Gzip,
        &[Item::Link("a", "."), Item::Link("a/a/a/x", "../../..")],
    );
    let out = tmp.path().join("out");
    let err = extract_archive(&path, &out).unwrap_err().to_string();
    assert_eq!(
        err,
        "Not extracted: a/a/a/x (a link that points outside this folder)"
    );
    assert!(out.join("a").is_symlink());
    assert!(out.join("x").symlink_metadata().is_err());
}

#[test]
fn a_huge_long_name_header_stops_as_damaged() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("longname.tar.zst");
    let encoder = crate::services::archive_format::tar_encoder(
        Codec::Zstd,
        Level::Fast,
        File::create(&path).unwrap(),
    )
    .unwrap();
    let mut builder = tar::Builder::new(encoder);
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::GNULongName);
    header.set_size(64 * 1024 * 1024);
    builder
        .append_data(
            &mut header,
            "././@LongLink",
            std::io::repeat(b'a').take(64 * 1024 * 1024),
        )
        .unwrap();
    let mut header = tar::Header::new_gnu();
    header.set_size(1);
    builder
        .append_data(&mut header, "short.txt", &b"x"[..])
        .unwrap();
    builder.into_inner().unwrap().finish().unwrap();

    let out = tmp.path().join("out");
    let err = extract_archive(&path, &out).unwrap_err().to_string();
    assert_eq!(
        err,
        "Stopped: the archive is damaged (an item header is too large)"
    );
    assert!(!out.exists());
    let browse = crate::vfs::VfsRouter::new();
    use crate::vfs::types::VirtualFileSystem;
    assert_eq!(
        browse
            .read_dir(&path.display().to_string())
            .unwrap_err()
            .to_string(),
        "Stopped: the archive is damaged (an item header is too large)"
    );
}

#[test]
fn a_7z_link_whose_target_is_not_text_is_named() {
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter};
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("odd-link.7z");
    let mut writer = ArchiveWriter::create(&path).unwrap();
    let mut entry = ArchiveEntry::new_file("odd");
    entry.has_windows_attributes = true;
    entry.windows_attributes = super::test_archives::LINK_ATTRIBUTES;
    writer
        .push_archive_entry(entry, Some(&[0xffu8, 0xfe][..]))
        .unwrap();
    writer.finish().unwrap();
    let out = tmp.path().join("out");
    let err = extract_archive(&path, &out).unwrap_err().to_string();
    assert!(err.starts_with("Not extracted: odd ("), "{err}");
    assert!(out.join("odd").symlink_metadata().is_err());
}

#[cfg(unix)]
#[test]
fn a_link_whose_target_walks_through_an_earlier_link_is_refused() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("through.tar.gz");
    tar_as(
        &path,
        Codec::Gzip,
        &[
            Item::Link("a", "."),
            Item::Link("b", "a/a/../x"),
            Item::Link("c", "a"),
            Item::Dir("d/"),
            Item::Link("d/up", "../c"),
        ],
    );
    let out = tmp.path().join("out");
    let err = extract_archive(&path, &out).unwrap_err().to_string();
    assert_eq!(
        err,
        "Not extracted: b (a link that points outside this folder)"
    );
    assert!(out.join("c").is_symlink());
    assert!(out.join("d/up").is_symlink());
}

#[cfg(unix)]
#[test]
fn a_selected_link_is_packed_as_a_link() {
    let tmp = tempdir().unwrap();
    fs::write(tmp.path().join("actual.txt"), b"real").unwrap();
    let alias = tmp.path().join("alias");
    std::os::unix::fs::symlink("actual.txt", &alias).unwrap();
    let packed = tmp.path().join("alias.tar.gz");
    let packing = Packing {
        format: Format::TarGz,
        level: Level::Fast,
    };
    compress_as(&[alias], &packed, packing, &|| false).unwrap();
    let out = tmp.path().join("out");
    extract_archive(&packed, &out).unwrap();
    assert_eq!(
        fs::read_link(out.join("alias")).unwrap(),
        Path::new("actual.txt")
    );
}

#[test]
fn a_zip_with_too_many_items_writes_nothing() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("many.zip");
    let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for i in 0..=super::guard::MAX_EXTRACT_ENTRIES {
        zip.start_file(format!("{i}"), options).unwrap();
    }
    zip.finish().unwrap();
    let out = tmp.path().join("out");
    fs::create_dir(&out).unwrap();
    let err = extract_archive(&path, &out).unwrap_err().to_string();
    assert_eq!(err, "Stopped: the archive holds more than 50000 items");
    assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
}

fn raw_tar_gz(path: &Path, blocks: &[u8]) {
    use std::io::Write;
    let mut gz =
        flate2::write::GzEncoder::new(File::create(path).unwrap(), flate2::Compression::fast());
    gz.write_all(blocks).unwrap();
    gz.finish().unwrap();
}

#[test]
fn a_tar_item_cut_short_is_not_kept() {
    use crate::vfs::types::VirtualFileSystem;
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("short.tar.gz");
    let mut header = tar::Header::new_gnu();
    header.set_path("cut.txt").unwrap();
    header.set_size(20);
    header.set_mode(0o644);
    header.set_cksum();
    let mut blocks = header.as_bytes().to_vec();
    blocks.push(b'x');
    raw_tar_gz(&path, &blocks);

    let dst = tmp.path().join("cut.txt");
    let err = crate::vfs::VfsRouter::new()
        .extract_to(&format!("{}/cut.txt", path.display()), &dst)
        .unwrap_err();
    assert!(err.to_string().contains("ends inside"), "{err}");
    assert!(!dst.exists());
    let out = tmp.path().join("out");
    assert!(extract_archive(&path, &out).is_err());
    assert!(!out.exists());
}

#[test]
fn a_sparse_tar_item_is_named_and_the_rest_extracts() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("sparse.tar.gz");
    let mut sparse = tar::Header::new_gnu();
    sparse.set_path("holes.bin").unwrap();
    sparse.set_entry_type(tar::EntryType::GNUSparse);
    sparse.set_size(0);
    sparse.as_gnu_mut().unwrap().set_real_size(0);
    sparse.set_mode(0o644);
    sparse.set_cksum();
    let mut plain = tar::Header::new_gnu();
    plain.set_path("kept.txt").unwrap();
    plain.set_size(1);
    plain.set_mode(0o644);
    plain.set_cksum();
    let mut blocks = sparse.as_bytes().to_vec();
    blocks.extend_from_slice(plain.as_bytes());
    blocks.push(b'k');
    blocks.resize(blocks.len() + 511 + 1024, 0);
    raw_tar_gz(&path, &blocks);

    let out = tmp.path().join("out");
    let err = extract_archive(&path, &out).unwrap_err().to_string();
    assert_eq!(err, "Not extracted: holes.bin (a special file)");
    assert_eq!(fs::read(out.join("kept.txt")).unwrap(), b"k");
}
