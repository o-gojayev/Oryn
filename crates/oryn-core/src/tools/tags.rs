use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Tags {
    #[serde(flatten)]
    map: BTreeMap<String, Vec<String>>,
}

fn key(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

impl Tags {
    pub fn path() -> Option<PathBuf> {
        crate::services::fs_config::data_dir()
            .ok()
            .map(|d| d.join("tags.json"))
    }

    pub fn load_from(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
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

    pub fn of(&self, p: &Path) -> &[String] {
        self.map.get(&key(p)).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn has(&self, p: &Path, color: &str) -> bool {
        self.of(p).iter().any(|c| c == color)
    }

    pub fn toggle(&mut self, paths: &[PathBuf], color: &str) -> bool {
        let on = !paths.iter().all(|p| self.has(p, color));
        for p in paths {
            let k = key(p);
            let list = self.map.entry(k.clone()).or_default();
            list.retain(|c| c != color);
            if on {
                list.push(color.to_string());
            }
            if list.is_empty() {
                self.map.remove(&k);
            }
        }
        on
    }

    pub fn tagged(&self, color: &str) -> Vec<PathBuf> {
        self.map
            .iter()
            .filter(|(_, v)| v.iter().any(|c| c == color))
            .map(|(k, _)| PathBuf::from(k))
            .filter(|p| p.exists())
            .collect()
    }

    pub fn rename_tag(&mut self, old: &str, new: &str) {
        for list in self.map.values_mut() {
            if list.iter().any(|c| c == old) {
                let mut renamed: Vec<String> = Vec::with_capacity(list.len());
                for c in list.drain(..) {
                    let c = if c == old { new.to_string() } else { c };
                    if !renamed.contains(&c) {
                        renamed.push(c);
                    }
                }
                *list = renamed;
            }
        }
    }

    pub fn remove_tag(&mut self, name: &str) {
        for list in self.map.values_mut() {
            list.retain(|c| c != name);
        }
        self.map.retain(|_, v| !v.is_empty());
    }

    pub fn moved(&mut self, pairs: &[(PathBuf, PathBuf)]) {
        let mut carried = Vec::new();
        for (from, to) in pairs {
            let prefix = key(from);
            let found: Vec<String> = self
                .map
                .keys()
                .filter(|k| is_within(k, &prefix))
                .cloned()
                .collect();
            for k in found {
                if let Some(v) = self.map.remove(&k) {
                    carried.push((format!("{}{}", key(to), &k[prefix.len()..]), v));
                }
            }
        }
        for (_, to) in pairs {
            let prefix = key(to);
            self.map.retain(|k, _| !is_within(k, &prefix));
        }
        self.map.extend(carried);
    }
}

fn is_within(k: &str, prefix: &str) -> bool {
    k == prefix
        || k.strip_prefix(prefix)
            .is_some_and(|r| r.starts_with(['/', '\\']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggles_lists_and_persists() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a");
        let b = tmp.path().join("b");
        fs::write(&a, "").unwrap();
        fs::write(&b, "").unwrap();
        let mut t = Tags::default();
        assert!(t.toggle(std::slice::from_ref(&a), "Blue"));
        assert!(t.toggle(&[a.clone(), b.clone()], "Red"));
        assert_eq!(t.of(&a), ["Blue", "Red"]);
        assert!(!t.toggle(std::slice::from_ref(&a), "Blue"));
        assert_eq!(t.tagged("Red").len(), 2);
        assert!(!t.toggle(&[a.clone(), b.clone()], "Red"));
        assert!(t.of(&b).is_empty());
        t.toggle(std::slice::from_ref(&a), "Green");
        let file = tmp.path().join("cfg/tags.json");
        t.save_to(&file).unwrap();
        assert_eq!(Tags::load_from(&file), t);
        t.moved(&[(a.clone(), tmp.path().join("c"))]);
        assert!(t.of(&a).is_empty());
        assert_eq!(t.of(&tmp.path().join("c")), ["Green"]);
    }

    #[test]
    fn a_swap_trades_the_tags_of_the_two_names() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a");
        let b = tmp.path().join("b");
        let mut t = Tags::default();
        t.toggle(std::slice::from_ref(&a), "Red");
        t.toggle(std::slice::from_ref(&b), "Blue");
        t.moved(&[(a.clone(), b.clone()), (b.clone(), a.clone())]);
        assert_eq!(t.of(&a), ["Blue"]);
        assert_eq!(t.of(&b), ["Red"]);
    }

    #[test]
    fn a_folder_move_carries_the_tags_below_it_and_a_stale_tag_at_the_new_name_goes() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("dir");
        let moved = tmp.path().join("moved");
        let old_file = tmp.path().join("old.txt");
        let mut t = Tags::default();
        t.toggle(std::slice::from_ref(&dir.join("x.txt")), "Green");
        t.toggle(std::slice::from_ref(&moved.join("x.txt")), "Red");
        t.moved(&[(dir.clone(), moved.clone())]);
        assert_eq!(t.of(&moved.join("x.txt")), ["Green"]);
        assert!(t.of(&dir.join("x.txt")).is_empty());
        t.toggle(std::slice::from_ref(&old_file), "Blue");
        t.moved(&[(tmp.path().join("gone.txt"), old_file.clone())]);
        assert!(t.of(&old_file).is_empty());
    }

    #[test]
    fn renames_a_tag_without_duplicates() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a");
        let b = tmp.path().join("b");
        fs::write(&a, "").unwrap();
        fs::write(&b, "").unwrap();
        let mut t = Tags::default();
        t.toggle(&[a.clone(), b.clone()], "Red");
        t.toggle(std::slice::from_ref(&b), "Blue");
        t.toggle(std::slice::from_ref(&a), "Urgent");
        t.rename_tag("Red", "Urgent");
        assert_eq!(t.of(&a), ["Urgent"]);
        assert_eq!(t.of(&b), ["Urgent", "Blue"]);
        assert!(t.tagged("Red").is_empty());
    }

    #[test]
    fn removing_a_tag_drops_it_everywhere() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a");
        let b = tmp.path().join("b");
        fs::write(&a, "").unwrap();
        fs::write(&b, "").unwrap();
        let mut t = Tags::default();
        t.toggle(&[a.clone(), b.clone()], "Red");
        t.toggle(std::slice::from_ref(&b), "Blue");
        t.remove_tag("Red");
        assert_eq!(t.of(&b), ["Blue"]);
        assert!(t.of(&a).is_empty());
        assert!(t.tagged("Red").is_empty());
        t.remove_tag("Blue");
        assert_eq!(t, Tags::default());
    }

    #[test]
    fn renaming_a_tag_leaves_files_without_it_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a");
        let b = tmp.path().join("b");
        fs::write(&a, "").unwrap();
        fs::write(&b, "").unwrap();
        let mut t = Tags::default();
        t.toggle(std::slice::from_ref(&a), "Red");
        t.toggle(std::slice::from_ref(&b), "Blue");
        t.rename_tag("Red", "Urgent");
        assert_eq!(t.of(&a), ["Urgent"]);
        assert_eq!(t.of(&b), ["Blue"]);
    }
}
