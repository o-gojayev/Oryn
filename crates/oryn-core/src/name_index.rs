use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::tools::filter::{self, DateRange, SizeRange};

pub const MAX_ENTRIES: usize = 200_000;

const IGNORED: [&str; 2] = [".git", "node_modules"];

struct Entry {
    lower: String,
    is_dir: bool,
    len: u64,
    mtime: i64,
}

impl Entry {
    fn new(name: &str, is_dir: bool, len: u64, mtime: i64) -> Self {
        Self {
            lower: name.to_lowercase(),
            is_dir,
            len,
            mtime,
        }
    }

    fn extension(&self) -> Option<&str> {
        Path::new(&self.lower)
            .extension()
            .and_then(|ext| ext.to_str())
    }

    fn same_as(&self, other: &Entry) -> bool {
        self.is_dir == other.is_dir && self.len == other.len && self.mtime == other.mtime
    }
}

pub struct NameIndex {
    root: PathBuf,
    real_root: PathBuf,
    include_hidden: bool,
    cap: usize,
    truncated: bool,
    incomplete: bool,
    entries: BTreeMap<PathBuf, Entry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    name: String,
    exact: bool,
    ext: Option<String>,
    kind: Option<Kind>,
    size: Option<SizeRange>,
    modified: Option<DateRange>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub rel: PathBuf,
    pub is_dir: bool,
    pub rank: u32,
}

pub fn parse_query(text: &str) -> Result<Query, String> {
    let mut query = Query::default();
    let mut words: Vec<&str> = Vec::new();
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let mut at = 0;
    while at < tokens.len() {
        let token = tokens[at];
        at += 1;
        let Some((key, value)) = token.split_once(':') else {
            words.push(token);
            continue;
        };
        match key.to_ascii_lowercase().as_str() {
            "ext" => {
                let ext = value.trim_start_matches('.');
                if ext.is_empty() {
                    return Err("Add an extension after ext:, like ext:png.".into());
                }
                query.ext = Some(ext.to_lowercase());
            }
            "type" => {
                query.kind = Some(match value.to_ascii_lowercase().as_str() {
                    "folder" => Kind::Folder,
                    "file" => Kind::File,
                    _ => return Err("Use type:file or type:folder.".into()),
                });
            }
            "size" => {
                let (range, used) = spaced_size(&tokens[at - 1..], value)?;
                query.size = Some(range);
                at += used;
            }
            "modified" => {
                match filter::parse_modified(value).map_err(|e| format!("Modified: {e}"))? {
                    Some(range) => query.modified = Some(range),
                    None => return Err("Add a date after modified:, like modified:7d.".into()),
                }
            }
            _ => words.push(token),
        }
    }
    let name = words.join(" ");
    match name.strip_prefix('\'') {
        Some(rest) => {
            query.exact = true;
            query.name = rest.to_lowercase();
        }
        None => query.name = name.to_lowercase(),
    }
    Ok(query)
}

fn spaced_size(tokens: &[&str], first: &str) -> Result<(SizeRange, usize), String> {
    let mut value = first.to_string();
    let mut failure = "Add a size after size:, like size:>10MB.".to_string();
    for (used, extra) in std::iter::once(&"").chain(&tokens[1..]).take(4).enumerate() {
        value.push_str(&" ".repeat(used.min(1)));
        value.push_str(extra);
        match filter::parse_size(&value) {
            Ok(Some(range)) => return Ok((range, used)),
            Ok(None) => {}
            Err(err) if used == 0 => failure = format!("Size: {err}"),
            Err(_) => {}
        }
    }
    Err(failure)
}

impl Query {
    fn tier(&self, entry: &Entry) -> Option<u32> {
        if self.name.is_empty() || entry.lower == self.name {
            Some(0)
        } else if self.exact {
            None
        } else if entry.lower.starts_with(&self.name) {
            Some(1)
        } else if entry.lower.contains(&self.name) {
            Some(2)
        } else {
            None
        }
    }

    fn admits(&self, entry: &Entry) -> bool {
        let kind_ok = match self.kind {
            Some(Kind::Folder) => entry.is_dir,
            Some(Kind::File) => !entry.is_dir,
            None => true,
        };
        kind_ok
            && self
                .ext
                .as_deref()
                .is_none_or(|ext| !entry.is_dir && entry.extension() == Some(ext))
            && self
                .size
                .is_none_or(|range| !entry.is_dir && range.contains(entry.len))
            && self
                .modified
                .is_none_or(|range| range.contains(entry.mtime))
    }
}

fn skipped(name: &str, meta: Option<&std::fs::Metadata>, include_hidden: bool) -> bool {
    !include_hidden && (IGNORED.contains(&name) || crate::hidden::is_hidden(name, meta))
}

fn stat(meta: &std::fs::Metadata) -> (u64, i64) {
    let mtime = meta.modified().map(filter::unix_secs).unwrap_or_default();
    (meta.len(), mtime)
}

impl NameIndex {
    pub fn build(root: &Path, include_hidden: bool, cancelled: &dyn Fn() -> bool) -> NameIndex {
        Self::build_limited(root, include_hidden, MAX_ENTRIES, cancelled)
    }

    pub fn build_limited(
        root: &Path,
        include_hidden: bool,
        cap: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> NameIndex {
        let mut index = NameIndex {
            root: root.to_path_buf(),
            real_root: root.canonicalize().unwrap_or_else(|_| root.to_path_buf()),
            include_hidden,
            cap,
            truncated: false,
            incomplete: false,
            entries: BTreeMap::new(),
        };
        index.scan(root, cancelled);
        index
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn include_hidden(&self) -> bool {
        self.include_hidden
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn truncated(&self) -> bool {
        self.truncated
    }

    pub fn incomplete(&self) -> bool {
        self.incomplete
    }

    pub fn is_root(&self, path: &Path) -> bool {
        path == self.root || path == self.real_root
    }

    fn scan(&mut self, start: &Path, cancelled: &dyn Fn() -> bool) {
        let hidden = self.include_hidden;
        let mut walk = WalkDir::new(start).min_depth(1).into_iter();
        while let Some(item) = walk.next() {
            let Ok(item) = item else {
                self.incomplete = true;
                continue;
            };
            if cancelled() {
                return;
            }
            let name = item.file_name().to_string_lossy();
            let is_dir = item.file_type().is_dir();
            let meta = item.metadata().ok();
            if !hidden && skipped(&name, meta.as_ref(), false) {
                if is_dir {
                    walk.skip_current_dir();
                }
                continue;
            }
            let rel = item.path().strip_prefix(&self.root).unwrap_or(item.path());
            let (len, mtime) = meta.as_ref().map(stat).unwrap_or_default();
            let entry = Entry::new(&name, is_dir, len, mtime);
            if !self.insert(rel.to_path_buf(), entry) {
                return;
            }
        }
    }

    fn insert(&mut self, rel: PathBuf, entry: Entry) -> bool {
        if self.entries.len() >= self.cap && !self.entries.contains_key(&rel) {
            self.truncated = true;
            return false;
        }
        self.entries.insert(rel, entry);
        true
    }

    fn rel_of(&self, dir: &Path) -> Option<PathBuf> {
        let (base, rel) = match dir.strip_prefix(&self.root) {
            Ok(rel) => (&self.root, rel),
            Err(_) => (&self.real_root, dir.strip_prefix(&self.real_root).ok()?),
        };
        let mut at = base.to_path_buf();
        for c in rel.components() {
            at.push(c);
            let name = c.as_os_str().to_string_lossy();
            if !self.include_hidden
                && skipped(&name, std::fs::symlink_metadata(&at).ok().as_ref(), false)
            {
                return None;
            }
        }
        Some(rel.to_path_buf())
    }

    fn remove_subtree(&mut self, rel: &Path) {
        let doomed: Vec<PathBuf> = self
            .entries
            .range(rel.to_path_buf()..)
            .take_while(|(key, _)| key.starts_with(rel))
            .map(|(key, _)| key.clone())
            .collect();
        for key in doomed {
            self.entries.remove(&key);
        }
    }

    fn children_of(&self, rel: &Path) -> Vec<PathBuf> {
        self.entries
            .range(rel.to_path_buf()..)
            .take_while(|(key, _)| key.starts_with(rel))
            .filter(|(key, _)| key.parent() == Some(rel))
            .map(|(key, _)| key.clone())
            .collect()
    }

    pub fn refresh_dir(&mut self, dir: &Path) -> bool {
        let Some(rel) = self.rel_of(dir) else {
            return false;
        };
        let abs = self.root.join(&rel);
        let read = match std::fs::read_dir(&abs) {
            Ok(read) => read,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let known = if rel.as_os_str().is_empty() {
                    !self.entries.is_empty()
                } else {
                    self.entries.contains_key(&rel)
                };
                self.remove_subtree(&rel);
                return known;
            }
            Err(_) => {
                self.incomplete = true;
                return false;
            }
        };
        let (children, failed): (Vec<_>, Vec<_>) = read.partition(Result::is_ok);
        self.incomplete |= !failed.is_empty();
        let mut changed = false;
        let mut fresh: BTreeMap<PathBuf, Entry> = BTreeMap::new();
        for item in children.into_iter().flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            let meta = item.metadata().ok();
            if skipped(&name, meta.as_ref(), self.include_hidden) {
                continue;
            }
            let is_dir = item.file_type().map(|t| t.is_dir()).unwrap_or_default();
            let (len, mtime) = meta.as_ref().map(stat).unwrap_or_default();
            fresh.insert(rel.join(&name), Entry::new(&name, is_dir, len, mtime));
        }
        let gone: Vec<PathBuf> = self
            .children_of(&rel)
            .into_iter()
            .filter(|key| failed.is_empty() && !fresh.contains_key(key))
            .collect();
        changed |= !gone.is_empty();
        for key in gone {
            self.remove_subtree(&key);
        }
        for (key, entry) in fresh {
            let was = self.entries.get(&key);
            if was.is_some_and(|old| old.same_as(&entry)) {
                continue;
            }
            changed = true;
            let walk = entry.is_dir && was.is_none_or(|old| !old.is_dir);
            if was.is_some_and(|old| old.is_dir && !entry.is_dir) {
                self.remove_subtree(&key);
            }
            if !self.insert(key.clone(), entry) {
                break;
            }
            if walk {
                self.scan(&self.root.join(&key), &|| false);
            }
        }
        changed
    }

    pub fn query(&self, q: &Query, boost: &dyn Fn(&Path) -> u32, limit: usize) -> Vec<Hit> {
        let mut found: Vec<(u32, u32, &PathBuf, &Entry)> = Vec::new();
        for (rel, entry) in &self.entries {
            if !q.admits(entry) {
                continue;
            }
            if let Some(tier) = q.tier(entry) {
                found.push((tier, boost(&self.root.join(rel)), rel, entry));
            }
        }
        found.sort_unstable_by(|a, b| {
            (a.0, Reverse(a.1), a.2.as_os_str().len())
                .cmp(&(b.0, Reverse(b.1), b.2.as_os_str().len()))
                .then_with(|| a.2.cmp(b.2))
        });
        found
            .into_iter()
            .take(limit)
            .map(|(rank, _, rel, entry)| Hit {
                rel: rel.clone(),
                is_dir: entry.is_dir,
                rank,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(root: &Path, rel: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, rel).unwrap();
    }

    fn make(root: &Path, files: &[&str]) {
        for f in files {
            touch(root, f);
        }
    }

    fn build(root: &Path, hidden: bool) -> NameIndex {
        NameIndex::build(root, hidden, &|| false)
    }

    fn no_boost(_: &Path) -> u32 {
        0
    }

    fn find(index: &NameIndex, text: &str) -> Vec<String> {
        let q = parse_query(text).unwrap();
        index
            .query(&q, &no_boost, 100)
            .into_iter()
            .map(|h| h.rel.to_string_lossy().replace('\\', "/"))
            .collect()
    }

    fn rels(index: &NameIndex) -> Vec<String> {
        find(index, "")
    }

    #[test]
    fn build_lists_files_and_folders_with_relative_paths() {
        let tmp = tempfile::tempdir().unwrap();
        make(tmp.path(), &["a.txt", "docs/b.md", "docs/deep/c.rs"]);
        let index = build(tmp.path(), false);
        assert_eq!(index.root(), tmp.path());
        assert!(!index.include_hidden());
        assert!(!index.is_empty());
        assert!(!index.truncated());
        assert_eq!(index.len(), 5);
        assert_eq!(
            rels(&index),
            ["docs", "a.txt", "docs/b.md", "docs/deep", "docs/deep/c.rs"]
        );
        let hits = index.query(&parse_query("type:folder").unwrap(), &no_boost, 10);
        assert!(hits.iter().all(|h| h.is_dir));
        assert_eq!(hits.len(), 2);
    }

    #[test]
    fn build_skips_ignored_and_dot_names_unless_hidden_is_on() {
        let tmp = tempfile::tempdir().unwrap();
        make(
            tmp.path(),
            &[
                "keep.txt",
                ".env",
                ".git/config",
                "node_modules/pkg/index.js",
                ".cache/x.bin",
                "src/.hidden",
                "src/main.rs",
            ],
        );
        let plain = build(tmp.path(), false);
        assert_eq!(rels(&plain), ["src", "keep.txt", "src/main.rs"]);
        let all = build(tmp.path(), true);
        assert!(all.include_hidden());
        let names = rels(&all);
        for want in [
            ".env",
            ".git",
            ".git/config",
            "node_modules/pkg/index.js",
            ".cache/x.bin",
            "src/.hidden",
        ] {
            assert!(names.contains(&want.to_string()), "{want} missing");
        }
    }

    #[test]
    fn a_hidden_root_is_still_indexed() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join(".stash");
        make(&root, &["one.txt"]);
        assert_eq!(rels(&build(&root, false)), ["one.txt"]);
    }

    #[test]
    fn build_stops_when_cancelled() {
        let tmp = tempfile::tempdir().unwrap();
        make(tmp.path(), &["a", "b", "c"]);
        let index = NameIndex::build(tmp.path(), false, &|| true);
        assert!(index.is_empty());
    }

    #[test]
    fn build_stops_at_the_cap_and_says_so() {
        let tmp = tempfile::tempdir().unwrap();
        make(tmp.path(), &["a", "b", "c", "d", "e"]);
        let index = NameIndex::build_limited(tmp.path(), false, 3, &|| false);
        assert_eq!(index.len(), 3);
        assert!(index.truncated());
        let roomy = NameIndex::build_limited(tmp.path(), false, 5, &|| false);
        assert_eq!(roomy.len(), 5);
        assert!(!roomy.truncated());
        assert_eq!(MAX_ENTRIES, 200_000);
    }

    #[test]
    fn refresh_adds_removes_and_updates_direct_children() {
        let tmp = tempfile::tempdir().unwrap();
        make(tmp.path(), &["keep.txt", "gone.txt", "sub/inner.txt"]);
        let mut index = build(tmp.path(), false);
        assert!(!index.refresh_dir(tmp.path()));

        touch(tmp.path(), "fresh.txt");
        assert!(index.refresh_dir(tmp.path()));
        assert!(rels(&index).contains(&"fresh.txt".to_string()));

        std::fs::remove_file(tmp.path().join("gone.txt")).unwrap();
        assert!(index.refresh_dir(tmp.path()));
        assert!(!rels(&index).contains(&"gone.txt".to_string()));

        std::fs::write(tmp.path().join("keep.txt"), vec![0u8; 4096]).unwrap();
        assert!(index.refresh_dir(tmp.path()));
        assert_eq!(find(&index, "size:>2kB"), ["keep.txt"]);
        assert!(!index.refresh_dir(tmp.path()));
    }

    #[test]
    fn refresh_follows_a_rename() {
        let tmp = tempfile::tempdir().unwrap();
        make(tmp.path(), &["old.txt"]);
        let mut index = build(tmp.path(), false);
        std::fs::rename(tmp.path().join("old.txt"), tmp.path().join("new.txt")).unwrap();
        assert!(index.refresh_dir(tmp.path()));
        assert_eq!(rels(&index), ["new.txt"]);
    }

    #[test]
    fn refresh_walks_a_new_folder_and_drops_a_removed_one() {
        let tmp = tempfile::tempdir().unwrap();
        make(tmp.path(), &["top.txt", "old/a.txt", "old/deeper/b.txt"]);
        let mut index = build(tmp.path(), false);

        make(tmp.path(), &["new/x.txt", "new/inner/y.txt"]);
        assert!(index.refresh_dir(tmp.path()));
        let names = rels(&index);
        for want in ["new", "new/x.txt", "new/inner", "new/inner/y.txt"] {
            assert!(names.contains(&want.to_string()), "{want} missing");
        }

        std::fs::remove_dir_all(tmp.path().join("old")).unwrap();
        assert!(index.refresh_dir(tmp.path()));
        assert!(rels(&index).iter().all(|n| !n.starts_with("old")));
    }

    #[test]
    fn refresh_of_a_missing_folder_drops_it_and_its_subtree() {
        let tmp = tempfile::tempdir().unwrap();
        make(tmp.path(), &["keep.txt", "old/a.txt", "old/deeper/b.txt"]);
        let mut index = build(tmp.path(), false);
        std::fs::remove_dir_all(tmp.path().join("old")).unwrap();
        assert!(index.refresh_dir(&tmp.path().join("old")));
        assert_eq!(rels(&index), ["keep.txt"]);
        assert!(!index.refresh_dir(&tmp.path().join("old")));
    }

    #[test]
    fn refresh_handles_a_folder_that_becomes_a_file_and_back() {
        let tmp = tempfile::tempdir().unwrap();
        make(tmp.path(), &["thing/inside.txt"]);
        let mut index = build(tmp.path(), false);
        std::fs::remove_dir_all(tmp.path().join("thing")).unwrap();
        std::fs::write(tmp.path().join("thing"), "now a file").unwrap();
        assert!(index.refresh_dir(tmp.path()));
        assert_eq!(rels(&index), ["thing"]);
        assert_eq!(find(&index, "type:file"), ["thing"]);

        std::fs::remove_file(tmp.path().join("thing")).unwrap();
        make(tmp.path(), &["thing/again.txt"]);
        assert!(index.refresh_dir(tmp.path()));
        assert_eq!(rels(&index), ["thing", "thing/again.txt"]);
    }

    #[test]
    fn refresh_reads_one_nested_folder() {
        let tmp = tempfile::tempdir().unwrap();
        make(tmp.path(), &["a/b/one.txt", "a/two.txt"]);
        let mut index = build(tmp.path(), false);
        touch(tmp.path(), "a/b/three.txt");
        assert!(index.refresh_dir(&tmp.path().join("a").join("b")));
        assert!(rels(&index).contains(&"a/b/three.txt".to_string()));
    }

    #[test]
    fn refresh_accepts_the_real_path_of_a_linked_root() {
        let tmp = tempfile::tempdir().unwrap();
        make(tmp.path(), &["one.txt"]);
        let mut index = build(tmp.path(), false);
        touch(tmp.path(), "two.txt");
        let real = tmp.path().canonicalize().unwrap();
        assert!(index.refresh_dir(&real));
        assert_eq!(rels(&index), ["one.txt", "two.txt"]);
    }

    #[test]
    fn refresh_ignores_other_roots_and_skipped_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        make(tmp.path(), &["one.txt", ".git/HEAD", "node_modules/p/i.js"]);
        let mut index = build(tmp.path(), false);
        touch(other.path(), "stray.txt");
        touch(tmp.path(), ".git/new");
        touch(tmp.path(), "node_modules/p/new.js");
        assert!(!index.refresh_dir(other.path()));
        assert!(!index.refresh_dir(&tmp.path().join(".git")));
        assert!(!index.refresh_dir(&tmp.path().join("node_modules").join("p")));
        assert_eq!(rels(&index), ["one.txt"]);

        let mut hidden = build(tmp.path(), true);
        touch(tmp.path(), ".git/newer");
        assert!(hidden.refresh_dir(&tmp.path().join(".git")));
        assert!(rels(&hidden).contains(&".git/newer".to_string()));
    }

    #[test]
    fn refresh_new_dot_files_stay_out_unless_hidden_is_on() {
        let tmp = tempfile::tempdir().unwrap();
        make(tmp.path(), &["one.txt"]);
        let mut index = build(tmp.path(), false);
        touch(tmp.path(), ".secret");
        assert!(!index.refresh_dir(tmp.path()));
        assert_eq!(rels(&index), ["one.txt"]);
    }

    #[test]
    fn refresh_respects_the_cap() {
        let tmp = tempfile::tempdir().unwrap();
        make(tmp.path(), &["a", "b"]);
        let mut index = NameIndex::build_limited(tmp.path(), false, 3, &|| false);
        make(tmp.path(), &["c", "d", "e"]);
        index.refresh_dir(tmp.path());
        assert_eq!(index.len(), 3);
        assert!(index.truncated());
    }

    #[test]
    fn parse_reads_every_token() {
        let q = parse_query("report ext:PDF type:file size:>1kB modified:<2999-01-01").unwrap();
        assert_eq!(q.name, "report");
        assert_eq!(q.ext.as_deref(), Some("pdf"));
        assert_eq!(q.kind, Some(Kind::File));
        assert!(q.size.is_some());
        assert!(q.modified.is_some());
        assert!(!q.exact);
        assert_eq!(parse_query("ext:.png").unwrap().ext.as_deref(), Some("png"));
        assert_eq!(parse_query("TYPE:Folder").unwrap().kind, Some(Kind::Folder));
        assert_eq!(parse_query("two words").unwrap().name, "two words");
        assert_eq!(parse_query("a:b").unwrap().name, "a:b");
        assert_eq!(parse_query("   ").unwrap(), Query::default());
    }

    #[test]
    fn parse_marks_an_exact_name_with_a_leading_quote() {
        let q = parse_query("'Readme.MD").unwrap();
        assert!(q.exact);
        assert_eq!(q.name, "readme.md");
        let q = parse_query("ext:md 'notes").unwrap();
        assert!(q.exact);
        assert_eq!(q.name, "notes");
        assert!(!parse_query("it's").unwrap().exact);
    }

    #[test]
    fn parse_reports_every_kind_of_mistake() {
        let err = |text: &str| parse_query(text).unwrap_err();
        assert_eq!(err("ext:"), "Add an extension after ext:, like ext:png.");
        assert_eq!(err("ext:."), "Add an extension after ext:, like ext:png.");
        assert_eq!(err("type:dir"), "Use type:file or type:folder.");
        assert_eq!(err("type:"), "Use type:file or type:folder.");
        assert_eq!(
            err("size:>10XB"),
            "Size: Unknown size unit. Use B, kB, MB or GB."
        );
        assert_eq!(
            err("size:10MB"),
            "Size: Start the size with >, < or >=, or give a range like 1 MB..5 MB."
        );
        assert_eq!(err("size:"), "Add a size after size:, like size:>10MB.");
        assert!(err("modified:soon").starts_with("Modified: "));
        assert_eq!(
            err("modified:"),
            "Add a date after modified:, like modified:7d."
        );
    }

    #[test]
    fn ext_matches_case_insensitively_and_never_a_folder() {
        let tmp = tempfile::tempdir().unwrap();
        make(
            tmp.path(),
            &[
                "a.png",
                "B.PNG",
                "c.jpg",
                "png",
                "d.png.txt",
                "dir.png/x.gif",
            ],
        );
        let index = build(tmp.path(), false);
        assert_eq!(find(&index, "ext:png"), ["B.PNG", "a.png"]);
        assert_eq!(find(&index, "ext:PNG a"), ["a.png"]);
    }

    #[test]
    fn type_filters_files_and_folders() {
        let tmp = tempfile::tempdir().unwrap();
        make(tmp.path(), &["docs/a.txt", "docs.txt", "src/b.rs"]);
        let index = build(tmp.path(), false);
        assert_eq!(find(&index, "type:folder"), ["src", "docs"]);
        assert_eq!(find(&index, "type:folder doc"), ["docs"]);
        assert_eq!(
            find(&index, "type:file"),
            ["docs.txt", "src/b.rs", "docs/a.txt"]
        );
    }

    #[test]
    fn exact_name_matches_the_whole_name_only() {
        let tmp = tempfile::tempdir().unwrap();
        make(
            tmp.path(),
            &[
                "Readme.md",
                "readme.md.bak",
                "docs/README.MD",
                "my readme.md",
            ],
        );
        let index = build(tmp.path(), false);
        assert_eq!(find(&index, "'readme.md"), ["Readme.md", "docs/README.MD"]);
        assert_eq!(find(&index, "'readme"), Vec::<String>::new());
    }

    #[test]
    fn size_filter_keeps_big_files_and_leaves_folders_out() {
        let tmp = tempfile::tempdir().unwrap();
        make(tmp.path(), &["small.txt", "dir/x"]);
        std::fs::write(tmp.path().join("big.bin"), vec![0u8; 3 * 1024]).unwrap();
        let index = build(tmp.path(), false);
        assert_eq!(find(&index, "size:>2kB"), ["big.bin"]);
        assert_eq!(find(&index, "size:<2kB type:file"), ["dir/x", "small.txt"]);
        assert_eq!(find(&index, "size:1B..5kB big"), ["big.bin"]);
    }

    #[test]
    fn modified_filter_uses_the_stored_time() {
        let tmp = tempfile::tempdir().unwrap();
        make(tmp.path(), &["old.txt", "new.txt"]);
        let old = filetime::FileTime::from_unix_time(1_262_304_000, 0);
        filetime::set_file_mtime(tmp.path().join("old.txt"), old).unwrap();
        let index = build(tmp.path(), false);
        assert_eq!(find(&index, "modified:<2015-01-01"), ["old.txt"]);
        assert_eq!(find(&index, "modified:>2015-01-01"), ["new.txt"]);
        assert_eq!(find(&index, "modified:2009-12-30..2010-01-02"), ["old.txt"]);
    }

    #[test]
    fn ranking_goes_exact_then_prefix_then_substring() {
        let tmp = tempfile::tempdir().unwrap();
        make(
            tmp.path(),
            &[
                "x/report",
                "report.txt",
                "annual-report",
                "deep/er/report.md",
                "other",
            ],
        );
        let index = build(tmp.path(), false);
        let hits = index.query(&parse_query("report").unwrap(), &no_boost, 10);
        let order: Vec<(String, u32)> = hits
            .iter()
            .map(|h| (h.rel.to_string_lossy().replace('\\', "/"), h.rank))
            .collect();
        assert_eq!(
            order,
            [
                ("x/report".to_string(), 0),
                ("report.txt".to_string(), 1),
                ("deep/er/report.md".to_string(), 1),
                ("annual-report".to_string(), 2),
            ]
        );
    }

    #[test]
    fn ranking_breaks_ties_by_boost_then_length_then_alphabet() {
        let tmp = tempfile::tempdir().unwrap();
        make(
            tmp.path(),
            &[
                "hot/log1",
                "cold/log2",
                "a/log3",
                "b/log4",
                "long/folder/log5",
            ],
        );
        let index = build(tmp.path(), false);
        let q = parse_query("log type:file").unwrap();
        let names = |boost: &dyn Fn(&Path) -> u32| -> Vec<String> {
            index
                .query(&q, boost, 10)
                .into_iter()
                .map(|h| h.rel.to_string_lossy().replace('\\', "/"))
                .collect()
        };
        assert_eq!(
            names(&no_boost),
            [
                "a/log3",
                "b/log4",
                "hot/log1",
                "cold/log2",
                "long/folder/log5"
            ]
        );
        let hot = tmp.path().join("hot");
        let boosted = names(&|p: &Path| if p.starts_with(&hot) { 7 } else { 0 });
        assert_eq!(boosted[0], "hot/log1");
        assert_eq!(boosted[1], "a/log3");
    }

    #[test]
    fn limit_cuts_the_list() {
        let tmp = tempfile::tempdir().unwrap();
        make(tmp.path(), &["a1", "a2", "a3"]);
        let index = build(tmp.path(), false);
        let q = parse_query("a").unwrap();
        assert_eq!(index.query(&q, &no_boost, 2).len(), 2);
        assert!(index.query(&q, &no_boost, 0).is_empty());
    }

    #[test]
    fn five_thousand_files_answer_twenty_queries_without_the_disk() {
        let tmp = tempfile::tempdir().unwrap();
        for d in 0..50 {
            for f in 0..100 {
                touch(
                    tmp.path(),
                    &format!("dir{d:02}/file{f:03}.{}", ["txt", "png"][f % 2]),
                );
            }
        }
        let index = build(tmp.path(), false);
        assert_eq!(index.len(), 5_050);
        std::fs::remove_dir_all(tmp.path()).unwrap();
        assert!(!tmp.path().exists());

        let count = |text: &str| {
            index
                .query(&parse_query(text).unwrap(), &no_boost, 100_000)
                .len()
        };
        let cases = [
            ("file", 5_000),
            ("file0", 5_000),
            ("file00", 500),
            ("file007", 50),
            ("file0077", 0),
            ("'file007.png", 50),
            ("'file007", 0),
            ("ext:png", 2_500),
            ("ext:txt file01", 250),
            ("type:folder", 50),
            ("type:folder dir0", 10),
            ("type:file", 5_000),
            ("dir49", 1),
            ("dir49 type:file", 0),
            (".png", 2_500),
            ("FILE042", 50),
            ("size:>1MB", 0),
            ("size:<1MB type:file", 5_000),
            ("modified:>2000-01-01 type:folder", 50),
            ("zzz", 0),
        ];
        assert_eq!(cases.len(), 20);
        for (text, want) in cases {
            assert_eq!(count(text), want, "query {text}");
        }
    }

    #[test]
    fn size_accepts_a_space_before_the_unit() {
        let tmp = tempfile::tempdir().unwrap();
        make(tmp.path(), &["small.txt"]);
        std::fs::write(tmp.path().join("big.bin"), vec![0u8; 3 * 1024]).unwrap();
        std::fs::write(tmp.path().join("mid.bin"), vec![0u8; 1500]).unwrap();
        let index = build(tmp.path(), false);
        assert_eq!(find(&index, "size:>2 kB"), ["big.bin"]);
        assert_eq!(find(&index, "size:1 kB..2 kB"), ["mid.bin"]);
        assert_eq!(find(&index, "size: >2kB"), ["big.bin"]);
        assert_eq!(find(&index, "size:>2 kB bin"), ["big.bin"]);
        assert_eq!(find(&index, "size:>2kB big"), ["big.bin"]);
        assert_eq!(
            parse_query("size:>10 foo").unwrap_err(),
            "Size: Add a unit: B, kB, MB or GB."
        );
        assert_eq!(
            parse_query("size:> 10 XB").unwrap_err(),
            "Size: Size must be a number, like 10 MB."
        );
    }

    #[test]
    fn a_missing_root_is_an_incomplete_index() {
        let tmp = tempfile::tempdir().unwrap();
        let index = build(&tmp.path().join("nope"), false);
        assert!(index.incomplete());
        assert!(index.is_empty());
        let whole = build(tmp.path(), false);
        assert!(!whole.incomplete());
    }

    #[test]
    fn an_unreadable_folder_keeps_its_entries_and_marks_the_index_incomplete() {
        let tmp = tempfile::tempdir().unwrap();
        make(tmp.path(), &["thing/inside.txt", "keep.txt"]);
        let mut index = build(tmp.path(), false);
        std::fs::remove_dir_all(tmp.path().join("thing")).unwrap();
        std::fs::write(tmp.path().join("thing"), "now a file").unwrap();
        assert!(!index.refresh_dir(&tmp.path().join("thing")));
        assert!(index.incomplete());
        assert!(rels(&index).contains(&"thing/inside.txt".to_string()));
    }

    #[test]
    fn refreshing_a_vanished_root_empties_the_index() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        make(&root, &["a.txt", "b/c.txt"]);
        let mut index = build(&root, false);
        assert!(index.is_root(&root));
        assert!(index.is_root(&root.canonicalize().unwrap()));
        assert!(!index.is_root(tmp.path()));
        std::fs::remove_dir_all(&root).unwrap();
        assert!(index.refresh_dir(&root));
        assert!(index.is_empty());
        assert!(!index.refresh_dir(&root));
    }
}
