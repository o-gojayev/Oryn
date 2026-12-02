use std::fs;
use std::path::{Path, PathBuf};

pub const MAX_TAGS: usize = 30;

pub const SWATCHES: [u32; 12] = [
    0xff453a, 0xff9f0a, 0xffd60a, 0x34c759, 0x0a84ff, 0xbf5af2, 0x8e8e93, 0xff375f, 0x64d2ff,
    0x5e5ce6, 0xac8e68, 0x63e6be,
];

const BUILTIN: [(&str, u32); 7] = [
    ("Red", 0xff453a),
    ("Orange", 0xff9f0a),
    ("Yellow", 0xffd60a),
    ("Green", 0x34c759),
    ("Blue", 0x0a84ff),
    ("Purple", 0xbf5af2),
    ("Gray", 0x8e8e93),
];

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TagDef {
    pub name: String,
    pub color: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TagDefs {
    pub list: Vec<TagDef>,
}

impl Default for TagDefs {
    fn default() -> Self {
        Self {
            list: BUILTIN
                .iter()
                .map(|(name, color)| TagDef {
                    name: (*name).to_string(),
                    color: *color,
                })
                .collect(),
        }
    }
}

impl TagDefs {
    pub fn path() -> Option<PathBuf> {
        crate::services::fs_config::data_dir()
            .ok()
            .map(|d| d.join("tag_defs.json"))
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        match serde_json::from_str::<Self>(&text) {
            Ok(defs) if !defs.list.is_empty() => defs,
            _ => {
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

    pub fn color(&self, name: &str) -> Option<u32> {
        self.list.iter().find(|d| d.name == name).map(|d| d.color)
    }

    pub fn add(&mut self, name: &str, color: u32) -> Result<(), String> {
        let name = self.checked_name(name, None)?;
        if self.list.len() >= MAX_TAGS {
            return Err(format!("You can have up to {MAX_TAGS} tags."));
        }
        self.list.push(TagDef { name, color });
        Ok(())
    }

    pub fn rename(&mut self, old: &str, new: &str) -> Result<(), String> {
        let i = self.index(old)?;
        let new = self.checked_name(new, Some(i))?;
        self.list[i].name = new;
        Ok(())
    }

    pub fn recolor(&mut self, name: &str, color: u32) -> Result<(), String> {
        let i = self.index(name)?;
        self.list[i].color = color;
        Ok(())
    }

    pub fn remove(&mut self, name: &str) -> Result<(), String> {
        let i = self.index(name)?;
        self.list.remove(i);
        Ok(())
    }

    fn index(&self, name: &str) -> Result<usize, String> {
        self.list
            .iter()
            .position(|d| d.name == name)
            .ok_or_else(|| format!("No tag named \u{201c}{name}\u{201d}."))
    }

    fn checked_name(&self, name: &str, except: Option<usize>) -> Result<String, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Enter a tag name.".into());
        }
        let folded = name.to_lowercase();
        let clash = self
            .list
            .iter()
            .enumerate()
            .any(|(i, d)| Some(i) != except && d.name.to_lowercase() == folded);
        if clash {
            return Err(format!(
                "A tag named \u{201c}{name}\u{201d} already exists."
            ));
        }
        Ok(name.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(d: &TagDefs) -> Vec<&str> {
        d.list.iter().map(|t| t.name.as_str()).collect()
    }

    #[test]
    fn builtin_tags_keep_todays_colours() {
        let d = TagDefs::default();
        assert_eq!(
            names(&d),
            ["Red", "Orange", "Yellow", "Green", "Blue", "Purple", "Gray"]
        );
        assert_eq!(d.color("Red"), Some(0xff453a));
        assert_eq!(d.color("Orange"), Some(0xff9f0a));
        assert_eq!(d.color("Yellow"), Some(0xffd60a));
        assert_eq!(d.color("Green"), Some(0x34c759));
        assert_eq!(d.color("Blue"), Some(0x0a84ff));
        assert_eq!(d.color("Purple"), Some(0xbf5af2));
        assert_eq!(d.color("Gray"), Some(0x8e8e93));
    }

    #[test]
    fn swatches_are_twelve_distinct_colours() {
        let mut seen = SWATCHES.to_vec();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), 12);
        for c in [0xff375f, 0x64d2ff, 0x5e5ce6, 0xac8e68, 0x63e6be] {
            assert!(SWATCHES.contains(&c));
        }
    }

    #[test]
    fn a_missing_or_broken_file_gives_the_builtin_tags() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(
            TagDefs::load_from(&tmp.path().join("none.json")),
            TagDefs::default()
        );
        let broken = tmp.path().join("broken.json");
        fs::write(&broken, "{ not json").unwrap();
        assert_eq!(TagDefs::load_from(&broken), TagDefs::default());
    }

    #[test]
    fn defs_round_trip_through_a_file() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("cfg/tag_defs.json");
        let mut d = TagDefs::default();
        d.add("Work", 0x64d2ff).unwrap();
        d.save_to(&file).unwrap();
        assert_eq!(TagDefs::load_from(&file), d);
    }

    #[test]
    fn add_trims_the_name_and_appends_it() {
        let mut d = TagDefs::default();
        d.add("  Work  ", 0x64d2ff).unwrap();
        assert_eq!(d.list.last().unwrap().name, "Work");
        assert_eq!(d.color("Work"), Some(0x64d2ff));
    }

    #[test]
    fn add_rejects_an_empty_name() {
        let mut d = TagDefs::default();
        assert_eq!(d.add("   ", 0x64d2ff), Err("Enter a tag name.".into()));
        assert_eq!(d.list.len(), 7);
    }

    #[test]
    fn add_rejects_a_name_that_exists_ignoring_case() {
        let mut d = TagDefs::default();
        assert_eq!(
            d.add("red", 0x64d2ff),
            Err("A tag named \u{201c}red\u{201d} already exists.".into())
        );
        assert_eq!(d.list.len(), 7);
    }

    #[test]
    fn at_most_thirty_tags() {
        let mut d = TagDefs { list: vec![] };
        for i in 0..MAX_TAGS {
            d.add(&format!("t{i}"), 0x64d2ff).unwrap();
        }
        assert_eq!(
            d.add("extra", 0x64d2ff),
            Err("You can have up to 30 tags.".into())
        );
        assert_eq!(d.list.len(), MAX_TAGS);
    }

    #[test]
    fn rename_keeps_colour_and_position() {
        let mut d = TagDefs::default();
        d.rename("Red", "Urgent").unwrap();
        assert_eq!(d.list[0].name, "Urgent");
        assert_eq!(d.list[0].color, 0xff453a);
        assert_eq!(d.color("Red"), None);
    }

    #[test]
    fn rename_allows_a_case_only_change() {
        let mut d = TagDefs::default();
        d.rename("Red", "RED").unwrap();
        assert_eq!(d.list[0].name, "RED");
    }

    #[test]
    fn rename_rejects_a_clash_empty_name_and_unknown_tags() {
        let mut d = TagDefs::default();
        assert_eq!(
            d.rename("Red", "blue"),
            Err("A tag named \u{201c}blue\u{201d} already exists.".into())
        );
        assert_eq!(d.rename("Red", " "), Err("Enter a tag name.".into()));
        assert!(d.rename("Nope", "X").is_err());
        assert_eq!(names(&d)[0], "Red");
    }

    #[test]
    fn recolor_changes_only_the_colour() {
        let mut d = TagDefs::default();
        d.recolor("Blue", 0x63e6be).unwrap();
        assert_eq!(d.color("Blue"), Some(0x63e6be));
        assert_eq!(names(&d)[4], "Blue");
        assert!(d.recolor("Nope", 0).is_err());
    }

    #[test]
    fn remove_drops_only_that_tag() {
        let mut d = TagDefs::default();
        d.remove("Orange").unwrap();
        assert_eq!(
            names(&d),
            ["Red", "Yellow", "Green", "Blue", "Purple", "Gray"]
        );
        assert!(d.remove("Orange").is_err());
    }

    #[test]
    fn unknown_names_have_no_colour() {
        assert_eq!(TagDefs::default().color("Nope"), None);
    }

    #[test]
    fn a_broken_file_is_kept_aside_before_the_defaults_are_used() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("tag_defs.json");
        fs::write(&path, "{ not json").unwrap();
        let defs = TagDefs::load_from(&path);
        assert_eq!(defs.list.len(), 7);
        assert!(!path.exists());
        assert_eq!(
            fs::read_to_string(tmp.path().join("tag_defs.json.bad")).unwrap(),
            "{ not json"
        );
    }

    #[test]
    fn a_root_path_is_refused_when_saving_the_tag_names() {
        assert!(TagDefs::default().save_to(Path::new("/")).is_err());
    }
}
