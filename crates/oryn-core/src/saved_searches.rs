use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

use crate::bookmarks::check_name;
use crate::tools::filter::{parse_modified_at, parse_size};
use crate::tools::find::FindQuery;

pub const RESULT_LIMIT: usize = 5000;

const BLANK: &str = "Type a name, some text, a size or a date to search for.";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSearch {
    pub name: String,
    pub root: PathBuf,
    pub name_query: String,
    pub content: String,
    pub size: String,
    pub modified: String,
    pub case: bool,
    pub regex: bool,
    pub hidden: bool,
}

impl SavedSearch {
    pub fn suggest_name(&self) -> String {
        [&self.name_query, &self.content, &self.modified, &self.size]
            .into_iter()
            .map(|text| text.trim())
            .find(|text| !text.is_empty())
            .unwrap_or("Search")
            .to_string()
    }

    pub fn query(&self) -> Result<FindQuery, String> {
        self.query_at(Local::now())
    }

    pub fn query_at(&self, now: DateTime<Local>) -> Result<FindQuery, String> {
        let size = parse_size(&self.size).map_err(|e| format!("Size: {e}"))?;
        let modified =
            parse_modified_at(&self.modified, now).map_err(|e| format!("Modified: {e}"))?;
        let query = FindQuery {
            root: self.root.clone(),
            name: self.name_query.trim().to_string(),
            content: self.content.clone(),
            case_sensitive: self.case,
            regex: self.regex,
            hidden: self.hidden,
            limit: RESULT_LIMIT,
            size,
            modified,
        };
        if query.name.is_empty() && query.content.is_empty() && size.is_none() && modified.is_none()
        {
            return Err(BLANK.into());
        }
        Ok(query)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSearches {
    pub list: Vec<SavedSearch>,
}

impl SavedSearches {
    pub fn path() -> Option<PathBuf> {
        crate::services::fs_config::data_dir()
            .ok()
            .map(|d| d.join("saved_searches.json"))
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        match serde_json::from_str(&text) {
            Ok(found) => found,
            Err(_) => {
                let _ = fs::rename(path, path.with_extension("json.bad"));
                Self::default()
            }
        }
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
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
        if let Some(p) = Self::path() {
            let _ = self.save_to(&p);
        }
    }

    pub fn add(&mut self, name: &str, search: &SavedSearch) -> Result<usize, String> {
        let name = check_name(
            "saved search",
            name,
            self.list.iter().map(|s| s.name.as_str()),
        )?;
        self.list.push(SavedSearch {
            name,
            ..search.clone()
        });
        Ok(self.list.len() - 1)
    }

    pub fn rename(&mut self, index: usize, name: &str) -> Result<(), String> {
        if index >= self.list.len() {
            return Err("That saved search is gone.".into());
        }
        let others = self
            .list
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != index)
            .map(|(_, s)| s.name.as_str());
        let name = check_name("saved search", name, others)?;
        self.list[index].name = name;
        Ok(())
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.list.len() {
            self.list.remove(index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn pdfs() -> SavedSearch {
        SavedSearch {
            root: PathBuf::from("/work/docs"),
            name_query: ".pdf".into(),
            size: ">1 MB".into(),
            modified: "7d".into(),
            ..SavedSearch::default()
        }
    }

    fn at(day: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, day, 12, 0, 0).unwrap()
    }

    #[test]
    fn add_trims_the_name_keeps_the_filters_and_returns_the_index() {
        let mut saved = SavedSearches::default();
        assert_eq!(saved.add("  PDFs ", &pdfs()), Ok(0));
        assert_eq!(saved.add("Videos", &pdfs()), Ok(1));
        assert_eq!(saved.list[0].name, "PDFs");
        assert_eq!(saved.list[0].modified, "7d");
        assert_eq!(saved.list[0].root, PathBuf::from("/work/docs"));
    }

    #[test]
    fn add_rejects_an_empty_name() {
        let mut saved = SavedSearches::default();
        assert_eq!(
            saved.add("  ", &pdfs()),
            Err("Enter a saved search name.".into())
        );
        assert!(saved.list.is_empty());
    }

    #[test]
    fn names_are_unique_ignoring_case() {
        let mut saved = SavedSearches::default();
        saved.add("PDFs", &pdfs()).unwrap();
        assert_eq!(
            saved.add("pdfs", &pdfs()),
            Err("A saved search named \u{201c}pdfs\u{201d} already exists.".into())
        );
        assert_eq!(saved.list.len(), 1);
    }

    #[test]
    fn rename_may_change_the_case_of_its_own_name_but_not_take_another() {
        let mut saved = SavedSearches::default();
        saved.add("PDFs", &pdfs()).unwrap();
        saved.add("Videos", &pdfs()).unwrap();
        assert_eq!(saved.rename(0, "pdfs"), Ok(()));
        assert_eq!(saved.list[0].name, "pdfs");
        assert!(saved.rename(1, "PDFS").is_err());
        assert!(saved.rename(1, " ").is_err());
        assert_eq!(saved.list[1].name, "Videos");
        assert_eq!(
            saved.rename(7, "Gone"),
            Err("That saved search is gone.".into())
        );
    }

    #[test]
    fn remove_drops_by_index_and_ignores_a_bad_index() {
        let mut saved = SavedSearches::default();
        saved.add("A", &pdfs()).unwrap();
        saved.add("B", &pdfs()).unwrap();
        saved.remove(0);
        assert_eq!(saved.list[0].name, "B");
        saved.remove(4);
        assert_eq!(saved.list.len(), 1);
    }

    #[test]
    fn saves_and_loads_through_a_file() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("nested/saved_searches.json");
        let mut saved = SavedSearches::load_from(&file);
        assert!(saved.list.is_empty());
        saved.add("PDFs", &pdfs()).unwrap();
        saved.save_to(&file).unwrap();
        assert_eq!(SavedSearches::load_from(&file), saved);
    }

    #[test]
    fn a_broken_file_is_set_aside_and_loads_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("saved_searches.json");
        fs::write(&file, "{ not json").unwrap();
        assert!(SavedSearches::load_from(&file).list.is_empty());
        assert!(!file.exists());
        assert!(tmp.path().join("saved_searches.json.bad").exists());
    }

    #[test]
    fn a_root_path_is_refused_when_saving_the_list() {
        assert!(SavedSearches::default().save_to(Path::new("/")).is_err());
    }

    #[test]
    fn a_relative_date_is_measured_from_the_moment_of_the_run() {
        let search = pdfs();
        let early = search.query_at(at(10)).unwrap().modified.unwrap();
        let late = search.query_at(at(20)).unwrap().modified.unwrap();
        let edge = at(10).timestamp() - 7 * 86_400;
        assert!(early.contains(edge) && !early.contains(edge - 1));
        assert!(!late.contains(edge) && late.contains(edge + 10 * 86_400));
    }

    #[test]
    fn query_at_carries_every_field() {
        let search = SavedSearch {
            content: "todo".into(),
            case: true,
            regex: true,
            hidden: true,
            ..pdfs()
        };
        let q = search.query_at(at(10)).unwrap();
        assert_eq!(q.root, PathBuf::from("/work/docs"));
        assert_eq!(q.name, ".pdf");
        assert_eq!(q.content, "todo");
        assert!(q.case_sensitive && q.regex && q.hidden);
        assert_eq!(q.limit, RESULT_LIMIT);
        assert!(q.size.is_some());
    }

    #[test]
    fn query_at_names_the_bad_filter() {
        let bad_size = SavedSearch {
            size: ">10 XB".into(),
            ..pdfs()
        };
        assert!(bad_size.query_at(at(1)).unwrap_err().starts_with("Size: "));
        let bad_date = SavedSearch {
            modified: "7x".into(),
            ..pdfs()
        };
        assert!(bad_date
            .query_at(at(1))
            .unwrap_err()
            .starts_with("Modified: "));
    }

    #[test]
    fn a_search_with_nothing_to_look_for_is_refused() {
        let blank = SavedSearch {
            root: PathBuf::from("/work"),
            name_query: "  ".into(),
            ..SavedSearch::default()
        };
        assert_eq!(blank.query_at(at(1)).unwrap_err(), BLANK);
    }

    #[test]
    fn the_suggested_name_comes_from_the_first_filled_field() {
        let mut search = pdfs();
        assert_eq!(search.suggest_name(), ".pdf");
        search.name_query = " ".into();
        search.content = "todo".into();
        assert_eq!(search.suggest_name(), "todo");
        search.content.clear();
        assert_eq!(search.suggest_name(), "7d");
        search.modified.clear();
        assert_eq!(search.suggest_name(), ">1 MB");
        search.size.clear();
        assert_eq!(search.suggest_name(), "Search");
    }
}
