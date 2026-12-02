use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const LIMIT: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub name: String,
    pub dir: PathBuf,
    pub item: Option<String>,
}

impl Bookmark {
    pub fn target(&self) -> PathBuf {
        match &self.item {
            Some(item) => self.dir.join(item),
            None => self.dir.clone(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmarks {
    pub list: Vec<Bookmark>,
}

pub fn suggest_name(dir: &Path, item: Option<&str>) -> String {
    item.map(str::to_string)
        .or_else(|| dir.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| dir.to_string_lossy().into_owned())
}

pub(crate) fn check_name<'a>(
    noun: &str,
    name: &str,
    taken: impl Iterator<Item = &'a str>,
) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(format!("Enter a {noun} name."));
    }
    let key = name.to_lowercase();
    if taken.into_iter().any(|t| t.to_lowercase() == key) {
        return Err(format!(
            "A {noun} named \u{201c}{name}\u{201d} already exists."
        ));
    }
    Ok(name.to_string())
}

impl Bookmarks {
    pub fn path() -> Option<PathBuf> {
        crate::services::fs_config::data_dir()
            .ok()
            .map(|d| d.join("bookmarks.json"))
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

    pub fn add(&mut self, name: &str, dir: &Path, item: Option<&str>) -> Result<usize, String> {
        let name = check_name("bookmark", name, self.list.iter().map(|b| b.name.as_str()))?;
        if self.list.len() >= LIMIT {
            return Err(format!("You can keep up to {LIMIT} bookmarks."));
        }
        self.list.push(Bookmark {
            name,
            dir: dir.to_path_buf(),
            item: item.map(str::to_string),
        });
        Ok(self.list.len() - 1)
    }

    pub fn rename(&mut self, index: usize, name: &str) -> Result<(), String> {
        if index >= self.list.len() {
            return Err("That bookmark is gone.".into());
        }
        let others = self
            .list
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != index)
            .map(|(_, b)| b.name.as_str());
        let name = check_name("bookmark", name, others)?;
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

    fn projects() -> PathBuf {
        PathBuf::from("/work/projects")
    }

    #[test]
    fn add_trims_the_name_and_returns_its_index() {
        let mut marks = Bookmarks::default();
        assert_eq!(marks.add("  Projects ", &projects(), None), Ok(0));
        assert_eq!(marks.list[0].name, "Projects");
        assert_eq!(marks.add("Notes", &projects(), Some("notes.txt")), Ok(1));
        assert_eq!(marks.list[1].item.as_deref(), Some("notes.txt"));
    }

    #[test]
    fn add_rejects_an_empty_name() {
        let mut marks = Bookmarks::default();
        assert_eq!(
            marks.add("   ", &projects(), None),
            Err("Enter a bookmark name.".into())
        );
        assert!(marks.list.is_empty());
    }

    #[test]
    fn names_are_unique_ignoring_case() {
        let mut marks = Bookmarks::default();
        marks.add("Work", &projects(), None).unwrap();
        assert_eq!(
            marks.add("WORK", Path::new("/elsewhere"), None),
            Err("A bookmark named \u{201c}WORK\u{201d} already exists.".into())
        );
        assert_eq!(marks.list.len(), 1);
    }

    #[test]
    fn rename_may_change_only_the_case_of_its_own_name() {
        let mut marks = Bookmarks::default();
        marks.add("Work", &projects(), None).unwrap();
        marks.add("Notes", &projects(), None).unwrap();
        assert_eq!(marks.rename(0, "work"), Ok(()));
        assert_eq!(marks.list[0].name, "work");
        assert!(marks.rename(1, "WORK").is_err());
        assert_eq!(marks.list[1].name, "Notes");
        assert!(marks.rename(0, " ").is_err());
        assert_eq!(marks.list[0].name, "work");
        assert!(marks.rename(9, "Gone").is_err());
    }

    #[test]
    fn remove_drops_by_index_and_ignores_a_bad_index() {
        let mut marks = Bookmarks::default();
        marks.add("A", &projects(), None).unwrap();
        marks.add("B", &projects(), None).unwrap();
        marks.remove(0);
        assert_eq!(marks.list[0].name, "B");
        marks.remove(5);
        assert_eq!(marks.list.len(), 1);
    }

    #[test]
    fn the_list_stops_at_fifty() {
        let mut marks = Bookmarks::default();
        for i in 0..LIMIT {
            marks.add(&format!("b{i}"), &projects(), None).unwrap();
        }
        assert!(marks.add("one more", &projects(), None).is_err());
        assert_eq!(marks.list.len(), LIMIT);
    }

    #[test]
    fn target_is_the_item_inside_the_folder_or_the_folder_itself() {
        let inside = Bookmark {
            name: "n".into(),
            dir: projects(),
            item: Some("notes.txt".into()),
        };
        let folder = Bookmark {
            name: "f".into(),
            dir: projects(),
            item: None,
        };
        assert_eq!(inside.target(), projects().join("notes.txt"));
        assert_eq!(folder.target(), projects());
    }

    #[test]
    fn suggest_name_prefers_the_item_then_the_folder_then_the_path() {
        assert_eq!(suggest_name(&projects(), Some("notes.txt")), "notes.txt");
        assert_eq!(suggest_name(&projects(), None), "projects");
        assert_eq!(suggest_name(Path::new("/"), None), "/");
    }

    #[test]
    fn saves_and_loads_through_a_file() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("nested/bookmarks.json");
        let mut marks = Bookmarks::load_from(&file);
        assert!(marks.list.is_empty());
        marks.add("Work", &projects(), Some("notes.txt")).unwrap();
        marks.save_to(&file).unwrap();
        assert_eq!(Bookmarks::load_from(&file), marks);
    }

    #[test]
    fn a_broken_file_is_set_aside_before_the_next_save() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("bookmarks.json");
        fs::write(&file, "{ not json").unwrap();
        assert!(Bookmarks::load_from(&file).list.is_empty());
        assert!(!file.exists());
        assert_eq!(
            fs::read_to_string(tmp.path().join("bookmarks.json.bad")).unwrap(),
            "{ not json"
        );
    }

    #[test]
    fn a_root_path_is_refused_when_saving_the_list() {
        assert!(Bookmarks::default().save_to(Path::new("/")).is_err());
    }
}
