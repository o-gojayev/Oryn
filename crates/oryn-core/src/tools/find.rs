use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use regex::{Regex, RegexBuilder};

use crate::search::matcher::build_name_matcher;
use crate::tools::filter::{unix_secs, DateRange, SizeRange};

const MAX_CONTENT_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Clone, Debug, Default)]
pub struct FindQuery {
    pub root: PathBuf,
    pub name: String,
    pub content: String,
    pub case_sensitive: bool,
    pub regex: bool,
    pub hidden: bool,
    pub limit: usize,
    pub size: Option<SizeRange>,
    pub modified: Option<DateRange>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: u64,
    pub line: Option<(usize, String)>,
}

fn name_mode(name: &str, regex: bool) -> &'static str {
    if regex {
        "regex"
    } else if name.contains(['*', '?', '[']) {
        "glob"
    } else {
        "substring"
    }
}

fn content_regex(q: &FindQuery) -> Result<Option<Regex>, String> {
    if q.content.is_empty() {
        return Ok(None);
    }
    let pattern = if q.regex {
        q.content.clone()
    } else {
        regex::escape(&q.content)
    };
    RegexBuilder::new(&pattern)
        .case_insensitive(!q.case_sensitive)
        .build()
        .map(Some)
        .map_err(|e| e.to_string())
}

fn passes_filters(q: &FindQuery, entry: &walkdir::DirEntry, meta: Option<&fs::Metadata>) -> bool {
    if let Some(range) = q.size {
        match meta {
            Some(m) if entry.file_type().is_file() && range.contains(m.len()) => {}
            _ => return false,
        }
    }
    if let Some(range) = q.modified {
        let modified = meta.and_then(|m| m.modified().ok());
        match modified {
            Some(t) if range.contains(unix_secs(t)) => {}
            _ => return false,
        }
    }
    true
}

fn looks_binary(path: &Path) -> bool {
    let mut buf = [0u8; 4096];
    match fs::File::open(path).and_then(|mut f| f.read(&mut buf)) {
        Ok(n) => buf[..n].contains(&0),
        Err(_) => true,
    }
}

fn first_match(path: &Path, re: &Regex) -> Option<(usize, String)> {
    let file = fs::File::open(path).ok()?;
    for (ix, line) in BufReader::new(file).lines().enumerate() {
        let line = line.ok()?;
        if re.is_match(&line) {
            let text: String = line.trim().chars().take(200).collect();
            return Some((ix + 1, text));
        }
    }
    None
}

pub fn find(
    q: &FindQuery,
    cancel: &AtomicBool,
    mut on_hit: impl FnMut(Hit),
) -> Result<usize, String> {
    let parts: Vec<String> = q
        .name
        .split(if q.regex { '\u{0}' } else { ' ' })
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    let name_match = if parts.is_empty() {
        None
    } else {
        Some(build_name_matcher(
            &parts,
            name_mode(&q.name, q.regex),
            q.case_sensitive,
        )?)
    };
    let content = content_regex(q)?;
    if name_match.is_none() && content.is_none() && q.size.is_none() && q.modified.is_none() {
        return Ok(0);
    }
    let limit = if q.limit == 0 { 5000 } else { q.limit };
    let mut found = 0;
    let mut walker = walkdir::WalkDir::new(&q.root)
        .min_depth(1)
        .follow_links(false)
        .into_iter();
    while let Some(entry) = walker.next() {
        let Ok(entry) = entry else { continue };
        if cancel.load(Ordering::Relaxed) || found >= limit {
            break;
        }
        let name = entry.file_name().to_string_lossy();
        let is_dir = entry.file_type().is_dir();
        let meta = entry.metadata().ok();
        if !q.hidden && crate::hidden::is_hidden(&name, meta.as_ref()) {
            if is_dir {
                walker.skip_current_dir();
            }
            continue;
        }
        if let Some(m) = &name_match {
            if !m(&name, is_dir) {
                continue;
            }
        }
        if !passes_filters(q, &entry, meta.as_ref()) {
            continue;
        }
        let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let line = match &content {
            None => None,
            Some(re) => {
                if is_dir || !entry.file_type().is_file() || size > MAX_CONTENT_BYTES {
                    continue;
                }
                if looks_binary(entry.path()) {
                    continue;
                }
                match first_match(entry.path(), re) {
                    Some(l) => Some(l),
                    None => continue,
                }
            }
        };
        found += 1;
        on_hit(Hit {
            path: entry.path().to_path_buf(),
            is_dir,
            size: if is_dir { 0 } else { size },
            line,
        });
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::filter::{parse_modified_at, parse_size};
    use chrono::{DateTime, Local, TimeZone};
    use std::path::Path;
    use std::time::{Duration, UNIX_EPOCH};

    fn run(q: &FindQuery) -> Vec<String> {
        let mut v = Vec::new();
        find(q, &AtomicBool::new(false), |h| {
            v.push(
                h.path
                    .strip_prefix(&q.root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
            )
        })
        .unwrap();
        v.sort();
        v
    }

    #[test]
    fn finds_by_name_glob_and_content() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir_all(root.join("src/.git")).unwrap();
        fs::write(
            root.join("src/main.rs"),
            "fn main() {\n    println!(\"Hello\");\n}\n",
        )
        .unwrap();
        fs::write(root.join("src/lib.rs"), "pub fn hello() {}\n").unwrap();
        fs::write(root.join("notes.md"), "hello world\n").unwrap();
        fs::write(root.join("src/.git/HEAD"), "hello\n").unwrap();
        fs::write(root.join("blob.bin"), [0u8, 1, 2, b'h', b'e']).unwrap();

        let mut q = FindQuery {
            root: root.to_path_buf(),
            name: "*.rs".into(),
            ..Default::default()
        };
        assert_eq!(run(&q), ["src/lib.rs", "src/main.rs"]);

        q.name = "MAIN".into();
        assert_eq!(run(&q), ["src/main.rs"]);

        q.name.clear();
        q.content = "hello".into();
        assert_eq!(run(&q), ["notes.md", "src/lib.rs", "src/main.rs"]);

        q.hidden = true;
        assert_eq!(run(&q).len(), 4);

        q.hidden = false;
        q.case_sensitive = true;
        q.content = "Hello".into();
        let mut hits = Vec::new();
        find(&q, &AtomicBool::new(false), |h| hits.push(h)).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].line, Some((2, "println!(\"Hello\");".into())));

        q.content = "(".into();
        assert!(find(&q, &AtomicBool::new(false), |_| {}).is_ok());
        q.regex = true;
        assert!(find(&q, &AtomicBool::new(false), |_| {}).is_err());
        q.content = "fn \\w+\\(\\)".into();
        q.case_sensitive = false;
        assert_eq!(run(&q), ["src/lib.rs", "src/main.rs"]);
    }

    #[test]
    fn empty_query_finds_nothing_and_cancel_stops() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("a"), "").unwrap();
        let q = FindQuery {
            root: tmp.path().to_path_buf(),
            ..Default::default()
        };
        assert_eq!(run(&q), Vec::<String>::new());
        let q = FindQuery {
            name: "a".into(),
            ..q
        };
        assert_eq!(find(&q, &AtomicBool::new(true), |_| {}).unwrap(), 0);
    }

    fn set_mtime(path: &Path, when: DateTime<Local>) {
        let t = UNIX_EPOCH + Duration::from_secs(when.timestamp() as u64);
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(t)
            .unwrap();
    }

    #[test]
    fn size_filter_matches_files_only_and_works_without_a_name() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir_all(root.join("big")).unwrap();
        fs::write(root.join("small.txt"), "x").unwrap();
        fs::write(root.join("big/large.bin"), vec![0u8; 2048]).unwrap();
        fs::write(root.join("old.log"), vec![0u8; 3000]).unwrap();

        let mut q = FindQuery {
            root: root.to_path_buf(),
            size: parse_size(">1 kB").unwrap(),
            ..Default::default()
        };
        assert_eq!(run(&q), ["big/large.bin", "old.log"]);

        q.name = "*.log".into();
        assert_eq!(run(&q), ["old.log"]);

        q.name.clear();
        q.size = parse_size("<2 kB").unwrap();
        assert_eq!(run(&q), ["small.txt"]);
    }

    #[test]
    fn modified_filter_uses_the_entry_time_without_a_name() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let now = Local.with_ymd_and_hms(2026, 12, 1, 12, 0, 0).unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            fs::write(root.join(name), "x").unwrap();
        }
        set_mtime(
            &root.join("a.txt"),
            Local.with_ymd_and_hms(2026, 11, 30, 12, 0, 0).unwrap(),
        );
        set_mtime(
            &root.join("b.txt"),
            Local.with_ymd_and_hms(2026, 11, 20, 12, 0, 0).unwrap(),
        );
        set_mtime(
            &root.join("c.txt"),
            Local.with_ymd_and_hms(2026, 10, 15, 12, 0, 0).unwrap(),
        );

        let mut q = FindQuery {
            root: root.to_path_buf(),
            modified: parse_modified_at(">2026-11-01", now).unwrap(),
            ..Default::default()
        };
        assert_eq!(run(&q), ["a.txt", "b.txt"]);

        q.modified = parse_modified_at("<2026-11-25", now).unwrap();
        assert_eq!(run(&q), ["b.txt", "c.txt"]);

        q.modified = parse_modified_at("2026-11-10..2026-11-20", now).unwrap();
        assert_eq!(run(&q), ["b.txt"]);

        q.modified = parse_modified_at("2d", now).unwrap();
        assert_eq!(run(&q), ["a.txt"]);

        q.modified = parse_modified_at("3w", now).unwrap();
        assert_eq!(run(&q), ["a.txt", "b.txt"]);

        q.name = "*.txt".into();
        q.size = parse_size("1 B..1 kB").unwrap();
        assert_eq!(run(&q), ["a.txt", "b.txt"]);
    }
}
