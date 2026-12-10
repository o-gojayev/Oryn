#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Look,
    Files,
    Deleting,
    CopyMove,
    Window,
    Sidebar,
    Toolbar,
    Editor,
    Commands,
    Keyboard,
    Updates,
}

impl Section {
    pub const ALL: [Section; 11] = [
        Section::Look,
        Section::Files,
        Section::Deleting,
        Section::CopyMove,
        Section::Window,
        Section::Sidebar,
        Section::Toolbar,
        Section::Editor,
        Section::Commands,
        Section::Keyboard,
        Section::Updates,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Section::Look => "Appearance",
            Section::Files => "Files and folders",
            Section::Deleting => "Deleting",
            Section::CopyMove => "Copy and move",
            Section::Window => "Layout",
            Section::Sidebar => "Sidebar",
            Section::Toolbar => "Toolbar",
            Section::Editor => "Editor and terminal",
            Section::Commands => "Commands",
            Section::Keyboard => "Keyboard",
            Section::Updates => "Updates",
        }
    }
}

impl Section {
    pub fn summary(self) -> &'static str {
        match self {
            Section::Look => "Colours, size of text and how tightly rows sit.",
            Section::Files => "What the file lists show and how they behave.",
            Section::Deleting => "What happens when you delete files.",
            Section::CopyMove => "How files are copied and moved.",
            Section::Window => "Which panes and bars the window shows.",
            Section::Sidebar => "Which groups the sidebar on the left shows. Pinned folders and Disks are always there.",
            Section::Toolbar => "Extra buttons for the top bar. New tab, dual pane, terminal and Settings are always there.",
            Section::Editor => "Programs Oryn opens files with.",
            Section::Commands => "Your own programs, run on the selected files from the command palette.",
            Section::Keyboard => "Shortcuts for every command. Click a shortcut, then press the new keys.",
            Section::Updates => "How Oryn keeps itself up to date.",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Section::Look => "palette",
            Section::Files => "folder",
            Section::Deleting => "trash",
            Section::CopyMove => "copy",
            Section::Window => "app-window",
            Section::Sidebar => "panel-left",
            Section::Toolbar => "panel-top",
            Section::Editor => "square-terminal",
            Section::Commands => "terminal",
            Section::Keyboard => "keyboard",
            Section::Updates => "refresh-cw",
        }
    }
}

pub fn matches(query: &str, fields: &[&str]) -> bool {
    let text = fields.join(" ").to_lowercase();
    query
        .split_whitespace()
        .all(|word| text.contains(&word.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sections_are_listed_in_the_order_of_the_sidebar() {
        let titles: Vec<&str> = Section::ALL.iter().map(|s| s.title()).collect();
        assert_eq!(
            titles,
            [
                "Appearance",
                "Files and folders",
                "Deleting",
                "Copy and move",
                "Layout",
                "Sidebar",
                "Toolbar",
                "Editor and terminal",
                "Commands",
                "Keyboard",
                "Updates",
            ]
        );
    }

    #[test]
    fn every_section_has_its_own_summary_and_icon() {
        let summaries: std::collections::HashSet<&str> =
            Section::ALL.iter().map(|s| s.summary()).collect();
        let icons: std::collections::HashSet<&str> =
            Section::ALL.iter().map(|s| s.icon()).collect();
        assert_eq!(summaries.len(), Section::ALL.len());
        assert_eq!(icons.len(), Section::ALL.len());
        assert!(summaries.iter().all(|s| s.ends_with('.')));
    }

    #[test]
    fn a_query_matches_when_every_word_appears_in_any_field() {
        let fields = [
            "Show hidden files",
            "List files whose names start with a dot.",
        ];
        assert!(matches("hidden", &fields));
        assert!(matches("HIDDEN dot", &fields));
        assert!(matches("  files   hidden  ", &fields));
        assert!(!matches("hidden trash", &fields));
    }

    #[test]
    fn an_empty_query_matches_every_setting() {
        assert!(matches("", &["Anything"]));
        assert!(matches("   ", &["Anything"]));
    }

    #[test]
    fn words_may_come_from_different_fields() {
        assert!(!matches(
            "trash files",
            &["Move to Trash", "Delete sends items"]
        ));
        assert!(matches(
            "trash items",
            &["Move to Trash", "Delete sends items"]
        ));
    }
}
