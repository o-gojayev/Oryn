use std::path::Path;

use crate::tools::launch::Os;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathFormat {
    Full,
    Name,
    Stem,
    Parent,
    Quoted,
    ShellEscaped,
    Posix,
    Windows,
    FileUrl,
    RelativeToOther,
}

impl PathFormat {
    pub const ALL: [PathFormat; 10] = [
        PathFormat::Full,
        PathFormat::Name,
        PathFormat::Stem,
        PathFormat::Parent,
        PathFormat::Quoted,
        PathFormat::ShellEscaped,
        PathFormat::Posix,
        PathFormat::Windows,
        PathFormat::FileUrl,
        PathFormat::RelativeToOther,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PathFormat::Full => "Full Path",
            PathFormat::Name => "Name",
            PathFormat::Stem => "Name Without Extension",
            PathFormat::Parent => "Parent Folder",
            PathFormat::Quoted => "Quoted Path",
            PathFormat::ShellEscaped => "Shell-Escaped Path",
            PathFormat::Posix => "POSIX Path",
            PathFormat::Windows => "Windows Path",
            PathFormat::FileUrl => "File URL",
            PathFormat::RelativeToOther => "Path Relative to the Other Pane",
        }
    }
}

pub fn format(path: &Path, fmt: PathFormat, os: Os, other: Option<&Path>) -> String {
    let full = path.to_string_lossy().into_owned();
    match fmt {
        PathFormat::Full => full,
        PathFormat::Name => name(&full, os).to_string(),
        PathFormat::Stem => stem(name(&full, os)).to_string(),
        PathFormat::Parent => parent(&full, os),
        PathFormat::Quoted => quoted(&full, os),
        PathFormat::ShellEscaped => shell_escaped(&full, os),
        PathFormat::Posix => full.replace('\\', "/"),
        PathFormat::Windows => full.replace('/', "\\"),
        PathFormat::FileUrl => file_url(&full, os),
        PathFormat::RelativeToOther => match other {
            Some(other) => relative(&full, &other.to_string_lossy(), os).unwrap_or(full),
            None => full,
        },
    }
}

pub fn format_many<P: AsRef<Path>>(
    paths: &[P],
    fmt: PathFormat,
    os: Os,
    other: Option<&Path>,
) -> String {
    paths
        .iter()
        .map(|p| format(p.as_ref(), fmt, os, other))
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_sep(c: char, os: Os) -> bool {
    c == '/' || (os == Os::Windows && c == '\\')
}

fn trimmed(full: &str, os: Os) -> &str {
    let t = full.trim_end_matches(|c| is_sep(c, os));
    if t.is_empty() || t.ends_with(':') {
        full
    } else {
        t
    }
}

fn name(full: &str, os: Os) -> &str {
    let t = trimmed(full, os);
    match t.rfind(|c| is_sep(c, os)) {
        Some(i) if i + 1 < t.len() => &t[i + 1..],
        _ => t,
    }
}

fn stem(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if i > 0 => &name[..i],
        _ => name,
    }
}

fn parent(full: &str, os: Os) -> String {
    let t = trimmed(full, os);
    match t.rfind(|c| is_sep(c, os)) {
        Some(0) => t[..1].to_string(),
        Some(i) if t[..i].ends_with(':') => t[..=i].to_string(),
        Some(i) => t[..i].to_string(),
        None => full.to_string(),
    }
}

fn quoted(full: &str, os: Os) -> String {
    match os {
        Os::Windows => format!("'{}'", full.replace('\'', "''")),
        Os::Mac | Os::Linux => format!("\"{}\"", full.replace('"', "\\\"")),
    }
}

fn shell_escaped(full: &str, os: Os) -> String {
    let safe = |c: char| match os {
        Os::Windows => c.is_ascii_alphanumeric() || "_.-\\/:".contains(c),
        Os::Mac | Os::Linux => c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c),
    };
    if !full.is_empty() && full.chars().all(safe) {
        return full.to_string();
    }
    match os {
        Os::Windows => format!("'{}'", full.replace('\'', "''")),
        Os::Mac | Os::Linux => format!("'{}'", full.replace('\'', "'\\''")),
    }
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn file_url(full: &str, os: Os) -> String {
    if os != Os::Windows {
        return format!("file:///{}", percent_encode(full.trim_start_matches('/')));
    }
    let slashed = full.replace('\\', "/");
    if let Some(unc) = slashed.strip_prefix("//") {
        return format!("file://{}", percent_encode(unc));
    }
    let b = slashed.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        return format!(
            "file:///{}:{}",
            &slashed[..1],
            percent_encode(&slashed[2..])
        );
    }
    format!(
        "file:///{}",
        percent_encode(slashed.trim_start_matches('/'))
    )
}

struct Split<'a> {
    root: String,
    segments: Vec<&'a str>,
}

fn split(path: &str, os: Os) -> Split<'_> {
    let parts: Vec<&str> = path.split(|c| is_sep(c, os)).collect();
    let rooted = parts.first().is_some_and(|p| p.is_empty());
    let mut segments: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
    let root = if os == Os::Windows && rooted && path.starts_with("\\\\") {
        let take = segments.len().min(2);
        segments.drain(..take).collect::<Vec<_>>().join("\\")
    } else if os == Os::Windows && !rooted && segments.first().is_some_and(|s| s.ends_with(':')) {
        segments.remove(0).to_string()
    } else if rooted {
        "/".to_string()
    } else {
        String::new()
    };
    let root = if os == Os::Windows {
        root.to_lowercase()
    } else {
        root
    };
    Split { root, segments }
}

fn relative(path: &str, other: &str, os: Os) -> Option<String> {
    let p = split(path, os);
    let o = split(other, os);
    if p.root != o.root || p.root.is_empty() {
        return None;
    }
    let same = |a: &&str, b: &&str| {
        if os == Os::Windows {
            a.eq_ignore_ascii_case(b)
        } else {
            a == b
        }
    };
    let common = p
        .segments
        .iter()
        .zip(&o.segments)
        .take_while(|(a, b)| same(a, b))
        .count();
    let mut out: Vec<&str> = vec![".."; o.segments.len() - common];
    out.extend(&p.segments[common..]);
    if out.is_empty() {
        return Some(".".to_string());
    }
    let sep = if os == Os::Windows { "\\" } else { "/" };
    Some(out.join(sep))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const OSES: [Os; 3] = [Os::Mac, Os::Linux, Os::Windows];
    const POSIXES: [Os; 2] = [Os::Mac, Os::Linux];

    fn f(path: &str, fmt: PathFormat, os: Os) -> String {
        format(Path::new(path), fmt, os, None)
    }

    fn rel(path: &str, other: &str, os: Os) -> String {
        format(
            Path::new(path),
            PathFormat::RelativeToOther,
            os,
            Some(Path::new(other)),
        )
    }

    #[test]
    fn labels_are_unique_and_all_lists_every_format() {
        let labels: Vec<_> = PathFormat::ALL.iter().map(|f| f.label()).collect();
        assert_eq!(
            labels,
            [
                "Full Path",
                "Name",
                "Name Without Extension",
                "Parent Folder",
                "Quoted Path",
                "Shell-Escaped Path",
                "POSIX Path",
                "Windows Path",
                "File URL",
                "Path Relative to the Other Pane",
            ]
        );
    }

    #[test]
    fn full_path_is_unchanged_on_every_os() {
        for os in OSES {
            assert_eq!(
                f("/a/caf\u{e9} \u{fc}n\u{ef}.txt", PathFormat::Full, os),
                "/a/caf\u{e9} \u{fc}n\u{ef}.txt"
            );
        }
    }

    #[test]
    fn name_stem_and_parent_split_posix_paths() {
        for os in POSIXES {
            assert_eq!(
                f("/a/b/report.final.txt", PathFormat::Name, os),
                "report.final.txt"
            );
            assert_eq!(
                f("/a/b/report.final.txt", PathFormat::Stem, os),
                "report.final"
            );
            assert_eq!(f("/a/b/report.final.txt", PathFormat::Parent, os), "/a/b");
            assert_eq!(f("/a/b/", PathFormat::Name, os), "b");
            assert_eq!(f("/a/.bashrc", PathFormat::Stem, os), ".bashrc");
            assert_eq!(f("/a/noext", PathFormat::Stem, os), "noext");
            assert_eq!(f("/top", PathFormat::Parent, os), "/");
            assert_eq!(f("/", PathFormat::Parent, os), "/");
            assert_eq!(f("/", PathFormat::Name, os), "/");
            assert_eq!(f("bare", PathFormat::Parent, os), "bare");
        }
    }

    #[test]
    fn a_backslash_is_part_of_a_posix_name_but_a_separator_on_windows() {
        assert_eq!(f("/a/x\\y.txt", PathFormat::Name, Os::Linux), "x\\y.txt");
        assert_eq!(f("C:\\a\\b\\x.txt", PathFormat::Name, Os::Windows), "x.txt");
        assert_eq!(f("C:\\a\\b\\x.txt", PathFormat::Stem, Os::Windows), "x");
        assert_eq!(
            f("C:\\a\\b\\x.txt", PathFormat::Parent, Os::Windows),
            "C:\\a\\b"
        );
        assert_eq!(f("C:\\a", PathFormat::Parent, Os::Windows), "C:\\");
        assert_eq!(f("C:\\", PathFormat::Parent, Os::Windows), "C:\\");
        assert_eq!(f("C:\\", PathFormat::Name, Os::Windows), "C:\\");
        assert_eq!(f("C:/a/b.txt", PathFormat::Name, Os::Windows), "b.txt");
    }

    #[test]
    fn quoted_uses_double_quotes_on_posix_and_single_quotes_on_windows() {
        for os in POSIXES {
            assert_eq!(
                f("/a/my \"file\".txt", PathFormat::Quoted, os),
                "\"/a/my \\\"file\\\".txt\""
            );
            assert_eq!(f("/a/it's.txt", PathFormat::Quoted, os), "\"/a/it's.txt\"");
        }
        assert_eq!(
            f("C:\\a\\it's here.txt", PathFormat::Quoted, Os::Windows),
            "'C:\\a\\it''s here.txt'"
        );
        assert_eq!(
            f("C:\\a\\say \"hi\".txt", PathFormat::Quoted, Os::Windows),
            "'C:\\a\\say \"hi\".txt'"
        );
    }

    #[test]
    fn shell_escaped_quotes_only_when_needed_on_posix() {
        for os in POSIXES {
            assert_eq!(
                f("/a/plain-name_1.txt", PathFormat::ShellEscaped, os),
                "/a/plain-name_1.txt"
            );
            assert_eq!(
                f("/a/it's here.txt", PathFormat::ShellEscaped, os),
                "'/a/it'\\''s here.txt'"
            );
            assert_eq!(
                f(
                    "/a/caf\u{e9} \u{fc}n\u{ef}.txt",
                    PathFormat::ShellEscaped,
                    os
                ),
                "'/a/caf\u{e9} \u{fc}n\u{ef}.txt'"
            );
            assert_eq!(
                f("/a/say \"hi\" $HOME.txt", PathFormat::ShellEscaped, os),
                "'/a/say \"hi\" $HOME.txt'"
            );
            assert_eq!(f("", PathFormat::ShellEscaped, os), "''");
        }
    }

    #[test]
    fn shell_escaped_uses_powershell_quotes_on_windows() {
        assert_eq!(
            f("C:\\a\\plain.txt", PathFormat::ShellEscaped, Os::Windows),
            "C:\\a\\plain.txt"
        );
        assert_eq!(
            f(
                "C:\\a\\it's here.txt",
                PathFormat::ShellEscaped,
                Os::Windows
            ),
            "'C:\\a\\it''s here.txt'"
        );
        assert_eq!(
            f(
                "C:\\a\\caf\u{e9}.txt",
                PathFormat::ShellEscaped,
                Os::Windows
            ),
            "'C:\\a\\caf\u{e9}.txt'"
        );
    }

    #[test]
    fn posix_and_windows_switch_the_separators() {
        for os in OSES {
            assert_eq!(f("C:\\a\\b.txt", PathFormat::Posix, os), "C:/a/b.txt");
            assert_eq!(f("/a/b.txt", PathFormat::Windows, os), "\\a\\b.txt");
            assert_eq!(f("/a/b.txt", PathFormat::Posix, os), "/a/b.txt");
        }
    }

    #[test]
    fn file_url_percent_encodes_spaces_quotes_and_non_ascii() {
        for os in POSIXES {
            assert_eq!(
                f("/a/my \"it's\" caf\u{e9}.txt", PathFormat::FileUrl, os),
                "file:///a/my%20%22it%27s%22%20caf%C3%A9.txt"
            );
            assert_eq!(
                f("/a/plain-1_2.~x", PathFormat::FileUrl, os),
                "file:///a/plain-1_2.~x"
            );
            assert_eq!(f("rel/x y", PathFormat::FileUrl, os), "file:///rel/x%20y");
        }
    }

    #[test]
    fn file_url_handles_windows_drives_and_unc_shares() {
        let os = Os::Windows;
        assert_eq!(
            f("C:\\Users\\a b\\x.txt", PathFormat::FileUrl, os),
            "file:///C:/Users/a%20b/x.txt"
        );
        assert_eq!(
            f("\\\\server\\share\\a b\\x.txt", PathFormat::FileUrl, os),
            "file://server/share/a%20b/x.txt"
        );
        assert_eq!(f("\\a\\b c", PathFormat::FileUrl, os), "file:///a/b%20c");
    }

    #[test]
    fn relative_paths_climb_with_dotdot() {
        for os in POSIXES {
            assert_eq!(rel("/a/b/c.txt", "/a/d/e", os), "../../b/c.txt");
            assert_eq!(rel("/a/b/c.txt", "/a/b", os), "c.txt");
            assert_eq!(rel("/a/b/c.txt", "/a/b/c.txt/x", os), "..");
            assert_eq!(rel("/a/b", "/a/b", os), ".");
            assert_eq!(rel("/a/B", "/a/b", os), "../B");
        }
    }

    #[test]
    fn relative_paths_on_windows_ignore_case_and_use_backslashes() {
        let os = Os::Windows;
        assert_eq!(rel("C:\\A\\b\\c.txt", "c:\\a\\d", os), "..\\b\\c.txt");
        assert_eq!(
            rel("\\\\srv\\share\\a\\x", "\\\\SRV\\share\\b", os),
            "..\\a\\x"
        );
        assert_eq!(rel("C:\\a\\b", "C:\\a\\b", os), ".");
    }

    #[test]
    fn relative_falls_back_to_the_full_path_without_a_shared_root() {
        assert_eq!(rel("C:\\a\\b.txt", "D:\\a", Os::Windows), "C:\\a\\b.txt");
        assert_eq!(
            rel("\\\\srv\\share\\x", "C:\\a", Os::Windows),
            "\\\\srv\\share\\x"
        );
        assert_eq!(rel("rel/x", "/a", Os::Linux), "rel/x");
        assert_eq!(
            f("/a/b.txt", PathFormat::RelativeToOther, Os::Linux),
            "/a/b.txt"
        );
    }

    #[test]
    fn format_many_puts_each_path_on_its_own_line() {
        let paths = [PathBuf::from("/a/x y.txt"), PathBuf::from("/a/z.txt")];
        assert_eq!(
            format_many(&paths, PathFormat::Name, Os::Linux, None),
            "x y.txt\nz.txt"
        );
        assert_eq!(
            format_many(&paths[..1], PathFormat::Name, Os::Linux, None),
            "x y.txt"
        );
        assert_eq!(
            format_many(
                &paths,
                PathFormat::RelativeToOther,
                Os::Linux,
                Some(Path::new("/a/q"))
            ),
            "../x y.txt\n../z.txt"
        );
    }
}
