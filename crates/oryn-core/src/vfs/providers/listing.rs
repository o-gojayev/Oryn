use crate::vfs::types::FileItem;
use std::collections::HashMap;

pub(crate) struct Listing {
    prefix: String,
    dirs: Vec<FileItem>,
    files: Vec<FileItem>,
    seen: HashMap<String, usize>,
}

impl Listing {
    pub(crate) fn under(inner: &str) -> Self {
        let inner = inner.trim_matches('/');
        Self {
            prefix: if inner.is_empty() {
                String::new()
            } else {
                format!("{inner}/")
            },
            dirs: Vec::new(),
            files: Vec::new(),
            seen: HashMap::new(),
        }
    }

    pub(crate) fn add(
        &mut self,
        name: &str,
        is_dir: bool,
        size: u64,
        mtime: impl FnOnce() -> String,
    ) {
        let Some(remainder) = name.strip_prefix(&self.prefix) else {
            return;
        };
        if remainder.is_empty() {
            return;
        }
        match remainder.find('/') {
            Some(slash) => {
                let own = slash + 1 == remainder.len();
                let date = if own { mtime() } else { String::new() };
                self.dir(&remainder[..slash], own.then_some(date));
            }
            None if is_dir => self.dir(remainder, Some(mtime())),
            None => self.files.push(FileItem {
                display: remainder.to_string(),
                base: remainder.to_string(),
                is_dir: false,
                size: Some(size),
                mtime: mtime(),
            }),
        }
    }

    fn dir(&mut self, base: &str, date: Option<String>) {
        if let Some(&at) = self.seen.get(base) {
            if let Some(date) = date {
                self.dirs[at].mtime = date;
            }
            return;
        }
        self.seen.insert(base.to_string(), self.dirs.len());
        self.dirs.push(FileItem {
            display: format!("/{base}"),
            base: base.to_string(),
            is_dir: true,
            size: None,
            mtime: date.unwrap_or_default(),
        });
    }

    pub(crate) fn finish(mut self) -> Vec<FileItem> {
        self.dirs.sort_by_key(|item| item.base.to_lowercase());
        self.files.sort_by_key(|item| item.base.to_lowercase());
        self.dirs.extend(self.files);
        self.dirs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(items: &[FileItem]) -> Vec<(&str, bool)> {
        items.iter().map(|i| (i.base.as_str(), i.is_dir)).collect()
    }

    #[test]
    fn folders_come_first_and_each_shows_once_with_its_own_date() {
        let mut listing = Listing::under("");
        listing.add("b.txt", false, 1, || "f".into());
        listing.add("docs/a.txt", false, 1, || "x".into());
        listing.add("docs/", true, 0, || "d".into());
        listing.add("Apps", true, 0, || "a".into());
        listing.add("docs/deep/c.txt", false, 1, || "y".into());
        let items = listing.finish();
        assert_eq!(
            names(&items),
            [("Apps", true), ("docs", true), ("b.txt", false)]
        );
        assert_eq!(items[1].mtime, "d");
        assert_eq!(items[0].display, "/Apps");
        assert_eq!(items[2].size, Some(1));
    }

    #[test]
    fn a_listing_inside_a_folder_shows_only_its_children() {
        let mut listing = Listing::under("/docs/");
        listing.add("docs/", true, 0, || "d".into());
        listing.add("docs/a.txt", false, 3, || "x".into());
        listing.add("docs/deep/c.txt", false, 1, || "y".into());
        listing.add("other/b.txt", false, 1, || "z".into());
        let items = listing.finish();
        assert_eq!(names(&items), [("deep", true), ("a.txt", false)]);
        assert_eq!(items[0].mtime, "");
    }
}
