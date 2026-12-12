use chrono::{DateTime, Datelike, Local};

pub fn fmt_size(bytes: Option<u64>) -> String {
    let Some(bytes) = bytes else {
        return String::new();
    };
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;
    if bytes < KB {
        format!("{bytes} B")
    } else if bytes < MB {
        format!("{} kB", (bytes as f64 / KB as f64).round() as u64)
    } else if bytes < GB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else {
        format!("{:.2} GB", bytes as f64 / GB as f64)
    }
}

pub fn plural(n: usize, noun: &str) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{n} {noun}{s}")
}

pub fn fmt_count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn fmt_duration(span: std::time::Duration) -> String {
    let secs = span.as_secs();
    match secs {
        0..=59 => format!("{secs}s"),
        60..=3599 => format!("{}m {:02}s", secs / 60, secs % 60),
        _ => format!("{}h {:02}m", secs / 3600, secs % 3600 / 60),
    }
}

pub fn fmt_dimensions(width: u32, height: u32) -> String {
    format!("{width}\u{d7}{height}")
}

pub fn fmt_length(span: std::time::Duration) -> String {
    let secs = span.as_secs_f64().round() as u64;
    let (hours, minutes, seconds) = (secs / 3600, secs % 3600 / 60, secs % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub fn rfc3339_millis(mtime: &str) -> i64 {
    DateTime::parse_from_rfc3339(mtime)
        .map(|d| d.timestamp_millis())
        .unwrap_or(0)
}

pub fn row_date_text(mtime: &str) -> String {
    match DateTime::parse_from_rfc3339(mtime) {
        Ok(d) => d
            .with_timezone(&Local)
            .format("%-d %b %Y at %H:%M")
            .to_string(),
        Err(_) => "\u{2014}".to_string(),
    }
}

pub fn system_time_rfc3339(time: std::time::SystemTime) -> String {
    DateTime::<chrono::Utc>::from(time).to_rfc3339()
}

pub fn list_date_text(mtime: &str) -> String {
    list_date_at(mtime, Local::now())
}

pub fn list_date_at(mtime: &str, now: DateTime<Local>) -> String {
    let Ok(d) = DateTime::parse_from_rfc3339(mtime) else {
        return "\u{2014}".to_string();
    };
    let d = d.with_timezone(&Local);
    let days = now
        .date_naive()
        .signed_duration_since(d.date_naive())
        .num_days();
    match days {
        0 => d.format("Today %H:%M").to_string(),
        1 => d.format("Yesterday %H:%M").to_string(),
        _ if d.year() == now.year() => d.format("%-d %b %H:%M").to_string(),
        _ => d.format("%-d %b %Y").to_string(),
    }
}

pub fn short_date_text(mtime: &str) -> String {
    short_date_at(mtime, Local::now())
}

pub fn short_date_at(mtime: &str, now: DateTime<Local>) -> String {
    let Ok(d) = DateTime::parse_from_rfc3339(mtime) else {
        return "\u{2014}".to_string();
    };
    let d = d.with_timezone(&Local);
    let days = now
        .date_naive()
        .signed_duration_since(d.date_naive())
        .num_days();
    match days {
        0 => d.format("%H:%M").to_string(),
        1 => "Yesterday".to_string(),
        _ if d.year() == now.year() => d.format("%-d %b").to_string(),
        _ => d.format("%b %Y").to_string(),
    }
}

pub fn time_text(t: std::time::SystemTime) -> String {
    DateTime::<Local>::from(t)
        .format("%-d %b %Y at %H:%M")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_thing_is_singular() {
        assert_eq!(plural(0, "item"), "0 items");
        assert_eq!(plural(1, "item"), "1 item");
        assert_eq!(plural(2, "item"), "2 items");
    }

    #[test]
    fn counts_group_thousands_with_commas() {
        assert_eq!(fmt_count(0), "0");
        assert_eq!(fmt_count(999), "999");
        assert_eq!(fmt_count(1000), "1,000");
        assert_eq!(fmt_count(100_000), "100,000");
        assert_eq!(fmt_count(1_234_567), "1,234,567");
    }

    #[test]
    fn rfc3339_millis_parses_or_falls_back_to_zero() {
        assert_eq!(rfc3339_millis("1970-01-01T00:00:01Z"), 1000);
        assert_eq!(rfc3339_millis(""), 0);
    }

    #[test]
    fn durations_read_as_seconds_minutes_or_hours() {
        use std::time::Duration;
        assert_eq!(fmt_duration(Duration::from_secs(0)), "0s");
        assert_eq!(fmt_duration(Duration::from_secs(59)), "59s");
        assert_eq!(fmt_duration(Duration::from_secs(60)), "1m 00s");
        assert_eq!(fmt_duration(Duration::from_secs(125)), "2m 05s");
        assert_eq!(fmt_duration(Duration::from_secs(3600)), "1h 00m");
        assert_eq!(
            fmt_duration(Duration::from_secs(3 * 3600 + 25 * 60 + 9)),
            "3h 25m"
        );
    }

    #[test]
    fn dimensions_read_as_width_times_height() {
        assert_eq!(fmt_dimensions(1920, 1080), "1920\u{d7}1080");
        assert_eq!(fmt_dimensions(0, 7), "0\u{d7}7");
    }

    #[test]
    fn lengths_read_as_minutes_and_seconds_or_with_hours() {
        use std::time::Duration;
        assert_eq!(fmt_length(Duration::ZERO), "0:00");
        assert_eq!(fmt_length(Duration::from_secs(5)), "0:05");
        assert_eq!(fmt_length(Duration::from_secs(222)), "3:42");
        assert_eq!(fmt_length(Duration::from_secs(3599)), "59:59");
        assert_eq!(fmt_length(Duration::from_secs(3725)), "1:02:05");
        assert_eq!(fmt_length(Duration::from_secs(36_000)), "10:00:00");
    }

    #[test]
    fn lengths_round_to_the_nearest_second() {
        use std::time::Duration;
        assert_eq!(fmt_length(Duration::from_millis(2_999)), "0:03");
        assert_eq!(fmt_length(Duration::from_millis(59_600)), "1:00");
        assert_eq!(fmt_length(Duration::from_millis(1_400)), "0:01");
    }

    #[test]
    fn sizes_match_the_web_ui() {
        assert_eq!(fmt_size(None), "");
        assert_eq!(fmt_size(Some(512)), "512 B");
        assert_eq!(fmt_size(Some(2048)), "2 kB");
        assert_eq!(fmt_size(Some(4_823_449)), "4.6 MB");
        assert_eq!(fmt_size(Some(3 * 1024 * 1024 * 1024)), "3.00 GB");
    }

    #[test]
    fn a_system_time_becomes_a_date_text_that_reads_back() {
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000);
        let text = system_time_rfc3339(at);
        assert!(text.ends_with("+00:00"));
        assert_ne!(row_date_text(&text), "\u{2014}");
    }

    #[test]
    fn bad_dates_render_a_dash() {
        assert_eq!(row_date_text("not a date"), "\u{2014}");
        assert_eq!(list_date_text("not a date"), "\u{2014}");
    }

    #[test]
    fn list_dates_are_short_and_relative() {
        use chrono::TimeZone;
        let now = Local.with_ymd_and_hms(2026, 9, 25, 18, 0, 0).unwrap();
        let at = |y, mo, d, h, mi| {
            Local
                .with_ymd_and_hms(y, mo, d, h, mi, 0)
                .unwrap()
                .to_rfc3339()
        };
        assert_eq!(list_date_at(&at(2026, 9, 25, 9, 5), now), "Today 09:05");
        assert_eq!(
            list_date_at(&at(2026, 9, 24, 23, 59), now),
            "Yesterday 23:59"
        );
        assert_eq!(list_date_at(&at(2026, 9, 2, 15, 12), now), "2 Sep 15:12");
        assert_eq!(list_date_at(&at(2025, 12, 31, 8, 0), now), "31 Dec 2025");
        assert_eq!(short_date_at(&at(2026, 9, 25, 9, 5), now), "09:05");
        assert_eq!(short_date_at(&at(2026, 9, 24, 23, 59), now), "Yesterday");
        assert_eq!(short_date_at(&at(2026, 9, 2, 15, 12), now), "2 Sep");
        assert_eq!(short_date_at(&at(2025, 12, 31, 8, 0), now), "Dec 2025");
        assert_eq!(short_date_at("not a date", now), "\u{2014}");
    }
}
