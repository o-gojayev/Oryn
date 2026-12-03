use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::git::query::{parse_git_blame_porcelain, GitBlameLine};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub staged: char,
    pub unstaged: char,
}

impl Change {
    pub fn is_staged(&self) -> bool {
        !matches!(self.staged, ' ' | '?')
    }

    pub fn is_unstaged(&self) -> bool {
        self.unstaged != ' '
    }

    pub fn label(&self) -> &'static str {
        let c = if self.is_staged() {
            self.staged
        } else {
            self.unstaged
        };
        match c {
            'M' => "Modified",
            'A' => "Added",
            'D' => "Deleted",
            'R' => "Renamed",
            'C' => "Copied",
            'U' => "Conflict",
            '?' => "Untracked",
            _ => "Changed",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub hash: String,
    pub author: String,
    pub when: String,
    pub subject: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Hunk,
    Context,
    Added,
    Removed,
    Meta,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: LineKind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

fn command(root: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .env("GIT_LITERAL_PATHSPECS", "1");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}

pub fn run(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = command(root, args).output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "Git is not installed.".to_string()
        } else {
            e.to_string()
        }
    })?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() {
            format!("git {} failed", args.first().unwrap_or(&""))
        } else {
            err
        })
    }
}

pub fn root(dir: &Path) -> Option<PathBuf> {
    run(dir, &["rev-parse", "--show-toplevel"])
        .ok()
        .map(|s| PathBuf::from(s.trim()))
        .filter(|p| !p.as_os_str().is_empty())
}

pub fn parse_status(raw: &str) -> Status {
    let mut status = Status::default();
    let mut parts = raw.split('\0').peekable();
    while let Some(entry) = parts.next() {
        if let Some(head) = entry.strip_prefix("## ") {
            let (names, counts) = match head.find(" [") {
                Some(i) => (
                    &head[..i],
                    head.get(i + 2..head.len().saturating_sub(1)).unwrap_or(""),
                ),
                None => (head, ""),
            };
            match names.split_once("...") {
                Some((b, u)) => {
                    status.branch = b.into();
                    status.upstream = Some(u.into());
                }
                None => {
                    status.branch = names
                        .strip_prefix("No commits yet on ")
                        .unwrap_or(names)
                        .into()
                }
            }
            for part in counts.split(", ") {
                if let Some(n) = part.strip_prefix("ahead ") {
                    status.ahead = n.parse().unwrap_or(0);
                } else if let Some(n) = part.strip_prefix("behind ") {
                    status.behind = n.parse().unwrap_or(0);
                }
            }
            continue;
        }
        if entry.len() < 4 {
            continue;
        }
        let mut chars = entry.chars();
        let staged = chars.next().unwrap_or(' ');
        let unstaged = chars.next().unwrap_or(' ');
        if matches!(staged, 'R' | 'C') || matches!(unstaged, 'R' | 'C') {
            parts.next();
        }
        let Some(path) = entry.get(3..) else {
            continue;
        };
        status.changes.push(Change {
            path: path.to_string(),
            staged,
            unstaged,
        });
    }
    status
}

pub fn status(root: &Path) -> Result<Status, String> {
    run(root, &["status", "--porcelain=v1", "-b", "-z", "-uall"]).map(|s| parse_status(&s))
}

pub fn stage(root: &Path, paths: &[String]) -> Result<(), String> {
    let mut args = vec!["add", "-A", "--"];
    args.extend(paths.iter().map(String::as_str));
    run(root, &args).map(|_| ())
}

pub fn unstage(root: &Path, paths: &[String]) -> Result<(), String> {
    let mut args = vec!["reset", "-q", "HEAD", "--"];
    args.extend(paths.iter().map(String::as_str));
    match run(root, &args) {
        Ok(_) => Ok(()),
        Err(_) => {
            let mut args = vec!["rm", "--cached", "-q", "-r", "--"];
            args.extend(paths.iter().map(String::as_str));
            run(root, &args).map(|_| ())
        }
    }
}

pub fn discard(root: &Path, change: &Change) -> Result<(), String> {
    if change.unstaged == '?' {
        let p = root.join(&change.path);
        return if p.is_dir() {
            std::fs::remove_dir_all(p)
        } else {
            std::fs::remove_file(p)
        }
        .map_err(|e| e.to_string());
    }
    run(root, &["checkout", "--", &change.path]).map(|_| ())
}

pub fn commit(root: &Path, message: &str) -> Result<String, String> {
    if message.trim().is_empty() {
        return Err("Write a commit message first.".into());
    }
    run(root, &["commit", "-q", "-m", message])?;
    run(root, &["rev-parse", "--short", "HEAD"]).map(|s| s.trim().to_string())
}

pub fn branches(root: &Path) -> Result<Vec<String>, String> {
    Ok(run(root, &["branch", "--format=%(refname:short)"])?
        .lines()
        .map(str::to_string)
        .filter(|l| !l.is_empty())
        .collect())
}

pub fn checkout(root: &Path, branch: &str, create: bool) -> Result<(), String> {
    if create {
        run(root, &["checkout", "-q", "-b", branch])
    } else {
        run(root, &["checkout", "-q", branch])
    }
    .map(|_| ())
}

pub fn pull(root: &Path) -> Result<String, String> {
    run(root, &["pull", "--ff-only"]).map(|s| s.trim().to_string())
}

pub fn push(root: &Path) -> Result<String, String> {
    run(root, &["push"]).map(|s| s.trim().to_string())
}

pub fn log(root: &Path, limit: usize) -> Result<Vec<Commit>, String> {
    let n = format!("-{limit}");
    let raw = run(
        root,
        &[
            "log",
            &n,
            "--date=relative",
            "--format=%h%x1f%an%x1f%ad%x1f%s%x1e",
        ],
    )?;
    Ok(raw
        .split('\x1e')
        .filter_map(|rec| {
            let f: Vec<&str> = rec.trim().split('\x1f').collect();
            (f.len() == 4).then(|| Commit {
                hash: f[0].into(),
                author: f[1].into(),
                when: f[2].into(),
                subject: f[3].into(),
            })
        })
        .collect())
}

pub fn parse_diff(raw: &str) -> Vec<DiffLine> {
    let mut out = Vec::new();
    let (mut old, mut new) = (0u32, 0u32);
    let mut in_hunk = false;
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("@@") {
            let mut nums = rest.split_whitespace();
            let parse = |s: Option<&str>, sign: char| {
                s.and_then(|s| s.strip_prefix(sign))
                    .and_then(|s| s.split(',').next())
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0)
            };
            old = parse(nums.next(), '-');
            new = parse(nums.next(), '+');
            in_hunk = true;
            out.push(DiffLine {
                kind: LineKind::Hunk,
                old: None,
                new: None,
                text: line.to_string(),
            });
            continue;
        }
        if !in_hunk {
            out.push(DiffLine {
                kind: LineKind::Meta,
                old: None,
                new: None,
                text: line.to_string(),
            });
            continue;
        }
        let (kind, o, n) = match line.chars().next() {
            Some('+') => {
                new += 1;
                (LineKind::Added, None, Some(new - 1))
            }
            Some('-') => {
                old += 1;
                (LineKind::Removed, Some(old - 1), None)
            }
            Some('\\') => (LineKind::Meta, None, None),
            _ => {
                old += 1;
                new += 1;
                (LineKind::Context, Some(old - 1), Some(new - 1))
            }
        };
        out.push(DiffLine {
            kind,
            old: o,
            new: n,
            text: line.get(1..).unwrap_or("").to_string(),
        });
    }
    out
}

pub fn diff(root: &Path, change: &Change) -> Result<Vec<DiffLine>, String> {
    let raw = if change.unstaged == '?' {
        let full = root.join(&change.path);
        let text = std::fs::read(&full).map_err(|e| e.to_string())?;
        if text.contains(&0) {
            return Ok(vec![DiffLine {
                kind: LineKind::Meta,
                old: None,
                new: None,
                text: "Binary file".into(),
            }]);
        }
        let text = String::from_utf8_lossy(&text);
        let lines: Vec<&str> = text.lines().collect();
        let mut s = format!("@@ -0,0 +1,{} @@\n", lines.len());
        for l in lines {
            s.push('+');
            s.push_str(l);
            s.push('\n');
        }
        s
    } else if change.is_staged() && !change.is_unstaged() {
        run(
            root,
            &["diff", "--cached", "--no-color", "--", &change.path],
        )?
    } else {
        run(root, &["diff", "--no-color", "--", &change.path])?
    };
    Ok(parse_diff(&raw))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileCommit {
    pub id: String,
    pub path: String,
    pub commit: Commit,
}

const NOT_TRACKED: &str = "This file is not in Git yet.";

fn split_file(file: &Path) -> Result<(&Path, String), String> {
    let dir = match file.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let name = file.file_name().ok_or("Not a file.")?;
    Ok((dir, name.to_string_lossy().into_owned()))
}

fn tracked(dir: &Path, name: &str) -> Result<(), String> {
    run(
        dir,
        &[
            "--literal-pathspecs",
            "ls-files",
            "--error-unmatch",
            "--",
            name,
        ],
    )
    .map(|_| ())
    .map_err(|_| NOT_TRACKED.to_string())
}

pub fn file_log(file: &Path, limit: usize) -> Result<Vec<FileCommit>, String> {
    let (dir, name) = split_file(file)?;
    tracked(dir, &name)?;
    let n = format!("-{limit}");
    let raw = run(
        dir,
        &[
            "--literal-pathspecs",
            "log",
            "-z",
            "--follow",
            "--name-only",
            &n,
            "--date=relative",
            "--format=%x1e%H%x1f%h%x1f%an%x1f%ad%x1f%s%x1f",
            "--",
            &name,
        ],
    )?;
    Ok(raw
        .split('\x1e')
        .filter_map(|rec| {
            let f: Vec<&str> = rec.split('\x1f').collect();
            (f.len() == 6).then(|| FileCommit {
                id: f[0].trim().into(),
                path: path_field(f[5]).into(),
                commit: Commit {
                    hash: f[1].into(),
                    author: f[2].into(),
                    when: f[3].into(),
                    subject: f[4].into(),
                },
            })
        })
        .collect())
}

fn path_field(raw: &str) -> &str {
    let raw = raw.trim_start_matches('\0');
    let raw = raw.strip_prefix('\n').unwrap_or(raw);
    raw.split('\0').next().unwrap_or("")
}

pub fn blame(file: &Path) -> Result<Vec<GitBlameLine>, String> {
    let (dir, name) = split_file(file)?;
    tracked(dir, &name)?;
    let raw = run(
        dir,
        &[
            "--literal-pathspecs",
            "blame",
            "--line-porcelain",
            "--",
            &name,
        ],
    )?;
    Ok(parse_git_blame_porcelain(&raw))
}

pub fn diff_head(file: &Path) -> Result<Vec<DiffLine>, String> {
    let (dir, name) = split_file(file)?;
    tracked(dir, &name)?;
    let raw = run(
        dir,
        &[
            "--literal-pathspecs",
            "diff",
            "--no-color",
            "HEAD",
            "--",
            &name,
        ],
    )?;
    Ok(parse_diff(&raw))
}

pub fn show_file_at(file: &Path, commit: &FileCommit) -> Result<Vec<DiffLine>, String> {
    let id = commit.id.as_str();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Not a commit.".into());
    }
    let (dir, name) = split_file(file)?;
    let (dir, name) = match root(dir) {
        Some(top) if !commit.path.is_empty() => (top, commit.path.clone()),
        _ => (dir.to_path_buf(), name),
    };
    let raw = run(
        &dir,
        &[
            "--literal-pathspecs",
            "show",
            "--no-color",
            "--diff-merges=first-parent",
            "--format=",
            id,
            "--",
            &name,
        ],
    )?;
    Ok(parse_diff(&raw))
}

pub fn ymd(epoch: i64) -> String {
    chrono::DateTime::from_timestamp(epoch, 0)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn parses_porcelain_status() {
        let raw = "## main...origin/main [ahead 2, behind 1]\0M  src/a.rs\0 M b.txt\0R  new.rs\0old.rs\0?? notes/x.md\0";
        let s = parse_status(raw);
        assert_eq!(s.branch, "main");
        assert_eq!(s.upstream.as_deref(), Some("origin/main"));
        assert_eq!((s.ahead, s.behind), (2, 1));
        assert_eq!(s.changes.len(), 4);
        assert!(s.changes[0].is_staged() && !s.changes[0].is_unstaged());
        assert!(!s.changes[1].is_staged() && s.changes[1].is_unstaged());
        assert_eq!(s.changes[2].path, "new.rs");
        assert_eq!(s.changes[2].label(), "Renamed");
        assert_eq!(s.changes[3].label(), "Untracked");
        assert!(!s.changes[3].is_staged());
        let fresh = parse_status("## No commits yet on main\0");
        assert_eq!(fresh.branch, "main");
    }

    #[test]
    fn parses_unified_diff() {
        let raw = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -3,3 +3,3 @@ fn x\n a\n-b\n+c\n d\n";
        let d = parse_diff(raw);
        assert_eq!(d[0].kind, LineKind::Meta);
        assert_eq!(d[3].kind, LineKind::Hunk);
        assert_eq!((d[4].old, d[4].new), (Some(3), Some(3)));
        assert_eq!((d[5].kind, d[5].old), (LineKind::Removed, Some(4)));
        assert_eq!((d[6].kind, d[6].new), (LineKind::Added, Some(4)));
        assert_eq!((d[7].old, d[7].new), (Some(5), Some(5)));
        assert_eq!(d[6].text, "c");
    }

    #[test]
    fn round_trips_against_real_git() {
        if run(Path::new("."), &["--version"]).is_err() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let r = tmp.path();
        run(r, &["init", "-q", "-b", "main"]).unwrap();
        run(r, &["config", "user.email", "t@example.com"]).unwrap();
        run(r, &["config", "user.name", "T"]).unwrap();
        run(r, &["config", "commit.gpgsign", "false"]).unwrap();
        fs::write(r.join("a.txt"), "one\n").unwrap();
        assert_eq!(
            fs::canonicalize(root(r).unwrap()).unwrap(),
            fs::canonicalize(r).unwrap()
        );
        let s = status(r).unwrap();
        assert_eq!(s.changes[0].label(), "Untracked");
        assert_eq!(diff(r, &s.changes[0]).unwrap().last().unwrap().text, "one");
        stage(r, &["a.txt".into()]).unwrap();
        assert!(status(r).unwrap().changes[0].is_staged());
        unstage(r, &["a.txt".into()]).unwrap();
        assert!(!status(r).unwrap().changes[0].is_staged());
        stage(r, &["a.txt".into()]).unwrap();
        assert!(commit(r, " ").is_err());
        commit(r, "first").unwrap();
        fs::write(r.join("a.txt"), "two\n").unwrap();
        let s = status(r).unwrap();
        let d = diff(r, &s.changes[0]).unwrap();
        assert!(d
            .iter()
            .any(|l| l.kind == LineKind::Added && l.text == "two"));
        discard(r, &s.changes[0]).unwrap();
        assert!(status(r).unwrap().changes.is_empty());
        checkout(r, "feature", true).unwrap();
        assert_eq!(branches(r).unwrap(), ["feature", "main"]);
        assert_eq!(log(r, 5).unwrap()[0].subject, "first");
        assert!(root(&std::env::temp_dir().join("definitely-not-a-repo-oryn")).is_none());
    }

    fn history_repo() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let r = tmp.path();
        run(r, &["init", "-q", "-b", "main"]).unwrap();
        run(r, &["config", "user.email", "t@example.com"]).unwrap();
        run(r, &["config", "user.name", "T"]).unwrap();
        run(r, &["config", "commit.gpgsign", "false"]).unwrap();
        tmp
    }

    fn commit_all(r: &Path, message: &str) {
        run(r, &["add", "-A"]).unwrap();
        run(r, &["commit", "-q", "-m", message]).unwrap();
    }

    #[test]
    fn file_log_lists_commits_newest_first_and_follows_renames() {
        let tmp = history_repo();
        let r = tmp.path();
        fs::write(r.join("old.txt"), "one\n").unwrap();
        commit_all(r, "add old");
        run(r, &["mv", "old.txt", "new.txt"]).unwrap();
        fs::write(r.join("new.txt"), "one\ntwo\n").unwrap();
        commit_all(r, "rename and extend");
        fs::write(r.join("other.txt"), "x\n").unwrap();
        commit_all(r, "unrelated");

        let log = file_log(&r.join("new.txt"), 10).unwrap();
        let subjects: Vec<&str> = log.iter().map(|c| c.commit.subject.as_str()).collect();
        assert_eq!(subjects, ["rename and extend", "add old"]);
        assert_eq!(log[0].id.len(), 40);
        assert!(log[0].id.starts_with(&log[0].commit.hash));
        assert_eq!(file_log(&r.join("new.txt"), 1).unwrap().len(), 1);
    }

    #[test]
    fn file_log_of_a_file_git_does_not_track_is_an_error() {
        let tmp = history_repo();
        let r = tmp.path();
        fs::write(r.join("a.txt"), "one\n").unwrap();
        commit_all(r, "first");
        fs::write(r.join("free.txt"), "new\n").unwrap();
        assert_eq!(
            file_log(&r.join("free.txt"), 10).unwrap_err(),
            "This file is not in Git yet."
        );
    }

    #[test]
    fn blame_names_the_commit_and_author_of_each_line() {
        let tmp = history_repo();
        let r = tmp.path();
        fs::write(r.join("a.txt"), "a\nb\n").unwrap();
        commit_all(r, "first");
        fs::write(r.join("a.txt"), "a\nb2\n").unwrap();
        commit_all(r, "second");
        fs::write(r.join("a.txt"), "a\nb2\nc\n").unwrap();

        let lines = blame(&r.join("a.txt")).unwrap();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].line_num, 1);
        assert_eq!(lines[0].summary, "first");
        assert_eq!(lines[0].author, "T");
        assert_eq!(lines[0].content, "a");
        assert_eq!(lines[1].summary, "second");
        assert_eq!(lines[1].content, "b2");
        assert_eq!(lines[1].commit_short.len(), 8);
        assert!(lines[2].commit_hash.chars().all(|c| c == '0'));
    }

    #[test]
    fn blame_of_an_untracked_file_is_an_error() {
        let tmp = history_repo();
        let r = tmp.path();
        fs::write(r.join("free.txt"), "new\n").unwrap();
        assert_eq!(
            blame(&r.join("free.txt")).unwrap_err(),
            "This file is not in Git yet."
        );
    }

    #[test]
    fn diff_head_joins_staged_and_unstaged_changes() {
        let tmp = history_repo();
        let r = tmp.path();
        fs::write(r.join("a.txt"), "one\n").unwrap();
        commit_all(r, "first");
        fs::write(r.join("a.txt"), "two\n").unwrap();
        run(r, &["add", "a.txt"]).unwrap();
        fs::write(r.join("a.txt"), "three\n").unwrap();

        let d = diff_head(&r.join("a.txt")).unwrap();
        assert!(d
            .iter()
            .any(|l| l.kind == LineKind::Removed && l.text == "one"));
        assert!(d
            .iter()
            .any(|l| l.kind == LineKind::Added && l.text == "three"));
        assert!(!d.iter().any(|l| l.text == "two"));
    }

    #[test]
    fn diff_head_of_an_untracked_file_is_an_error() {
        let tmp = history_repo();
        let r = tmp.path();
        fs::write(r.join("a.txt"), "one\n").unwrap();
        commit_all(r, "first");
        fs::write(r.join("free.txt"), "new\n").unwrap();
        assert_eq!(
            diff_head(&r.join("free.txt")).unwrap_err(),
            "This file is not in Git yet."
        );
    }

    #[test]
    fn show_file_at_lists_only_what_that_commit_changed_in_the_file() {
        let tmp = history_repo();
        let r = tmp.path();
        fs::write(r.join("a.txt"), "one\n").unwrap();
        commit_all(r, "first");
        fs::write(r.join("a.txt"), "two\n").unwrap();
        fs::write(r.join("b.txt"), "x\n").unwrap();
        commit_all(r, "second");

        let file = r.join("a.txt");
        let log = file_log(&file, 10).unwrap();
        let second = show_file_at(&file, &log[0]).unwrap();
        assert!(second
            .iter()
            .any(|l| l.kind == LineKind::Added && l.text == "two"));
        assert!(second
            .iter()
            .any(|l| l.kind == LineKind::Removed && l.text == "one"));
        assert!(!second.iter().any(|l| l.text == "x"));

        let first = show_file_at(&file, &log[1]).unwrap();
        assert!(first
            .iter()
            .any(|l| l.kind == LineKind::Added && l.text == "one"));
        let bad = FileCommit {
            id: "not a hash".into(),
            ..log[0].clone()
        };
        assert!(show_file_at(&file, &bad).is_err());
    }

    #[test]
    fn a_commit_from_before_a_rename_still_shows_its_change() {
        let tmp = history_repo();
        let r = tmp.path();
        fs::create_dir(r.join("docs")).unwrap();
        fs::write(r.join("docs/ old name's.txt"), "one\n").unwrap();
        commit_all(r, "add old");
        run(r, &["mv", "docs/ old name's.txt", "new.txt"]).unwrap();
        commit_all(r, "move");

        let file = r.join("new.txt");
        let log = file_log(&file, 10).unwrap();
        assert_eq!(log[0].path, "new.txt");
        assert_eq!(log[1].path, "docs/ old name's.txt");
        let old = show_file_at(&file, &log[1]).unwrap();
        assert!(old
            .iter()
            .any(|l| l.kind == LineKind::Added && l.text == "one"));
    }

    #[test]
    fn ymd_formats_unix_seconds_as_local_dates() {
        use chrono::TimeZone;
        let noon = chrono::Local
            .with_ymd_and_hms(2000, 2, 29, 12, 0, 0)
            .unwrap()
            .timestamp();
        assert_eq!(ymd(noon), "2000-02-29");
    }

    #[test]
    fn a_path_without_a_file_name_is_not_a_file() {
        assert_eq!(file_log(Path::new("/"), 5).unwrap_err(), "Not a file.");
        assert_eq!(blame(Path::new("/")).unwrap_err(), "Not a file.");
    }

    #[test]
    fn show_file_at_reads_the_file_in_place_when_the_commit_names_no_path() {
        let tmp = history_repo();
        let r = tmp.path();
        fs::write(r.join("a.txt"), "one\n").unwrap();
        commit_all(r, "first");
        fs::write(r.join("a.txt"), "two\n").unwrap();
        commit_all(r, "second");

        let file = r.join("a.txt");
        let log = file_log(&file, 10).unwrap();
        let plain = show_file_at(&file, &log[0]).unwrap();
        let unnamed = FileCommit {
            path: String::new(),
            ..log[0].clone()
        };
        assert_eq!(show_file_at(&file, &unnamed).unwrap(), plain);
        assert!(plain
            .iter()
            .any(|l| l.kind == LineKind::Added && l.text == "two"));
    }

    fn modified_repo(files: &[&str]) -> tempfile::TempDir {
        let tmp = history_repo();
        let r = tmp.path();
        for f in files {
            fs::write(r.join(f), "old\n").unwrap();
        }
        commit_all(r, "first");
        for f in files {
            fs::write(r.join(f), "my work\n").unwrap();
        }
        tmp
    }

    fn change_named(r: &Path, path: &str) -> Change {
        status(r)
            .unwrap()
            .changes
            .into_iter()
            .find(|c| c.path == path)
            .unwrap()
    }

    #[test]
    fn discard_touches_only_the_named_file_when_its_name_has_brackets() {
        let tmp = modified_repo(&["[id].tsx", "i.tsx"]);
        let r = tmp.path();
        discard(r, &change_named(r, "[id].tsx")).unwrap();
        assert_eq!(fs::read_to_string(r.join("i.tsx")).unwrap(), "my work\n");
        let back = fs::read_to_string(r.join("[id].tsx")).unwrap();
        assert_eq!(back.trim_end(), "old");
    }

    #[cfg(not(windows))]
    #[test]
    fn discard_touches_only_the_named_file_when_its_name_has_a_star() {
        let tmp = modified_repo(&["*.txt", "notes.txt"]);
        let r = tmp.path();
        discard(r, &change_named(r, "*.txt")).unwrap();
        assert_eq!(
            fs::read_to_string(r.join("notes.txt")).unwrap(),
            "my work\n"
        );
    }

    #[test]
    fn stage_touches_only_the_named_file_when_its_name_has_brackets() {
        let tmp = modified_repo(&["[id].tsx", "i.tsx"]);
        let r = tmp.path();
        stage(r, &["[id].tsx".into()]).unwrap();
        let staged: Vec<String> = status(r)
            .unwrap()
            .changes
            .into_iter()
            .filter(|c| c.is_staged())
            .map(|c| c.path)
            .collect();
        assert_eq!(staged, ["[id].tsx"]);
    }

    #[test]
    fn status_reads_an_unstaged_rename_without_listing_its_old_name() {
        let tmp = history_repo();
        let r = tmp.path();
        fs::write(
            r.join("ab日.txt"),
            "some text long enough to be similar\n1\n2\n3\n",
        )
        .unwrap();
        commit_all(r, "first");
        fs::rename(r.join("ab日.txt"), r.join("new.txt")).unwrap();
        run(r, &["add", "-N", "new.txt"]).unwrap();
        let s = status(r).unwrap();
        assert_eq!(s.changes.len(), 1, "{:?}", s.changes);
        assert_eq!(s.changes[0].path, "new.txt");
        assert_eq!(s.changes[0].label(), "Renamed");
    }

    #[test]
    fn parse_status_skips_the_old_name_of_a_rename_in_the_second_column() {
        let s = parse_status("## main\0 R new.rs\0old.rs\0?? x.md\0");
        assert_eq!(s.changes.len(), 2);
        assert_eq!(s.changes[0].path, "new.rs");
        assert!(!s.changes[0].is_staged() && s.changes[0].is_unstaged());
        assert_eq!(s.changes[1].path, "x.md");
    }

    #[test]
    fn parse_status_reads_malformed_text_without_a_crash() {
        assert_eq!(parse_status("## x [").branch, "x");
        assert!(parse_status("a日\0").changes.is_empty());
    }
}
