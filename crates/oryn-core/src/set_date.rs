use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::offset::MappedLocalTime;
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use filetime::FileTime;
use regex::Regex;

use crate::undo::Change;

pub const FORMATS: &str = "2026-12-02 14:05:09, 2026-12-02 14:05 or 2026-12-02";

const SHAPE: &str =
    r"^([0-9]{4})-([0-9]{2})-([0-9]{2})(?: ([0-9]{2}):([0-9]{2})(?::([0-9]{2}))?)?$";

pub fn parse(text: &str) -> Result<NaiveDateTime, String> {
    let caps = Regex::new(SHAPE)
        .expect("the date shape is a valid pattern")
        .captures(text.trim())
        .ok_or_else(|| format!("Use the form {FORMATS}."))?;
    let num = |i: usize| {
        caps.get(i)
            .and_then(|m| m.as_str().parse::<u32>().ok())
            .unwrap_or(0)
    };
    let day =
        NaiveDate::from_ymd_opt(num(1) as i32, num(2), num(3)).ok_or("That day does not exist.")?;
    let clock =
        NaiveTime::from_hms_opt(num(4), num(5), num(6)).ok_or("That time does not exist.")?;
    Ok(day.and_time(clock))
}

pub fn to_time<Tz: TimeZone>(local: NaiveDateTime, zone: &Tz) -> Result<SystemTime, String> {
    let at = match zone.from_local_datetime(&local) {
        MappedLocalTime::Single(at) => at,
        MappedLocalTime::Ambiguous(a, b) => a.min(b),
        MappedLocalTime::None => return Err("That time is skipped when the clock changes.".into()),
    };
    Ok(at.into())
}

pub fn show<Tz: TimeZone>(time: SystemTime, zone: &Tz) -> String
where
    Tz::Offset: fmt::Display,
{
    DateTime::<Utc>::from(time)
        .with_timezone(zone)
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

pub fn parse_local(text: &str) -> Result<SystemTime, String> {
    to_time(parse(text)?, &Local)
}

pub fn show_local(time: SystemTime) -> String {
    show(time, &Local)
}

pub fn modified(path: &Path) -> io::Result<SystemTime> {
    path.symlink_metadata()?.modified()
}

pub fn set_modified(path: &Path, time: SystemTime) -> io::Result<SystemTime> {
    let meta = path.symlink_metadata()?;
    let mtime = FileTime::from_system_time(time);
    if meta.file_type().is_symlink() {
        filetime::set_symlink_file_times(path, FileTime::from_last_access_time(&meta), mtime)?;
    } else {
        filetime::set_file_mtime(path, mtime)?;
    }
    modified(path)
}

pub fn set_all(paths: &[PathBuf], time: SystemTime) -> (Vec<Change>, Vec<String>) {
    let mut changes = Vec::new();
    let mut failed = Vec::new();
    for path in paths {
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy();
        let done =
            modified(path).and_then(|before| set_modified(path, time).map(|after| (before, after)));
        match done {
            Ok((before, after)) if before == after => {}
            Ok((before, after)) => changes.push(Change::dated(path, before, after)),
            Err(e) => failed.push(format!("\u{201c}{name}\u{201d} could not be changed: {e}.")),
        }
    }
    (changes, failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::make_link;
    use chrono::{FixedOffset, LocalResult, NaiveDate, Timelike};
    use std::time::{Duration, UNIX_EPOCH};

    fn hours(h: i32) -> FixedOffset {
        FixedOffset::east_opt(h * 3600).unwrap()
    }

    #[derive(Clone)]
    struct Clocks(bool);

    impl TimeZone for Clocks {
        type Offset = FixedOffset;

        fn from_offset(_: &FixedOffset) -> Self {
            Clocks(true)
        }

        fn offset_from_local_date(&self, _: &NaiveDate) -> LocalResult<FixedOffset> {
            LocalResult::Single(hours(1))
        }

        fn offset_from_local_datetime(&self, local: &NaiveDateTime) -> LocalResult<FixedOffset> {
            match local.hour() {
                2 => LocalResult::None,
                1 if self.0 => LocalResult::Ambiguous(hours(2), hours(1)),
                1 => LocalResult::Ambiguous(hours(1), hours(2)),
                _ => LocalResult::Single(hours(1)),
            }
        }

        fn offset_from_utc_date(&self, _: &NaiveDate) -> FixedOffset {
            hours(1)
        }

        fn offset_from_utc_datetime(&self, _: &NaiveDateTime) -> FixedOffset {
            hours(1)
        }
    }

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, mo, d)
            .unwrap()
            .and_hms_opt(h, mi, s)
            .unwrap()
    }

    fn secs_of(local: NaiveDateTime) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(local.and_utc().timestamp() as u64)
    }

    #[test]
    fn parse_takes_the_three_forms_and_spaces_around_them() {
        assert_eq!(parse("2026-12-02 14:05:09"), Ok(at(2026, 12, 2, 14, 5, 9)));
        assert_eq!(parse("2026-12-02 14:05"), Ok(at(2026, 12, 2, 14, 5, 0)));
        assert_eq!(parse("2026-12-02"), Ok(at(2026, 12, 2, 0, 0, 0)));
        assert_eq!(
            parse(" \t2026-12-02 14:05:09 \n"),
            Ok(at(2026, 12, 2, 14, 5, 9))
        );
    }

    #[test]
    fn parse_refuses_any_other_text() {
        for text in [
            "",
            "hello",
            "2026-12-02T14:05",
            "2026-1-2",
            "02.12.2026",
            "2026-12-02 14",
            "2026-12-02 14:05:09 extra",
        ] {
            let err = parse(text).unwrap_err();
            assert_eq!(err, format!("Use the form {FORMATS}."), "{text}");
        }
    }

    #[test]
    fn parse_refuses_a_day_that_does_not_exist() {
        for text in ["2026-02-30", "2026-13-01", "2026-12-00"] {
            assert_eq!(
                parse(text).unwrap_err(),
                "That day does not exist.",
                "{text}"
            );
        }
    }

    #[test]
    fn parse_refuses_a_time_that_does_not_exist() {
        for text in [
            "2026-12-02 24:00",
            "2026-12-02 14:60",
            "2026-12-02 14:05:60",
        ] {
            assert_eq!(
                parse(text).unwrap_err(),
                "That time does not exist.",
                "{text}"
            );
        }
    }

    #[test]
    fn a_local_time_is_the_instant_in_that_zone() {
        let at_two = to_time(at(2026, 12, 2, 14, 5, 9), &hours(2)).unwrap();
        assert_eq!(at_two, secs_of(at(2026, 12, 2, 12, 5, 9)));
    }

    #[test]
    fn a_time_the_clock_skips_is_refused() {
        assert_eq!(
            to_time(at(2026, 3, 29, 2, 30, 0), &Clocks(true)).unwrap_err(),
            "That time is skipped when the clock changes."
        );
    }

    #[test]
    fn a_time_the_clock_repeats_means_the_earlier_instant_whatever_the_order() {
        let earlier = secs_of(at(2026, 10, 24, 23, 30, 0));
        assert_eq!(
            to_time(at(2026, 10, 25, 1, 30, 0), &Clocks(true)).unwrap(),
            earlier
        );
        assert_eq!(
            to_time(at(2026, 10, 25, 1, 30, 0), &Clocks(false)).unwrap(),
            earlier
        );
    }

    #[test]
    fn the_test_clock_answers_by_date_and_by_utc() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        assert_eq!(
            Clocks(true).offset_from_local_date(&day).single(),
            Some(hours(1))
        );
        assert_eq!(Clocks(true).offset_from_utc_date(&day), hours(1));
        assert_eq!(
            Clocks::from_offset(&hours(1)).offset_from_utc_date(&day),
            hours(1)
        );
    }

    #[test]
    fn the_clock_zone_gives_a_normal_time_and_shows_utc_in_its_zone() {
        let normal = to_time(at(2026, 12, 2, 14, 5, 9), &Clocks(true)).unwrap();
        assert_eq!(normal, secs_of(at(2026, 12, 2, 13, 5, 9)));
        assert_eq!(show(normal, &Clocks(true)), "2026-12-02 14:05:09");
    }

    #[test]
    fn show_writes_the_time_in_the_zone() {
        assert_eq!(
            show(secs_of(at(2026, 12, 2, 12, 5, 9)), &hours(2)),
            "2026-12-02 14:05:09"
        );
    }

    #[test]
    fn a_typed_time_shows_back_as_typed() {
        let typed = parse_local("2026-12-02 14:05").unwrap();
        assert_eq!(show_local(typed), "2026-12-02 14:05:00");
    }

    fn file_in(dir: &Path, name: &str, secs: u64) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, "x").unwrap();
        set_modified(&path, UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
        path
    }

    #[test]
    fn set_modified_changes_a_file_and_returns_what_the_disk_holds() {
        let tmp = tempfile::tempdir().unwrap();
        let path = file_in(tmp.path(), "a.txt", 1_700_000_000);
        let want = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        assert_eq!(set_modified(&path, want).unwrap(), want);
        assert_eq!(modified(&path).unwrap(), want);
    }

    #[test]
    fn set_modified_changes_a_folder_and_nothing_inside_it() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("folder");
        std::fs::create_dir(&folder).unwrap();
        let inner = file_in(&folder, "inner.txt", 1_700_000_000);
        let want = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        set_modified(&folder, want).unwrap();
        assert_eq!(modified(&folder).unwrap(), want);
        assert_eq!(
            modified(&inner).unwrap(),
            UNIX_EPOCH + Duration::from_secs(1_700_000_000)
        );
    }

    #[test]
    fn set_modified_on_a_link_changes_the_link_and_not_its_target() {
        let tmp = tempfile::tempdir().unwrap();
        let target = file_in(tmp.path(), "target.txt", 1_700_000_000);
        let link = tmp.path().join("target link.txt");
        make_link(&target, &link).unwrap();
        let want = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        set_modified(&link, want).unwrap();
        assert_eq!(modified(&link).unwrap(), want);
        assert_eq!(
            modified(&target).unwrap(),
            UNIX_EPOCH + Duration::from_secs(1_700_000_000)
        );
    }

    #[test]
    fn set_all_sets_each_item_and_names_the_one_that_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let good = file_in(tmp.path(), "good.txt", 1_700_000_000);
        let folder = tmp.path().join("folder");
        std::fs::create_dir(&folder).unwrap();
        let gone = tmp.path().join("gone.txt");
        let want = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let (changes, failed) = set_all(&[good.clone(), gone, folder.clone()], want);
        assert_eq!(changes.len(), 2);
        assert_eq!(modified(&good).unwrap(), want);
        assert_eq!(modified(&folder).unwrap(), want);
        assert_eq!(failed.len(), 1);
        assert!(failed[0].contains("gone.txt"), "{failed:?}");
    }

    #[test]
    fn set_all_records_one_change_for_two_names_of_one_file() {
        let tmp = tempfile::tempdir().unwrap();
        let file = file_in(tmp.path(), "a.txt", 1_700_000_000);
        let link = tmp.path().join("b.txt");
        std::fs::hard_link(&file, &link).unwrap();
        let want = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let (changes, failed) = set_all(&[file.clone(), link.clone()], want);
        assert!(failed.is_empty());
        assert_eq!(changes.len(), 1);
        assert_eq!(modified(&file).unwrap(), want);
        assert_eq!(modified(&link).unwrap(), want);
    }
}
