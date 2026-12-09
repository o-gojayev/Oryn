use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde_json::json;
use sha2::{Digest, Sha256};

use crate::batch::BatchReport;
use crate::format::{fmt_count, plural};
use crate::fs_safe::free_work_name;
use crate::no_replace::rename_to_free_name;
use crate::services::fs_transfer::sink::ProgressSink;
use crate::ui::rename::numbered_name;

const FAT32: u64 = u32::MAX as u64;
const MAX_PARTS: u64 = 9_999;
const BUF: usize = 1 << 20;
const SIZE_HINT: &str = "Type a size like 700 MB, 1.5 GB or FAT32.";
pub const FIRST_PART: &str = "Select the first part, the one that ends in .001.";

fn parse_size(text: &str) -> Result<u64, String> {
    let text = text.trim();
    if text.eq_ignore_ascii_case("fat32") {
        return Ok(FAT32);
    }
    let end = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(end);
    let scale: u64 = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "k" | "kb" | "kib" => 1 << 10,
        "m" | "mb" | "mib" => 1 << 20,
        "g" | "gb" | "gib" => 1 << 30,
        _ => return Err(SIZE_HINT.into()),
    };
    let number: f64 = number.parse().map_err(|_| SIZE_HINT.to_string())?;
    Ok((number * scale as f64) as u64)
}

fn part_count(len: u64, size: u64) -> Result<u64, String> {
    if size == 0 {
        return Err("A part must be at least 1 byte.".into());
    }
    let count = len.div_ceil(size).max(1);
    if count > MAX_PARTS {
        return Err(format!(
            "That makes {} parts, and the most is {}. Pick a bigger size.",
            fmt_count(count as usize),
            fmt_count(MAX_PARTS as usize)
        ));
    }
    Ok(count)
}

fn part_name(name: &str, index: u64, width: usize) -> String {
    format!("{name}.{index:0width$}")
}

fn part_names(name: &str, count: u64) -> Vec<String> {
    let width = count.to_string().len().max(3);
    (1..=count).map(|i| part_name(name, i, width)).collect()
}

fn sum_name(name: &str) -> String {
    format!("{name}.sha256")
}

fn planned(len: u64, size: u64, dir: &Path, name: &str) -> Result<Vec<String>, String> {
    let parts = part_names(name, part_count(len, size)?);
    let sum = sum_name(name);
    let taken = parts
        .iter()
        .chain([&sum])
        .find(|n| dir.join(n).symlink_metadata().is_ok());
    if let Some(taken) = taken {
        return Err(format!("\u{201c}{taken}\u{201d} is already there."));
    }
    Ok(parts)
}

pub fn plan(src: &Path, dir: &Path, size: &str) -> Result<u64, String> {
    let size = parse_size(size)?;
    let len = fs::metadata(src).map_err(|e| e.to_string())?.len();
    planned(len, size, dir, &name_of(src))?;
    Ok(size)
}

pub fn writable(dir: &Path) -> bool {
    fs::metadata(dir).is_ok_and(|m| m.is_dir()) && can_write(dir)
}

#[cfg(unix)]
fn can_write(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(dir.as_os_str().as_bytes())
        .is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::W_OK) } == 0)
}

#[cfg(not(unix))]
fn can_write(dir: &Path) -> bool {
    fs::metadata(dir).is_ok_and(|m| !m.permissions().readonly())
}

pub fn split(src: &Path, dir: &Path, size: u64, sink: &dyn ProgressSink) -> BatchReport {
    let name = name_of(src);
    let mut made = Vec::new();
    let result = write_parts(src, dir, size, &name, sink, &mut made);
    match result {
        Ok(count) => noted(format!(
            "Split \u{201c}{name}\u{201d} into {}.",
            plural(count, "part")
        )),
        Err(e) => {
            for path in &made {
                let _ = fs::remove_file(path);
            }
            ended(&name, "split", e, sink)
        }
    }
}

fn write_parts(
    src: &Path,
    dir: &Path,
    size: u64,
    name: &str,
    sink: &dyn ProgressSink,
    made: &mut Vec<PathBuf>,
) -> io::Result<usize> {
    let mut input = File::open(src)?;
    let len = input.metadata()?.len();
    let parts = planned(len, size, dir, name).map_err(io::Error::other)?;
    sink.emit(json!({"type": "start", "files": 1, "bytes": len}));
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; BUF];
    let mut done = 0u64;
    for part in &parts {
        let mut out = create(&dir.join(part), made)?;
        let mut left = size.min(len - done);
        while left > 0 {
            let want = left.min(BUF as u64) as usize;
            let read = next(&mut input, &mut buf[..want], sink)?;
            if read == 0 {
                return Err(io::Error::other("The file got shorter while it was split."));
            }
            hasher.update(&buf[..read]);
            out.write_all(&buf[..read])?;
            left -= read as u64;
            done += read as u64;
            sink.emit(json!({"type": "file", "path": name, "bytes": done, "total": len}));
        }
    }
    let line = format!("{}  {name}\n", hex::encode(hasher.finalize()));
    create(&dir.join(sum_name(name)), made)?.write_all(line.as_bytes())?;
    sink.emit(json!({"type": "done", "path": name}));
    Ok(parts.len())
}

fn create(path: &Path, made: &mut Vec<PathBuf>) -> io::Result<File> {
    let file = OpenOptions::new().write(true).create_new(true).open(path)?;
    made.push(path.to_path_buf());
    Ok(file)
}

fn next(input: &mut File, buf: &mut [u8], sink: &dyn ProgressSink) -> io::Result<usize> {
    sink.wait_if_paused();
    if sink.is_aborted() {
        return Err(io::Error::other("cancelled"));
    }
    input.read(buf)
}

fn listed_sum(path: &Path, name: &str) -> Option<String> {
    fs::read_to_string(path).ok()?.lines().find_map(|line| {
        let (hex, file) = line.split_once(' ')?;
        let file = file.strip_prefix([' ', '*'])?;
        (file == name).then(|| hex.to_ascii_lowercase())
    })
}

pub fn first_part(name: &str) -> Option<&str> {
    let (stem, digits) = name.rsplit_once('.')?;
    let first = digits.len() >= 3
        && digits.bytes().all(|b| b.is_ascii_digit())
        && digits.trim_start_matches('0') == "1";
    (first && !stem.is_empty()).then_some(stem)
}

pub fn parts_of(first: &Path) -> Result<Vec<PathBuf>, String> {
    let file = name_of(first);
    let stem = first_part(&file).ok_or(FIRST_PART)?;
    let width = file.len() - stem.len() - 1;
    let dir = first.parent().unwrap_or(Path::new(""));
    let numbers: HashSet<u64> = fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .filter_map(|e| part_number(&e.file_name().to_string_lossy(), stem, width))
        .collect();
    let last = numbers.iter().copied().max().unwrap_or(1);
    (1..=last)
        .map(|n| {
            let part = part_name(stem, n, width);
            if numbers.contains(&n) {
                Ok(dir.join(part))
            } else {
                Err(format!(
                    "\u{201c}{part}\u{201d} is missing, so the parts can't be joined."
                ))
            }
        })
        .collect()
}

fn part_number(name: &str, stem: &str, width: usize) -> Option<u64> {
    let digits = name.strip_prefix(stem)?.strip_prefix('.')?;
    let n: u64 = digits.parse().ok()?;
    (format!("{n:0width$}") == digits).then_some(n)
}

pub fn join(first: &Path, dir: &Path, sink: &dyn ProgressSink) -> BatchReport {
    let file = name_of(first);
    let name = first_part(&file).unwrap_or(&file);
    let taken = |work: &str| dir.join(work).symlink_metadata().is_ok();
    let work = dir.join(free_work_name(name, "oryn-part", taken));
    match join_parts(first, name, dir, &work, sink) {
        Ok(note) => noted(note),
        Err(e) => {
            let _ = fs::remove_file(&work);
            ended(name, "join", e, sink)
        }
    }
}

fn join_parts(
    first: &Path,
    name: &str,
    dir: &Path,
    work: &Path,
    sink: &dyn ProgressSink,
) -> io::Result<String> {
    let parts = parts_of(first).map_err(io::Error::other)?;
    let total: u64 = parts
        .iter()
        .filter_map(|p| fs::metadata(p).ok())
        .map(|m| m.len())
        .sum();
    let mut out = OpenOptions::new().write(true).create_new(true).open(work)?;
    sink.emit(json!({"type": "start", "files": 1, "bytes": total}));
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; BUF];
    let mut done = 0u64;
    for part in &parts {
        let mut input = File::open(part)?;
        loop {
            let read = next(&mut input, &mut buf, sink)?;
            if read == 0 {
                break;
            }
            hasher.update(&buf[..read]);
            out.write_all(&buf[..read])?;
            done += read as u64;
            sink.emit(json!({"type": "file", "path": name, "bytes": done, "total": total}));
        }
    }
    drop(out);
    let sum = sum_name(name);
    let expected = listed_sum(&first.with_file_name(&sum), name);
    if expected
        .as_ref()
        .is_some_and(|e| *e != hex::encode(hasher.finalize()))
    {
        return Err(io::Error::other(format!(
            "It doesn't match \u{201c}{sum}\u{201d}, so it wasn't kept. A part may be damaged or missing."
        )));
    }
    let target = free_target(dir, name);
    rename_to_free_name(work, &target)?;
    sink.emit(json!({"type": "done", "path": name}));
    let check = match expected {
        Some(_) => format!("It matches \u{201c}{sum}\u{201d}."),
        None => "There was no checksum to check it against.".into(),
    };
    Ok(format!(
        "Joined {} into \u{201c}{}\u{201d}. {check}",
        plural(parts.len(), "part"),
        name_of(&target)
    ))
}

fn free_target(dir: &Path, name: &str) -> PathBuf {
    let taken = |n: &str| dir.join(n).symlink_metadata().is_ok();
    dir.join(if taken(name) {
        numbered_name(name, false, taken)
    } else {
        name.to_string()
    })
}

fn noted(note: String) -> BatchReport {
    BatchReport {
        done: 1,
        note: Some(note),
        ..BatchReport::default()
    }
}

fn ended(name: &str, verb: &str, e: io::Error, sink: &dyn ProgressSink) -> BatchReport {
    if sink.is_aborted() {
        return BatchReport {
            cancelled: true,
            note: Some("Cancelled. Nothing was kept.".into()),
            ..BatchReport::default()
        };
    }
    BatchReport {
        failed: vec![(name.to_string(), e.to_string())],
        note: Some(format!("Couldn't {verb} \u{201c}{name}\u{201d}.")),
        ..BatchReport::default()
    }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use serde_json::Value;

    use super::*;
    use crate::batch::{BatchKind, Progress};

    struct OnFile<F: Fn() + Send + Sync>(F);

    impl<F: Fn() + Send + Sync> ProgressSink for OnFile<F> {
        fn emit(&self, payload: Value) {
            if payload["type"] == "file" {
                (self.0)();
            }
        }

        fn is_aborted(&self) -> bool {
            false
        }
    }

    #[derive(Default)]
    struct CancelOnFile(AtomicBool);

    impl ProgressSink for CancelOnFile {
        fn emit(&self, payload: Value) {
            if payload["type"] == "file" {
                self.0.store(true, Ordering::Relaxed);
            }
        }

        fn is_aborted(&self) -> bool {
            self.0.load(Ordering::Relaxed)
        }
    }

    fn bytes(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 7 % 251) as u8).collect()
    }

    fn setup(len: usize) -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("data.bin");
        fs::write(&src, bytes(len)).unwrap();
        let out = tmp.path().join("out");
        let back = tmp.path().join("back");
        fs::create_dir(&out).unwrap();
        fs::create_dir(&back).unwrap();
        (tmp, src, out, back)
    }

    fn sizes(dir: &Path) -> String {
        let mut found: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| {
                let len = e.metadata().unwrap().len();
                format!("{}={len}", e.file_name().to_string_lossy())
            })
            .collect();
        found.sort();
        found.join(" ")
    }

    fn text(report: &BatchReport) -> String {
        report.summary(BatchKind::Copy)
    }

    fn failure(report: &BatchReport) -> &str {
        &report.failed[0].1
    }

    fn split_in_thousands(src: &Path, out: &Path) {
        assert!(split(src, out, 1000, &Progress::default())
            .failed
            .is_empty());
    }

    #[test]
    fn sizes_read_with_units_and_fat32() {
        assert_eq!(parse_size("4096"), Ok(4096));
        assert_eq!(parse_size("10 MB"), Ok(10 << 20));
        assert_eq!(parse_size("700mb"), Ok(700 << 20));
        assert_eq!(parse_size(" 1.5 GB "), Ok(3 << 29));
        assert_eq!(parse_size("2 KiB"), Ok(2048));
        assert_eq!(parse_size("3k"), Ok(3072));
        assert_eq!(parse_size("1 b"), Ok(1));
        assert_eq!(parse_size("fat32"), Ok(4 * (1 << 30) - 1));
        for bad in ["", "ten MB", "5 TB", "-1 MB", "1.2.3"] {
            assert_eq!(parse_size(bad), Err(SIZE_HINT.to_string()), "{bad}");
        }
    }

    #[test]
    fn a_part_is_at_least_one_byte_and_there_are_at_most_9999_parts() {
        let tiny = "A part must be at least 1 byte.".to_string();
        assert_eq!(part_count(10, 0), Err(tiny.clone()));
        assert_eq!(parse_size("0.4").and_then(|s| part_count(10, s)), Err(tiny));
        assert_eq!(part_count(0, 10), Ok(1));
        assert_eq!(part_count(FAT32 + 1, FAT32), Ok(2));
        assert_eq!(part_count(9_999, 1), Ok(9_999));
        assert_eq!(
            part_count(10_000, 1),
            Err("That makes 10,000 parts, and the most is 9,999. Pick a bigger size.".into())
        );
    }

    #[test]
    fn part_names_have_three_digits_and_grow_when_more_are_needed() {
        assert_eq!(part_names("a.iso", 2), ["a.iso.001", "a.iso.002"]);
        let many = part_names("a.iso", 1000);
        assert_eq!(
            (many[0].as_str(), many[999].as_str()),
            ("a.iso.0001", "a.iso.1000")
        );
    }

    #[test]
    fn an_even_size_makes_equal_parts_and_a_gnu_checksum_line() {
        let (_tmp, src, out, _) = setup(3000);
        let report = split(&src, &out, 1000, &Progress::default());
        assert_eq!(
            text(&report),
            "Split \u{201c}data.bin\u{201d} into 3 parts."
        );
        assert_eq!(
            sizes(&out),
            "data.bin.001=1000 data.bin.002=1000 data.bin.003=1000 data.bin.sha256=75"
        );
        assert_eq!(
            fs::read_to_string(out.join("data.bin.sha256")).unwrap(),
            format!("{}  data.bin\n", hex::encode(Sha256::digest(bytes(3000))))
        );
    }

    #[test]
    fn an_uneven_size_leaves_a_short_last_part() {
        let (_tmp, src, out, _) = setup(2500);
        split_in_thousands(&src, &out);
        assert_eq!(
            sizes(&out),
            "data.bin.001=1000 data.bin.002=1000 data.bin.003=500 data.bin.sha256=75"
        );
    }

    #[test]
    fn an_empty_file_makes_one_empty_part_that_joins_back() {
        let (_tmp, src, out, back) = setup(0);
        split_in_thousands(&src, &out);
        assert_eq!(sizes(&out), "data.bin.001=0 data.bin.sha256=75");
        let report = join(&out.join("data.bin.001"), &back, &Progress::default());
        assert_eq!(
            text(&report),
            "Joined 1 part into \u{201c}data.bin\u{201d}. It matches \u{201c}data.bin.sha256\u{201d}."
        );
        assert_eq!(fs::read(back.join("data.bin")).unwrap(), b"");
    }

    #[test]
    fn split_and_join_give_back_the_same_bytes() {
        let len = 3 * BUF + 12_345;
        let (_tmp, src, out, back) = setup(len);
        let progress = Progress::default();
        split(&src, &out, 1_500_000, &progress);
        assert_eq!(progress.fraction(), 1.0);
        assert_eq!(
            sizes(&out),
            "data.bin.001=1500000 data.bin.002=1500000 data.bin.003=158073 data.bin.sha256=75"
        );
        let progress = Progress::default();
        let report = join(&out.join("data.bin.001"), &back, &progress);
        assert_eq!(
            text(&report),
            "Joined 3 parts into \u{201c}data.bin\u{201d}. It matches \u{201c}data.bin.sha256\u{201d}."
        );
        assert_eq!(progress.fraction(), 1.0);
        assert_eq!(fs::read(back.join("data.bin")).unwrap(), bytes(len));
        assert_eq!(sizes(&back), format!("data.bin={len}"));
    }

    #[cfg(unix)]
    #[test]
    fn sha256sum_accepts_the_checksum_after_joining() {
        let (_tmp, src, out, back) = setup(5000);
        split(&src, &out, 2048, &Progress::default());
        join(&out.join("data.bin.001"), &back, &Progress::default());
        fs::copy(out.join("data.bin.sha256"), back.join("data.bin.sha256")).unwrap();
        let check = std::process::Command::new("sha256sum")
            .args(["-c", "data.bin.sha256"])
            .current_dir(&back)
            .output()
            .unwrap();
        assert!(check.status.success(), "{check:?}");
        assert_eq!(String::from_utf8_lossy(&check.stdout), "data.bin: OK\n");
    }

    #[test]
    fn only_a_first_part_starts_a_join() {
        assert_eq!(first_part("movie.mkv.001"), Some("movie.mkv"));
        assert_eq!(first_part("movie.mkv.0001"), Some("movie.mkv"));
        for name in [
            "movie.mkv.002",
            "movie.mkv.01",
            "movie.mkv.1",
            "movie.mkv",
            ".001",
        ] {
            assert_eq!(first_part(name), None, "{name}");
        }
        assert_eq!(parts_of(Path::new("movie.mkv.002")), Err(FIRST_PART.into()));
    }

    #[test]
    fn parts_are_found_in_order_and_other_names_are_left_out() {
        let tmp = tempfile::tempdir().unwrap();
        let names = [
            "a.003", "a.001", "a.002", "a.0004", "a.+04", "a.txt", "ab.004",
        ];
        for name in names {
            fs::write(tmp.path().join(name), "").unwrap();
        }
        let found: Vec<PathBuf> = ["a.001", "a.002", "a.003"]
            .iter()
            .map(|n| tmp.path().join(n))
            .collect();
        assert_eq!(parts_of(&tmp.path().join("a.001")), Ok(found));
        assert!(parts_of(&tmp.path().join("gone").join("a.001")).is_err());
    }

    #[test]
    fn a_gap_names_the_missing_part_and_writes_nothing() {
        let (_tmp, src, out, back) = setup(3000);
        split_in_thousands(&src, &out);
        fs::remove_file(out.join("data.bin.002")).unwrap();
        let missing = "\u{201c}data.bin.002\u{201d} is missing, so the parts can't be joined.";
        assert_eq!(parts_of(&out.join("data.bin.001")), Err(missing.into()));
        let report = join(&out.join("data.bin.001"), &back, &Progress::default());
        assert_eq!(text(&report), "Couldn't join \u{201c}data.bin\u{201d}.");
        assert_eq!(
            report.failed,
            [("data.bin".to_string(), missing.to_string())]
        );
        assert_eq!(sizes(&back), "");
    }

    #[test]
    fn a_damaged_part_is_caught_by_the_checksum_and_not_kept() {
        let (_tmp, src, out, back) = setup(3000);
        split_in_thousands(&src, &out);
        let mut part = fs::read(out.join("data.bin.002")).unwrap();
        part[10] ^= 0xff;
        fs::write(out.join("data.bin.002"), part).unwrap();
        let report = join(&out.join("data.bin.001"), &back, &Progress::default());
        assert_eq!(
            failure(&report),
            "It doesn't match \u{201c}data.bin.sha256\u{201d}, so it wasn't kept. A part may be damaged or missing."
        );
        assert_eq!(sizes(&back), "");
    }

    #[test]
    fn a_missing_last_part_is_caught_by_the_checksum() {
        let (_tmp, src, out, back) = setup(3000);
        split_in_thousands(&src, &out);
        fs::remove_file(out.join("data.bin.003")).unwrap();
        let report = join(&out.join("data.bin.001"), &back, &Progress::default());
        assert!(failure(&report).starts_with("It doesn't match"));
        assert_eq!(sizes(&back), "");
    }

    #[test]
    fn a_join_without_a_checksum_says_so() {
        let (_tmp, src, out, back) = setup(3000);
        split_in_thousands(&src, &out);
        fs::write(out.join("data.bin.sha256"), "not a checksum line\n").unwrap();
        let report = join(&out.join("data.bin.001"), &back, &Progress::default());
        assert_eq!(
            text(&report),
            "Joined 3 parts into \u{201c}data.bin\u{201d}. There was no checksum to check it against."
        );
        fs::remove_file(out.join("data.bin.sha256")).unwrap();
        let report = join(&out.join("data.bin.001"), &back, &Progress::default());
        assert!(text(&report).ends_with("There was no checksum to check it against."));
    }

    #[test]
    fn a_checksum_line_may_use_capitals_and_the_binary_mark() {
        let (_tmp, src, out, back) = setup(3000);
        split_in_thousands(&src, &out);
        let hex = hex::encode_upper(Sha256::digest(bytes(3000)));
        let lines = format!("{hex}  other.bin\n{hex} *data.bin\r\n");
        fs::write(out.join("data.bin.sha256"), lines).unwrap();
        let report = join(&out.join("data.bin.001"), &back, &Progress::default());
        assert!(text(&report).ends_with("It matches \u{201c}data.bin.sha256\u{201d}."));
    }

    #[test]
    fn a_join_never_replaces_a_file_and_takes_a_free_name() {
        let (_tmp, src, out, back) = setup(3000);
        split_in_thousands(&src, &out);
        fs::write(back.join("data.bin"), "mine").unwrap();
        let report = join(&out.join("data.bin.001"), &back, &Progress::default());
        assert!(text(&report).starts_with("Joined 3 parts into \u{201c}data (2).bin\u{201d}."));
        assert_eq!(fs::read_to_string(back.join("data.bin")).unwrap(), "mine");
        assert_eq!(fs::read(back.join("data (2).bin")).unwrap(), bytes(3000));
    }

    #[test]
    fn a_split_never_replaces_a_part_or_a_checksum() {
        let (_tmp, src, out, _) = setup(3000);
        fs::write(out.join("data.bin.002"), "mine").unwrap();
        let taken = "\u{201c}data.bin.002\u{201d} is already there.";
        assert_eq!(plan(&src, &out, "1000"), Err(taken.into()));
        let report = split(&src, &out, 1000, &Progress::default());
        assert_eq!(text(&report), "Couldn't split \u{201c}data.bin\u{201d}.");
        assert_eq!(failure(&report), taken);
        assert_eq!(sizes(&out), "data.bin.002=4");
        fs::remove_file(out.join("data.bin.002")).unwrap();
        fs::write(out.join("data.bin.sha256"), "mine").unwrap();
        assert_eq!(
            plan(&src, &out, "1000"),
            Err("\u{201c}data.bin.sha256\u{201d} is already there.".into())
        );
    }

    #[test]
    fn a_part_that_appears_during_the_split_is_kept_and_the_others_removed() {
        let (_tmp, src, out, _) = setup(3000);
        let sneak = out.join("data.bin.002");
        let sink = OnFile(|| {
            let _ = fs::write(&sneak, "mine");
        });
        let report = split(&src, &out, 1000, &sink);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(sizes(&out), "data.bin.002=4");
    }

    #[test]
    fn a_file_that_shrinks_during_the_split_leaves_nothing() {
        let (_tmp, src, out, _) = setup(3000);
        let sink = OnFile(|| {
            let file = OpenOptions::new().write(true).open(&src).unwrap();
            file.set_len(1500).unwrap();
        });
        let report = split(&src, &out, 1000, &sink);
        assert_eq!(failure(&report), "The file got shorter while it was split.");
        assert_eq!(sizes(&out), "");
    }

    #[test]
    fn cancel_removes_every_part_made_so_far() {
        let (_tmp, src, out, _) = setup(3000);
        let report = split(&src, &out, 1000, &CancelOnFile::default());
        assert!(report.cancelled);
        assert_eq!(text(&report), "Cancelled. Nothing was kept.");
        assert_eq!(sizes(&out), "");
    }

    #[test]
    fn cancel_removes_the_half_joined_file() {
        let (_tmp, src, out, back) = setup(3000);
        split_in_thousands(&src, &out);
        let report = join(&out.join("data.bin.001"), &back, &CancelOnFile::default());
        assert!(report.cancelled);
        assert_eq!(sizes(&back), "");
    }

    #[test]
    fn a_part_that_cannot_be_read_fails_the_join_and_leaves_nothing() {
        let (_tmp, src, out, back) = setup(3000);
        split_in_thousands(&src, &out);
        fs::remove_file(out.join("data.bin.002")).unwrap();
        fs::create_dir(out.join("data.bin.002")).unwrap();
        let report = join(&out.join("data.bin.001"), &back, &Progress::default());
        assert_eq!(text(&report), "Couldn't join \u{201c}data.bin\u{201d}.");
        assert_eq!(sizes(&back), "");
    }

    #[test]
    fn plan_checks_the_size_and_the_names_before_a_split() {
        let (_tmp, src, out, _) = setup(3000);
        assert_eq!(plan(&src, &out, "1 KB"), Ok(1024));
        assert_eq!(plan(&src, &out, "big"), Err(SIZE_HINT.into()));
        assert_eq!(
            plan(&src, &out, "0"),
            Err("A part must be at least 1 byte.".into())
        );
        assert!(plan(&out.join("gone"), &out, "1 KB").is_err());
    }

    #[test]
    fn only_a_local_folder_is_writable() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.zip");
        fs::write(&file, "x").unwrap();
        assert!(writable(tmp.path()));
        assert!(!writable(&file));
        assert!(!writable(&tmp.path().join("gone")));
        assert!(!writable(Path::new("sftp:/server/home")));
    }

    #[cfg(unix)]
    #[test]
    fn a_read_only_folder_is_not_writable() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let locked = tmp.path().join("locked");
        fs::create_dir(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
        assert!(!writable(&locked));
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    }
}
