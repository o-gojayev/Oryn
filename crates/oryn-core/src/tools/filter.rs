use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local, NaiveDate, TimeZone};

const KB: u64 = 1024;
const MB: u64 = KB * 1024;
const GB: u64 = MB * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SizeRange {
    min: u64,
    max: u64,
}

impl SizeRange {
    pub fn contains(self, bytes: u64) -> bool {
        (self.min..=self.max).contains(&bytes)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DateRange {
    from: i64,
    until: i64,
}

impl DateRange {
    pub fn contains(self, unix_secs: i64) -> bool {
        self.from <= unix_secs && unix_secs < self.until
    }
}

pub fn unix_secs(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    }
}

pub fn parse_size(text: &str) -> Result<Option<SizeRange>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if let Some((from, to)) = text.split_once("..") {
        let (min, max) = (parse_amount(from)?, parse_amount(to)?);
        if min > max {
            return Err("The first size is bigger than the second.".into());
        }
        return Ok(Some(SizeRange { min, max }));
    }
    let range = if let Some(rest) = text.strip_prefix(">=") {
        SizeRange {
            min: parse_amount(rest)?,
            max: u64::MAX,
        }
    } else if let Some(rest) = text.strip_prefix('>') {
        SizeRange {
            min: parse_amount(rest)?.saturating_add(1),
            max: u64::MAX,
        }
    } else if let Some(rest) = text.strip_prefix("<=") {
        SizeRange {
            min: 0,
            max: parse_amount(rest)?,
        }
    } else if let Some(rest) = text.strip_prefix('<') {
        match parse_amount(rest)? {
            0 => return Err("Nothing is smaller than 0 B.".into()),
            n => SizeRange { min: 0, max: n - 1 },
        }
    } else {
        return Err("Start the size with >, < or >=, or give a range like 1 MB..5 MB.".into());
    };
    Ok(Some(range))
}

fn parse_amount(text: &str) -> Result<u64, String> {
    let text = text.trim();
    let split = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    if number.is_empty() {
        return Err("Size must be a number, like 10 MB.".into());
    }
    let value: f64 = number
        .parse()
        .map_err(|_| "Size must be a number, like 10 MB.".to_string())?;
    let multiplier = match unit.trim().to_ascii_lowercase().as_str() {
        "b" => 1,
        "kb" => KB,
        "mb" => MB,
        "gb" => GB,
        "" => return Err("Add a unit: B, kB, MB or GB.".into()),
        _ => return Err("Unknown size unit. Use B, kB, MB or GB.".into()),
    };
    let bytes = (value * multiplier as f64).round();
    if !bytes.is_finite() || bytes >= u64::MAX as f64 {
        return Err("Size is too big.".into());
    }
    Ok(bytes as u64)
}

pub fn parse_modified(text: &str) -> Result<Option<DateRange>, String> {
    parse_modified_at(text, Local::now())
}

pub fn parse_modified_at(text: &str, now: DateTime<Local>) -> Result<Option<DateRange>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if let Some(rest) = text.strip_prefix('>') {
        let from = start_of_day(parse_day(rest)?)?;
        return Ok(Some(DateRange {
            from,
            until: i64::MAX,
        }));
    }
    if let Some(rest) = text.strip_prefix('<') {
        let until = start_of_day(parse_day(rest)?)?;
        return Ok(Some(DateRange {
            from: i64::MIN,
            until,
        }));
    }
    if let Some((from, to)) = text.split_once("..") {
        let (first, last) = (parse_day(from)?, parse_day(to)?);
        if first > last {
            return Err("The first date is after the second.".into());
        }
        let next = last.succ_opt().ok_or_else(|| BAD_DATE.to_string())?;
        return Ok(Some(DateRange {
            from: start_of_day(first)?,
            until: start_of_day(next)?,
        }));
    }
    if let Some(range) = relative(text, now.timestamp()) {
        return Ok(Some(range));
    }
    Err(BAD_DATE.into())
}

const BAD_DATE: &str = "Use >2026-11-01, <2026-11-01, 2026-11-01..2026-11-30, or 7d, 24h, 2w.";

fn relative(text: &str, now: i64) -> Option<DateRange> {
    let unit = text.chars().last()?.to_ascii_lowercase();
    let seconds: i64 = match unit {
        'h' => 3_600,
        'd' => 86_400,
        'w' => 604_800,
        _ => return None,
    };
    let count: u32 = text[..text.len() - 1].trim().parse().ok()?;
    Some(DateRange {
        from: now - i64::from(count) * seconds,
        until: i64::MAX,
    })
}

fn parse_day(text: &str) -> Result<NaiveDate, String> {
    NaiveDate::parse_from_str(text.trim(), "%Y-%m-%d")
        .map_err(|_| "Dates look like 2026-11-01.".to_string())
}

fn start_of_day(day: NaiveDate) -> Result<i64, String> {
    let midnight = day
        .and_hms_opt(0, 0, 0)
        .ok_or_else(|| BAD_DATE.to_string())?;
    (0..3)
        .filter_map(|hours| {
            Local
                .from_local_datetime(&(midnight + chrono::Duration::hours(hours)))
                .earliest()
        })
        .map(|t| t.timestamp())
        .next()
        .ok_or_else(|| BAD_DATE.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(text: &str) -> SizeRange {
        parse_size(text).unwrap().unwrap()
    }

    fn size_err(text: &str) -> String {
        parse_size(text).unwrap_err()
    }

    fn local(y: i32, m: u32, d: u32) -> i64 {
        Local
            .with_ymd_and_hms(y, m, d, 0, 0, 0)
            .unwrap()
            .timestamp()
    }

    fn now() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 1, 12, 0, 0).unwrap()
    }

    fn date(text: &str) -> DateRange {
        parse_modified_at(text, now()).unwrap().unwrap()
    }

    fn date_err(text: &str) -> String {
        parse_modified_at(text, now()).unwrap_err()
    }

    #[test]
    fn empty_size_text_is_no_filter() {
        assert_eq!(parse_size("").unwrap(), None);
        assert_eq!(parse_size("   ").unwrap(), None);
    }

    #[test]
    fn size_greater_and_smaller_are_strict_at_the_bound() {
        let bigger = size(">10 MB");
        assert!(!bigger.contains(10 * MB));
        assert!(bigger.contains(10 * MB + 1));
        assert!(bigger.contains(u64::MAX));

        let smaller = size("<500 kB");
        assert!(smaller.contains(500 * KB - 1));
        assert!(!smaller.contains(500 * KB));
        assert!(smaller.contains(0));
    }

    #[test]
    fn size_with_equal_sign_includes_the_bound() {
        assert!(size(">=1GB").contains(GB));
        assert!(!size(">=1GB").contains(GB - 1));
        assert!(size("<=2 MB").contains(2 * MB));
        assert!(!size("<=2 MB").contains(2 * MB + 1));
    }

    #[test]
    fn size_range_is_inclusive_on_both_ends() {
        let r = size("1 MB..5 MB");
        assert!(r.contains(MB));
        assert!(r.contains(5 * MB));
        assert!(!r.contains(MB - 1));
        assert!(!r.contains(5 * MB + 1));
    }

    #[test]
    fn size_units_are_case_insensitive_and_spaces_are_optional() {
        assert_eq!(size(">10mb"), size(">10 MB"));
        assert_eq!(size(">10KB"), size(">10 kB"));
        assert_eq!(size(">10 b"), size(">10B"));
        assert_eq!(size("> 10 MB"), size(">10 MB"));
        assert_eq!(size("1 gb..2GB"), size("1 GB..2 GB"));
    }

    #[test]
    fn size_accepts_decimals() {
        assert!(!size(">1.5 GB").contains(3 * GB / 2));
        assert!(size(">1.5 GB").contains(3 * GB / 2 + 1));
        assert!(size("1.5 GB..2 GB").contains(3 * GB / 2));
    }

    #[test]
    fn size_rejects_bad_text_with_a_message() {
        assert!(size_err("10 MB").contains(">"));
        assert!(size_err(">10").contains("unit"));
        assert!(size_err(">10 XB").contains("unit"));
        assert!(size_err(">MB").contains("number"));
        assert!(size_err(">-5 MB").contains("number"));
        assert!(size_err(">1.2.3 MB").contains("number"));
        assert!(size_err("<0 B").contains("0 B"));
        assert!(size_err("5 MB..1 MB").contains("bigger"));
        assert!(size_err("1 MB..").contains("number"));
        assert!(size_err(">1e3 MB").contains("unit"));
    }

    #[test]
    fn empty_date_text_is_no_filter() {
        assert_eq!(parse_modified_at("", now()).unwrap(), None);
        assert_eq!(parse_modified_at("  ", now()).unwrap(), None);
    }

    #[test]
    fn date_after_and_before_use_whole_local_days() {
        let after = date(">2026-11-01");
        assert!(after.contains(local(2026, 11, 1)));
        assert!(after.contains(local(2026, 11, 1) + 86_399));
        assert!(!after.contains(local(2026, 11, 1) - 1));

        let before = date("<2026-11-01");
        assert!(before.contains(local(2026, 10, 31) + 86_399));
        assert!(!before.contains(local(2026, 11, 1)));
    }

    #[test]
    fn date_range_includes_both_days() {
        let r = date("2026-11-01..2026-11-30");
        assert!(r.contains(local(2026, 11, 1)));
        assert!(r.contains(local(2026, 11, 30) + 86_399));
        assert!(!r.contains(local(2026, 10, 31) + 86_399));
        assert!(!r.contains(local(2026, 12, 1)));
    }

    #[test]
    fn relative_dates_count_back_from_now() {
        let now_secs = now().timestamp();
        let week = date("7d");
        assert!(week.contains(now_secs - 7 * 86_400));
        assert!(!week.contains(now_secs - 7 * 86_400 - 1));
        assert!(!week.contains(now_secs - 8 * 86_400));

        let day = date("24h");
        assert!(day.contains(now_secs - 86_400));
        assert!(!day.contains(now_secs - 86_401));

        let two_weeks = date("2 w");
        assert!(two_weeks.contains(now_secs - 14 * 86_400));
        assert!(!two_weeks.contains(now_secs - 14 * 86_400 - 1));
    }

    #[test]
    fn date_rejects_bad_text_with_a_message() {
        assert!(date_err("yesterday").contains("2026-11-01"));
        assert!(date_err(">2026-13-01").contains("2026-11-01"));
        assert!(date_err(">=2026-11-01").contains("2026-11-01"));
        assert!(date_err("2026-11-30..2026-11-01").contains("after"));
        assert!(date_err("-7d").contains("2026-11-01"));
        assert!(date_err("7x").contains("2026-11-01"));
        assert!(date_err("d").contains("2026-11-01"));
    }
}
