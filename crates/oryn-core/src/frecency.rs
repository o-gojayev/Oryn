use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::ui::arrange::fuzzy_score;

pub const LIMIT: usize = 1000;

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
const WEEK: i64 = 7 * DAY;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub path: PathBuf,
    pub visits: u32,
    pub last: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Frecency {
    entries: Vec<Entry>,
}

pub fn score(entry: &Entry, now: i64) -> f64 {
    let age = now.saturating_sub(entry.last);
    let weight = match age {
        a if a < HOUR => 4.0,
        a if a < DAY => 2.0,
        a if a < WEEK => 1.0,
        _ => 0.5,
    };
    f64::from(entry.visits) * weight
}

fn match_quality(path: &Path, text: &str) -> i64 {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let by_name = fuzzy_score(&name, text) * 2;
    let wanted = text.to_lowercase();
    let by_path = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .filter(|part| part.contains(&wanted))
        .map(|part| fuzzy_score(&part, &wanted))
        .max()
        .unwrap_or(0);
    by_name.max(by_path)
}

impl Frecency {
    pub fn path() -> Option<PathBuf> {
        crate::services::fs_config::data_dir()
            .ok()
            .map(|d| d.join("frecency.json"))
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        match serde_json::from_str::<Vec<Entry>>(&text) {
            Ok(entries) => {
                let mut loaded = Self { entries };
                loaded.trim(crate::recent::now_ms());
                loaded
            }
            Err(_) => {
                let _ = fs::rename(path, path.with_extension("json.bad"));
                Self::default()
            }
        }
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        path.parent().map_or(Ok(()), fs::create_dir_all)?;
        let text = serde_json::to_string_pretty(&self.entries).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, text)?;
        fs::rename(tmp, path)
    }

    pub fn load() -> Self {
        Self::path()
            .map(|p| Self::load_from(&p))
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = Self::path().map(|p| self.save_to(&p));
    }

    pub fn visit(&mut self, path: &Path, now: i64) {
        if crate::vfs::is_virtual(path) {
            return;
        }
        match self.entries.iter_mut().find(|e| e.path == path) {
            Some(entry) => {
                entry.visits = entry.visits.saturating_add(1);
                entry.last = now;
            }
            None => self.entries.push(Entry {
                path: path.to_path_buf(),
                visits: 1,
                last: now,
            }),
        }
        if self.entries.len() > LIMIT {
            let weakest = self
                .entries
                .iter()
                .enumerate()
                .filter(|(_, e)| e.path != path)
                .min_by(|a, b| score(a.1, now).total_cmp(&score(b.1, now)))
                .map(|(at, _)| at);
            weakest.into_iter().for_each(|at| {
                self.entries.swap_remove(at);
            });
        }
    }

    fn trim(&mut self, now: i64) {
        if self.entries.len() <= LIMIT {
            return;
        }
        self.entries
            .sort_by(|a, b| score(b, now).total_cmp(&score(a, now)));
        self.entries.truncate(LIMIT);
    }

    pub fn query(&self, text: &str, now: i64, limit: usize) -> Vec<PathBuf> {
        let text = text.trim();
        let mut hits: Vec<(f64, &Entry)> = self
            .entries
            .iter()
            .filter(|e| e.path.is_dir())
            .filter_map(|e| {
                let quality = if text.is_empty() {
                    1
                } else {
                    match_quality(&e.path, text)
                };
                (quality > 0).then(|| (quality as f64 * (1.0 + score(e, now).ln_1p()), e))
            })
            .collect();
        hits.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));
        hits.into_iter()
            .take(limit)
            .map(|(_, e)| e.path.clone())
            .collect()
    }

    pub fn remove(&mut self, path: &Path) {
        self.entries.retain(|e| e.path != path);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recent::now_ms;

    const NOW: i64 = 100 * WEEK;

    fn folder(root: &Path, name: &str) -> PathBuf {
        let path = root.join(name);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn visits(store: &mut Frecency, path: &Path, times: u32, at: i64) {
        for _ in 0..times {
            store.visit(path, at);
        }
    }

    fn entry(visits: u32, age: i64) -> Entry {
        Entry {
            path: PathBuf::from("x"),
            visits,
            last: NOW - age,
        }
    }

    #[test]
    fn a_visit_weighs_more_the_more_recent_it_is() {
        assert_eq!(score(&entry(2, 0), NOW), 8.0);
        assert_eq!(score(&entry(2, HOUR - 1), NOW), 8.0);
        assert_eq!(score(&entry(2, HOUR), NOW), 4.0);
        assert_eq!(score(&entry(2, DAY), NOW), 2.0);
        assert_eq!(score(&entry(2, WEEK), NOW), 1.0);
        assert_eq!(score(&entry(2, 40 * WEEK), NOW), 1.0);
        assert_eq!(score(&entry(3, WEEK), NOW), 1.5);
        assert_eq!(score(&entry(3, -HOUR), NOW), 12.0);
    }

    #[test]
    fn visiting_a_folder_again_counts_it_and_refreshes_its_time() {
        let dir = tempfile::tempdir().unwrap();
        let docs = folder(dir.path(), "docs");
        let mut store = Frecency::default();
        store.visit(&docs, 10);
        store.visit(&docs, 20);
        assert_eq!(store.len(), 1);
        assert_eq!(store.entries[0].visits, 2);
        assert_eq!(store.entries[0].last, 20);
    }

    #[test]
    fn the_folder_with_more_visits_ranks_first() {
        let dir = tempfile::tempdir().unwrap();
        let (alpha, beta) = (folder(dir.path(), "proj-a"), folder(dir.path(), "proj-b"));
        let mut store = Frecency::default();
        visits(&mut store, &alpha, 2, NOW);
        visits(&mut store, &beta, 5, NOW);
        assert_eq!(store.query("proj", NOW, 10), [beta, alpha]);
    }

    #[test]
    fn at_equal_visits_the_recent_folder_ranks_first() {
        let dir = tempfile::tempdir().unwrap();
        let (old, fresh) = (
            folder(dir.path(), "proj-old"),
            folder(dir.path(), "proj-new"),
        );
        let mut store = Frecency::default();
        visits(&mut store, &old, 3, NOW - 30 * DAY);
        visits(&mut store, &fresh, 3, NOW);
        assert_eq!(store.query("proj", NOW, 10), [fresh, old]);
    }

    #[test]
    fn at_equal_frecency_the_better_name_match_ranks_first() {
        let dir = tempfile::tempdir().unwrap();
        let prefix = folder(dir.path(), "docs");
        let inside = folder(dir.path(), "my-docs");
        let loose = folder(dir.path(), "d-o-c-s");
        let mut store = Frecency::default();
        for path in [&loose, &inside, &prefix] {
            visits(&mut store, path, 2, NOW);
        }
        assert_eq!(store.query("docs", NOW, 10), [prefix, inside, loose]);
    }

    #[test]
    fn a_match_in_the_last_component_beats_one_in_a_parent() {
        let dir = tempfile::tempdir().unwrap();
        let parent = folder(dir.path(), "work");
        let child = folder(&parent, "inbox");
        let named = folder(dir.path(), "workshop");
        let mut store = Frecency::default();
        visits(&mut store, &child, 2, NOW);
        visits(&mut store, &named, 2, NOW);
        assert_eq!(store.query("work", NOW, 10), [named, child]);
    }

    #[test]
    fn letters_scattered_across_parent_folders_do_not_match() {
        let dir = tempfile::tempdir().unwrap();
        let root = folder(dir.path(), "tmp3WWrOj");
        let mut store = Frecency::default();
        store.visit(&folder(&root, "other"), NOW);
        store.visit(&folder(&root, "Projects"), NOW);
        assert_eq!(store.query("proj", NOW, 10), [root.join("Projects")]);
    }

    #[test]
    fn text_that_matches_nothing_lists_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Frecency::default();
        store.visit(&folder(dir.path(), "docs"), NOW);
        assert!(store.query("~~~", NOW, 10).is_empty());
    }

    #[test]
    fn empty_text_lists_every_folder_by_frecency_up_to_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b, c) = (
            folder(dir.path(), "a"),
            folder(dir.path(), "b"),
            folder(dir.path(), "c"),
        );
        let mut store = Frecency::default();
        visits(&mut store, &a, 1, NOW);
        visits(&mut store, &b, 3, NOW);
        visits(&mut store, &c, 2, NOW);
        assert_eq!(store.query("", NOW, 10), [b.clone(), c, a]);
        assert_eq!(store.query("  ", NOW, 1), [b]);
    }

    #[test]
    fn a_tie_lists_the_paths_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (folder(dir.path(), "same-a"), folder(dir.path(), "same-b"));
        let mut store = Frecency::default();
        store.visit(&b, NOW);
        store.visit(&a, NOW);
        assert_eq!(store.query("same", NOW, 10), [a, b]);
    }

    #[test]
    fn a_folder_that_no_longer_exists_drops_out() {
        let dir = tempfile::tempdir().unwrap();
        let (keep, gone) = (folder(dir.path(), "keep"), folder(dir.path(), "gone"));
        let mut store = Frecency::default();
        visits(&mut store, &gone, 9, NOW);
        store.visit(&keep, NOW);
        fs::remove_dir(&gone).unwrap();
        assert_eq!(store.query("", NOW, 10), [keep]);
        assert_eq!(store.len(), 2);
    }

    #[test]
    fn a_file_is_not_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("note");
        fs::write(&file, "x").unwrap();
        let mut store = Frecency::default();
        store.visit(&file, NOW);
        assert!(store.query("", NOW, 10).is_empty());
    }

    #[test]
    fn a_server_path_is_never_recorded() {
        let server = crate::services::remote::mount::remote_path("id", "/docs");
        let mut store = Frecency::default();
        store.visit(&server, NOW);
        assert!(store.is_empty());
    }

    #[test]
    fn remove_forgets_one_folder_and_clear_forgets_all() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (folder(dir.path(), "a"), folder(dir.path(), "b"));
        let mut store = Frecency::default();
        store.visit(&a, NOW);
        store.visit(&b, NOW);
        store.remove(&a);
        assert_eq!(store.query("", NOW, 10), [b]);
        store.clear();
        assert!(store.is_empty());
        assert!(store.query("", NOW, 10).is_empty());
    }

    #[test]
    fn it_keeps_at_most_1000_folders_and_drops_the_lowest_score_but_never_the_new_visit() {
        let mut store = Frecency::default();
        store.visit(Path::new("dir0"), NOW);
        for n in 1..LIMIT {
            visits(&mut store, Path::new(&format!("dir{n}")), 2, NOW);
        }
        assert_eq!(store.len(), LIMIT);
        store.visit(Path::new("fresh"), NOW - 30 * DAY);
        assert_eq!(store.len(), LIMIT);
        assert!(store.entries.iter().any(|e| e.path == Path::new("fresh")));
        assert!(store.entries.iter().all(|e| e.path != Path::new("dir0")));
    }

    #[test]
    fn a_missing_file_loads_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Frecency::load_from(&dir.path().join("frecency.json")).is_empty());
    }

    #[test]
    fn a_broken_file_loads_as_empty_and_is_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("frecency.json");
        fs::write(&path, "{ not json").unwrap();
        assert!(Frecency::load_from(&path).is_empty());
        assert!(dir.path().join("frecency.json.bad").exists());
        assert!(!path.exists());
    }

    #[test]
    fn a_saved_store_loads_back_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("frecency.json");
        let mut store = Frecency::default();
        visits(&mut store, Path::new("a"), 3, 5);
        store.visit(Path::new("b"), 9);
        store.save_to(&path).unwrap();
        assert_eq!(Frecency::load_from(&path), store);
        assert!(!path.with_extension("json.tmp").exists());
    }

    #[test]
    fn a_file_over_the_cap_loads_its_best_1000() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("frecency.json");
        let entries = (0..=LIMIT as u32)
            .map(|n| Entry {
                path: PathBuf::from(format!("dir{n}")),
                visits: n + 1,
                last: now_ms(),
            })
            .collect();
        Frecency { entries }.save_to(&path).unwrap();
        let loaded = Frecency::load_from(&path);
        assert_eq!(loaded.len(), LIMIT);
        assert!(loaded.entries.iter().all(|e| e.path != Path::new("dir0")));
    }

    #[test]
    fn the_store_lives_in_the_data_folder() {
        assert!(Frecency::path().is_some_and(|p| p.ends_with("frecency.json")));
    }

    #[test]
    fn the_default_store_saves_and_loads_through_the_data_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("frecency.json");
        Frecency::default().save_to(&path).unwrap();
        assert!(Frecency::load_from(&path).is_empty());
        Frecency::load().save();
    }
}
