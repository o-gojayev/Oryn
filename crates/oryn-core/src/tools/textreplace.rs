use std::collections::HashSet;
use std::fs;
use std::io::{self, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use regex::{Regex, RegexBuilder};

use crate::services::fs_rename::{entry_id, EntryId};

const MAX_BYTES: u64 = 25 * 1024 * 1024;

#[derive(Clone, Debug, Default)]
pub struct ReplaceQuery {
    pub root: PathBuf,
    pub find: String,
    pub replace: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub glob: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMatch {
    pub path: PathBuf,
    pub count: usize,
    pub sample: Vec<(usize, String, String)>,
}

fn pattern(q: &ReplaceQuery) -> Result<Regex, String> {
    if q.find.is_empty() {
        return Err("Type the text to find.".into());
    }
    let p = if q.regex {
        q.find.clone()
    } else {
        regex::escape(&q.find)
    };
    RegexBuilder::new(&p)
        .case_insensitive(!q.case_sensitive)
        .multi_line(true)
        .build()
        .map_err(|e| e.to_string())
}

fn glob(q: &ReplaceQuery) -> Result<Option<globset::GlobMatcher>, String> {
    let g = q.glob.trim();
    if g.is_empty() || g == "*" {
        return Ok(None);
    }
    globset::GlobBuilder::new(g)
        .case_insensitive(true)
        .build()
        .map(|g| Some(g.compile_matcher()))
        .map_err(|e| e.to_string())
}

fn replacement(q: &ReplaceQuery) -> String {
    if q.regex {
        q.replace.clone()
    } else {
        q.replace.replace('$', "$$")
    }
}

fn files(q: &ReplaceQuery) -> Result<impl Iterator<Item = PathBuf>, String> {
    let g = glob(q)?;
    Ok(walkdir::WalkDir::new(&q.root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            e.depth() == 0
                || !crate::hidden::is_hidden(
                    &e.file_name().to_string_lossy(),
                    e.metadata().ok().as_ref(),
                )
        })
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .filter(|e| e.metadata().map(|m| m.len() <= MAX_BYTES).unwrap_or(false))
        .filter(move |e| g.as_ref().is_none_or(|g| g.is_match(e.file_name())))
        .map(|e| e.into_path()))
}

fn read_text(p: &Path) -> Option<String> {
    let bytes = fs::read(p).ok()?;
    if bytes.iter().take(8192).any(|b| *b == 0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

pub fn preview(q: &ReplaceQuery, cancel: &AtomicBool) -> Result<Vec<FileMatch>, String> {
    let re = pattern(q)?;
    let rep = replacement(q);
    let mut out = Vec::new();
    for path in files(q)? {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let Some(text) = read_text(&path) else {
            continue;
        };
        let count = re.find_iter(&text).count();
        if count == 0 {
            continue;
        }
        let sample = text
            .lines()
            .enumerate()
            .filter(|(_, l)| re.is_match(l))
            .take(3)
            .map(|(i, l)| {
                let before: String = l.trim().chars().take(160).collect();
                let after: String = re
                    .replace_all(l.trim(), rep.as_str())
                    .chars()
                    .take(160)
                    .collect();
                (i + 1, before, after)
            })
            .collect();
        out.push(FileMatch {
            path,
            count,
            sample,
        });
    }
    Ok(out)
}

pub fn apply(
    q: &ReplaceQuery,
    targets: &[PathBuf],
) -> Result<(usize, Vec<(String, String)>), String> {
    let re = pattern(q)?;
    let rep = replacement(q);
    let mut changed = 0;
    let mut failed = Vec::new();
    let mut written = HashSet::new();
    for path in targets {
        if !identity(path).is_none_or(|id| written.insert(id)) {
            continue;
        }
        let Some(text) = read_text(path) else {
            failed.push((path.display().to_string(), "not a text file".into()));
            continue;
        };
        let next = re.replace_all(&text, rep.as_str());
        if next == text {
            continue;
        }
        match write_in_place(path, &text, &next) {
            Ok(()) => changed += 1,
            Err(e) => failed.push((path.display().to_string(), e)),
        }
    }
    Ok((changed, failed))
}

fn identity(path: &Path) -> Option<EntryId> {
    entry_id(path, &fs::metadata(path).ok()?)
}

trait TextFile {
    fn put(&mut self, text: &str) -> io::Result<()>;
}

impl TextFile for fs::File {
    fn put(&mut self, text: &str) -> io::Result<()> {
        self.seek(io::SeekFrom::Start(0))?;
        self.write_all(text.as_bytes())?;
        self.set_len(text.len() as u64)
    }
}

fn write_in_place(path: &Path, old: &str, new: &str) -> Result<(), String> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    rewrite(&mut file, old, new, || {
        rescue(&std::env::temp_dir(), path, old)
    })
}

fn rewrite(
    file: &mut impl TextFile,
    old: &str,
    new: &str,
    rescue: impl FnOnce() -> io::Result<PathBuf>,
) -> Result<(), String> {
    let Err(error) = file.put(new) else {
        return Ok(());
    };
    if file.put(old).is_ok() {
        return Err(error.to_string());
    }
    match rescue() {
        Ok(saved) => Err(format!(
            "{error}. The old text is saved in {}",
            saved.display()
        )),
        Err(lost) => Err(format!("{error}. The old text could not be saved: {lost}")),
    }
}

fn rescue(dir: &Path, path: &Path, old: &str) -> io::Result<PathBuf> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let short = &name[..name.floor_char_boundary(100)];
    let saved = dir.join(format!("oryn-{}-{stamp}-{short}", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&saved)?.write_all(old.as_bytes())?;
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_and_replaces() {
        let tmp = tempfile::tempdir().unwrap();
        let r = tmp.path();
        fs::create_dir_all(r.join("src/.hidden")).unwrap();
        fs::write(r.join("src/a.rs"), "let colour = 1;\nlet Colour = 2;\n").unwrap();
        fs::write(r.join("src/b.txt"), "colour colour\n").unwrap();
        fs::write(r.join("src/.hidden/c.rs"), "colour\n").unwrap();
        fs::write(r.join("bin.dat"), [0u8, b'c', b'o']).unwrap();
        let mut q = ReplaceQuery {
            root: r.to_path_buf(),
            find: "colour".into(),
            replace: "color$1".into(),
            ..Default::default()
        };
        let hits = preview(&q, &AtomicBool::new(false)).unwrap();
        assert_eq!(hits.len(), 2);
        let a = hits.iter().find(|h| h.path.ends_with("a.rs")).unwrap();
        assert_eq!(a.count, 2);
        assert_eq!(a.sample[0].2, "let color$1 = 1;");

        q.glob = "*.rs".into();
        q.case_sensitive = true;
        q.replace = "color".into();
        let hits = preview(&q, &AtomicBool::new(false)).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].count, 1);
        let targets: Vec<_> = hits.into_iter().map(|h| h.path).collect();
        assert_eq!(apply(&q, &targets).unwrap().0, 1);
        assert_eq!(
            fs::read_to_string(r.join("src/a.rs")).unwrap(),
            "let color = 1;\nlet Colour = 2;\n"
        );

        q.regex = true;
        q.glob.clear();
        q.find = r"(\w+) (\w+)".into();
        q.replace = "$2 $1".into();
        let t = [r.join("src/b.txt")];
        apply(&q, &t).unwrap();
        assert_eq!(fs::read_to_string(&t[0]).unwrap(), "colour colour\n");
        q.find.clear();
        assert!(preview(&q, &AtomicBool::new(false)).is_err());
    }

    struct FakeFile {
        fails: usize,
        text: String,
    }

    impl TextFile for FakeFile {
        fn put(&mut self, text: &str) -> io::Result<()> {
            if self.fails == 0 {
                self.text = text.into();
                return Ok(());
            }
            self.fails -= 1;
            self.text = "half".into();
            Err(io::Error::from(io::ErrorKind::StorageFull))
        }
    }

    fn fake(fails: usize) -> FakeFile {
        FakeFile {
            fails,
            text: "old".into(),
        }
    }

    #[test]
    fn a_failed_write_puts_the_old_text_back() {
        let mut file = fake(1);
        let err = rewrite(&mut file, "old", "new", || unreachable!()).unwrap_err();
        assert_eq!(file.text, "old");
        assert!(!err.contains("saved"));
    }

    #[test]
    fn when_the_old_text_cannot_go_back_it_is_saved_and_named() {
        let tmp = tempfile::tempdir().unwrap();
        let mut file = fake(2);
        let err = rewrite(&mut file, "old", "new", || {
            rescue(tmp.path(), Path::new("/x/notes.txt"), "old")
        })
        .unwrap_err();
        let saved = fs::read_dir(tmp.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert!(saved.to_string_lossy().ends_with("notes.txt"));
        assert_eq!(fs::read_to_string(&saved).unwrap(), "old");
        assert!(err.contains(&saved.display().to_string()));
    }

    #[test]
    fn a_long_name_still_fits_in_the_saved_file_name() {
        let tmp = tempfile::tempdir().unwrap();
        let long = "\u{1F600}".repeat(62);
        let saved = rescue(tmp.path(), Path::new(&long), "old").unwrap();
        assert!(saved.file_name().unwrap().len() < 160);
        assert_eq!(fs::read_to_string(saved).unwrap(), "old");
    }

    #[test]
    fn when_the_old_text_cannot_be_saved_the_error_says_so() {
        let mut file = fake(2);
        let err = rewrite(&mut file, "old", "new", || {
            rescue(Path::new("/no/such/dir"), Path::new("notes.txt"), "old")
        })
        .unwrap_err();
        assert!(err.contains("could not be saved"));
    }

    #[test]
    fn a_file_that_cannot_be_opened_is_reported() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(write_in_place(&tmp.path().join("gone"), "a", "b").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn two_names_of_one_file_are_replaced_once() {
        let tmp = tempfile::tempdir().unwrap();
        let (one, two) = (tmp.path().join("one.txt"), tmp.path().join("two.txt"));
        fs::write(&one, "x").unwrap();
        fs::hard_link(&one, &two).unwrap();
        let q = ReplaceQuery {
            root: tmp.path().to_path_buf(),
            find: "x".into(),
            replace: "xx".into(),
            ..Default::default()
        };
        let hits: Vec<_> = preview(&q, &AtomicBool::new(false))
            .unwrap()
            .into_iter()
            .map(|h| h.path)
            .collect();
        assert_eq!(hits.len(), 2);

        assert_eq!(apply(&q, &hits).unwrap(), (1, vec![]));

        assert_eq!(fs::read_to_string(&one).unwrap(), "xx");
        assert_eq!(fs::read_to_string(&two).unwrap(), "xx");
    }
}
