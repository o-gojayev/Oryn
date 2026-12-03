#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Look,
    Files,
    Deleting,
    CopyMove,
    Window,
    Editor,
    Updates,
}

impl Section {
    pub const ALL: [Section; 7] = [
        Section::Look,
        Section::Files,
        Section::Deleting,
        Section::CopyMove,
        Section::Window,
        Section::Editor,
        Section::Updates,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Section::Look => "Look",
            Section::Files => "Files and folders",
            Section::Deleting => "Deleting",
            Section::CopyMove => "Copy and move",
            Section::Window => "Window",
            Section::Editor => "Editor and terminal",
            Section::Updates => "Updates",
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
                "Look",
                "Files and folders",
                "Deleting",
                "Copy and move",
                "Window",
                "Editor and terminal",
                "Updates",
            ]
        );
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
