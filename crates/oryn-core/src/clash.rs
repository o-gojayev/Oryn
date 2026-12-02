use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::preview::{extension, kind_of, read_text, Kind};
use crate::services::fs_transfer::is_newer;

pub const PREVIEW_LINES: usize = 8;
const PREVIEW_COLUMNS: usize = 120;
const PREVIEW_BYTES: usize = 4096;
const MAX_IMAGE_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Existing,
    Incoming,
    Same,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Preview {
    Text(String),
    Image(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub is_dir: bool,
    pub preview: Option<Preview>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clash {
    pub name: String,
    pub existing: Facts,
    pub incoming: Facts,
    pub newer: Side,
    pub larger: Side,
}

pub fn whole_secs(time: SystemTime) -> Option<SystemTime> {
    let since = time.duration_since(UNIX_EPOCH).ok()?;
    Some(UNIX_EPOCH + Duration::from_secs(since.as_secs()))
}

pub fn compare(name: String, existing: Facts, incoming: Facts) -> Clash {
    let (newer, larger) = if existing.is_dir || incoming.is_dir {
        (Side::Same, Side::Same)
    } else {
        let at = |facts: &Facts| facts.modified.and_then(whole_secs);
        let newer = if is_newer(at(&incoming), at(&existing)) {
            Side::Incoming
        } else if is_newer(at(&existing), at(&incoming)) {
            Side::Existing
        } else {
            Side::Same
        };
        let larger = match incoming.size.cmp(&existing.size) {
            std::cmp::Ordering::Greater => Side::Incoming,
            std::cmp::Ordering::Less => Side::Existing,
            std::cmp::Ordering::Equal => Side::Same,
        };
        (newer, larger)
    };
    Clash {
        name,
        existing,
        incoming,
        newer,
        larger,
    }
}

pub fn text_head(path: &Path, lines: usize) -> Option<String> {
    if !matches!(kind_of(path), Kind::Text | Kind::Code(_) | Kind::Markdown) {
        return None;
    }
    let (text, _) = read_text(path, PREVIEW_BYTES).ok()?;
    let head: Vec<String> = text
        .lines()
        .take(lines)
        .map(|line| line.chars().take(PREVIEW_COLUMNS).collect())
        .collect();
    Some(head.join("\n")).filter(|head| !head.is_empty())
}

fn preview_of(path: &Path, size: u64) -> Option<Preview> {
    let raster = matches!(
        extension(path).as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
    );
    if raster && size < MAX_IMAGE_BYTES {
        return Some(Preview::Image(path.to_path_buf()));
    }
    text_head(path, PREVIEW_LINES).map(Preview::Text)
}

pub fn facts_of(path: &Path, with_preview: bool) -> Option<Facts> {
    let meta = fs::metadata(path)
        .or_else(|_| fs::symlink_metadata(path))
        .ok()?;
    let is_dir = meta.is_dir();
    let size = if is_dir { 0 } else { meta.len() };
    Some(Facts {
        size,
        modified: meta.modified().ok(),
        is_dir,
        preview: if with_preview && !is_dir {
            preview_of(path, size)
        } else {
            None
        },
    })
}

pub fn local(sources: &[PathBuf], dest_dir: &Path) -> Vec<Clash> {
    let clashing: Vec<(String, &PathBuf)> = sources
        .iter()
        .filter_map(|src| {
            let name = src.file_name()?.to_string_lossy().into_owned();
            dest_dir
                .join(&name)
                .symlink_metadata()
                .is_ok()
                .then_some((name, src))
        })
        .collect();
    let single = clashing.len() == 1;
    clashing
        .into_iter()
        .filter_map(|(name, src)| {
            let existing = facts_of(&dest_dir.join(&name), single)?;
            let incoming = facts_of(src, single)?;
            Some(compare(name, existing, incoming))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: u64) -> Option<SystemTime> {
        Some(UNIX_EPOCH + Duration::from_secs(secs))
    }

    fn file(size: u64, secs: u64) -> Facts {
        Facts {
            size,
            modified: at(secs),
            is_dir: false,
            preview: None,
        }
    }

    fn stamp(path: &Path, secs: i64) {
        filetime::set_file_mtime(path, filetime::FileTime::from_unix_time(secs, 0)).unwrap();
    }

    #[test]
    fn the_newer_and_the_larger_file_are_marked() {
        let clash = compare("a".into(), file(10, 100), file(20, 200));
        assert_eq!(
            (clash.newer, clash.larger),
            (Side::Incoming, Side::Incoming)
        );

        let clash = compare("a".into(), file(30, 300), file(20, 200));
        assert_eq!(
            (clash.newer, clash.larger),
            (Side::Existing, Side::Existing)
        );

        let clash = compare("a".into(), file(30, 100), file(20, 200));
        assert_eq!(
            (clash.newer, clash.larger),
            (Side::Incoming, Side::Existing)
        );
    }

    #[test]
    fn equal_files_are_marked_on_neither_side() {
        let clash = compare("a".into(), file(10, 100), file(10, 100));
        assert_eq!((clash.newer, clash.larger), (Side::Same, Side::Same));
    }

    #[test]
    fn a_gap_under_a_second_is_not_newer() {
        let mut fresh = file(10, 100);
        fresh.modified = Some(UNIX_EPOCH + Duration::from_millis(100_900));
        assert_eq!(compare("a".into(), file(10, 100), fresh).newer, Side::Same);
    }

    #[test]
    fn a_missing_time_marks_no_side_as_newer() {
        let mut unknown = file(10, 100);
        unknown.modified = None;
        assert_eq!(
            compare("a".into(), unknown, file(10, 100)).newer,
            Side::Same
        );
    }

    #[test]
    fn folders_are_never_marked() {
        let mut folder = file(0, 500);
        folder.is_dir = true;
        let clash = compare("a".into(), folder, file(99, 100));
        assert_eq!((clash.newer, clash.larger), (Side::Same, Side::Same));
    }

    #[test]
    fn whole_secs_drops_the_fraction_and_rejects_times_before_1970() {
        let time = UNIX_EPOCH + Duration::from_millis(5_900);
        assert_eq!(whole_secs(time), at(5));
        assert_eq!(whole_secs(UNIX_EPOCH - Duration::from_secs(1)), None);
    }

    #[test]
    fn text_head_keeps_the_first_lines_and_cuts_long_ones() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a.txt");
        let body: Vec<String> = (1..=20).map(|n| format!("line {n}")).collect();
        fs::write(&path, format!("{}\n{}", "x".repeat(300), body.join("\n"))).unwrap();

        let head = text_head(&path, 3).unwrap();
        let lines: Vec<&str> = head.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].len(), PREVIEW_COLUMNS);
        assert_eq!(lines[2], "line 2");
    }

    #[test]
    fn text_head_skips_binary_and_empty_files() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("a.bin");
        fs::write(&bin, [0u8, 1, 2, 0]).unwrap();
        let empty = tmp.path().join("b.txt");
        fs::write(&empty, "").unwrap();
        assert_eq!(text_head(&bin, 8), None);
        assert_eq!(text_head(&empty, 8), None);
        assert_eq!(text_head(&tmp.path().join("missing.txt"), 8), None);
    }

    #[test]
    fn facts_describe_files_folders_and_previews() {
        let tmp = tempfile::tempdir().unwrap();
        let txt = tmp.path().join("a.txt");
        fs::write(&txt, "one\ntwo\n").unwrap();
        stamp(&txt, 1_000);
        let png = tmp.path().join("p.png");
        fs::write(&png, [1u8, 2, 3]).unwrap();
        let folder = tmp.path().join("dir");
        fs::create_dir(&folder).unwrap();

        let text = facts_of(&txt, true).unwrap();
        assert_eq!(text.size, 8);
        assert_eq!(text.modified, at(1_000));
        assert_eq!(text.preview, Some(Preview::Text("one\ntwo".into())));
        assert_eq!(facts_of(&txt, false).unwrap().preview, None);
        assert_eq!(
            facts_of(&png, true).unwrap().preview,
            Some(Preview::Image(png.clone()))
        );
        let dir = facts_of(&folder, true).unwrap();
        assert!(dir.is_dir);
        assert_eq!((dir.size, dir.preview), (0, None));
        assert_eq!(facts_of(&tmp.path().join("missing"), true), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_broken_link_still_has_facts() {
        let tmp = tempfile::tempdir().unwrap();
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink("nowhere", &link).unwrap();
        assert!(facts_of(&link, true).is_some());
    }

    #[test]
    fn local_lists_only_clashing_names_with_both_sides() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        for (dir, name, body, secs) in [
            (&src, "a.txt", "incoming!", 2_000),
            (&dst, "a.txt", "old", 1_000),
            (&src, "b.txt", "x", 1),
            (&src, "c.txt", "y", 1),
            (&dst, "c.txt", "yy", 2),
        ] {
            fs::write(dir.join(name), body).unwrap();
            stamp(&dir.join(name), secs);
        }
        let sources = vec![src.join("a.txt"), src.join("b.txt"), src.join("c.txt")];

        let both = local(&sources, &dst);
        assert_eq!(both.len(), 2);
        assert_eq!(both[0].name, "a.txt");
        assert_eq!(both[0].newer, Side::Incoming);
        assert_eq!(both[0].larger, Side::Incoming);
        assert_eq!(both[0].existing.size, 3);
        assert_eq!(both[0].incoming.preview, None);
        assert_eq!(both[1].newer, Side::Existing);

        fs::remove_file(dst.join("c.txt")).unwrap();
        let one = local(&sources, &dst);
        assert_eq!(one.len(), 1);
        assert_eq!(
            one[0].incoming.preview,
            Some(Preview::Text("incoming!".into()))
        );
        assert_eq!(one[0].existing.preview, Some(Preview::Text("old".into())));
    }

    #[test]
    fn local_skips_a_source_that_vanished() {
        let tmp = tempfile::tempdir().unwrap();
        let dst = tmp.path().join("dst");
        fs::create_dir_all(&dst).unwrap();
        fs::write(dst.join("gone.txt"), "x").unwrap();
        assert!(local(&[tmp.path().join("gone.txt")], &dst).is_empty());
    }

    #[test]
    fn local_ignores_a_source_without_a_name() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(local(&[PathBuf::from("/")], tmp.path()).is_empty());
    }
}
