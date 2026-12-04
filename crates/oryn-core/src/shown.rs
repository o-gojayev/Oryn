use serde::{Deserialize, Serialize};

pub trait Optional: Copy + Eq + 'static {
    const ALL: &'static [Self];
    fn key(self) -> &'static str;
    fn title(self) -> &'static str;
}

pub trait Visibility<T> {
    fn shows(&self, item: T) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Shown<T>(Vec<T>);

impl<T> Default for Shown<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T: Optional> Shown<T> {
    pub fn all() -> Self {
        Self(T::ALL.to_vec())
    }

    pub fn set(&mut self, item: T, on: bool) {
        self.0.retain(|s| *s != item);
        if on {
            self.0.push(item);
        }
    }

    pub fn toggle(&mut self, item: T) {
        let on = !self.shows(item);
        self.set(item, on);
    }
}

impl<T: Optional> Visibility<T> for Shown<T> {
    fn shows(&self, item: T) -> bool {
        self.0.contains(&item)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SidebarSection {
    Bookmarks,
    Searches,
    Remote,
    Tags,
}

impl Optional for SidebarSection {
    const ALL: &'static [Self] = &[
        SidebarSection::Bookmarks,
        SidebarSection::Searches,
        SidebarSection::Remote,
        SidebarSection::Tags,
    ];

    fn key(self) -> &'static str {
        match self {
            SidebarSection::Bookmarks => "bookmarks",
            SidebarSection::Searches => "searches",
            SidebarSection::Remote => "remote",
            SidebarSection::Tags => "tags",
        }
    }

    fn title(self) -> &'static str {
        match self {
            SidebarSection::Bookmarks => "Bookmarks",
            SidebarSection::Searches => "Saved searches",
            SidebarSection::Remote => "Servers",
            SidebarSection::Tags => "Tags",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolbarButton {
    Sync,
    Flat,
    Remote,
    Shelf,
}

impl Optional for ToolbarButton {
    const ALL: &'static [Self] = &[
        ToolbarButton::Sync,
        ToolbarButton::Flat,
        ToolbarButton::Remote,
        ToolbarButton::Shelf,
    ];

    fn key(self) -> &'static str {
        match self {
            ToolbarButton::Sync => "sync",
            ToolbarButton::Flat => "flat",
            ToolbarButton::Remote => "remote",
            ToolbarButton::Shelf => "shelf",
        }
    }

    fn title(self) -> &'static str {
        match self {
            ToolbarButton::Sync => "Sync browsing",
            ToolbarButton::Flat => "Flat view",
            ToolbarButton::Remote => "Remote servers",
            ToolbarButton::Shelf => "Shelf",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_extra_shows_until_turned_on() {
        let none = Shown::<SidebarSection>::default();
        assert!(SidebarSection::ALL.iter().all(|s| !none.shows(*s)));
        let every = Shown::<ToolbarButton>::all();
        assert!(ToolbarButton::ALL.iter().all(|b| every.shows(*b)));
    }

    #[test]
    fn toggling_twice_hides_again_and_set_does_not_repeat() {
        let mut shown = Shown::default();
        shown.toggle(SidebarSection::Tags);
        assert!(shown.shows(SidebarSection::Tags));
        assert!(!shown.shows(SidebarSection::Remote));
        shown.set(SidebarSection::Tags, true);
        assert_eq!(shown, Shown(vec![SidebarSection::Tags]));
        shown.toggle(SidebarSection::Tags);
        assert_eq!(shown, Shown::default());
    }

    #[test]
    fn keys_and_titles_match_the_window() {
        let keys: Vec<&str> = SidebarSection::ALL.iter().map(|s| s.key()).collect();
        assert_eq!(keys, ["bookmarks", "searches", "remote", "tags"]);
        let titles: Vec<&str> = SidebarSection::ALL.iter().map(|s| s.title()).collect();
        assert_eq!(titles, ["Bookmarks", "Saved searches", "Servers", "Tags"]);
        let keys: Vec<&str> = ToolbarButton::ALL.iter().map(|b| b.key()).collect();
        assert_eq!(keys, ["sync", "flat", "remote", "shelf"]);
        let titles: Vec<&str> = ToolbarButton::ALL.iter().map(|b| b.title()).collect();
        assert_eq!(
            titles,
            ["Sync browsing", "Flat view", "Remote servers", "Shelf"]
        );
    }

    #[test]
    fn saves_as_a_list_of_names() {
        let mut shown = Shown::default();
        shown.set(ToolbarButton::Shelf, true);
        shown.set(ToolbarButton::Sync, true);
        let text = serde_json::to_string(&shown).unwrap();
        assert_eq!(text, r#"["shelf","sync"]"#);
        assert_eq!(
            serde_json::from_str::<Shown<ToolbarButton>>(&text).unwrap(),
            shown
        );
    }
}
