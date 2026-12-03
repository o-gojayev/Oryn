use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitFileEntry {
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub index: Option<char>,
    #[serde(default)]
    pub worktree: Option<char>,
}

pub fn tag_from_entry(entry: &GitFileEntry) -> char {
    let index = entry.index.unwrap_or(' ');
    let worktree = entry.worktree.unwrap_or(' ');
    if index != ' ' && index != '?' {
        return if index == 'A' { 'A' } else { 'M' };
    }
    match worktree {
        '?' => '?',
        'D' => 'D',
        _ => 'M',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(file: &str, index: char, worktree: char) -> GitFileEntry {
        GitFileEntry {
            file: file.into(),
            index: Some(index),
            worktree: Some(worktree),
        }
    }

    #[test]
    fn maps_staged_untracked_modified_and_deleted() {
        assert_eq!(tag_from_entry(&entry("", 'A', ' ')), 'A');
        assert_eq!(tag_from_entry(&entry("", 'M', ' ')), 'M');
        assert_eq!(tag_from_entry(&entry("", ' ', '?')), '?');
        assert_eq!(tag_from_entry(&entry("", '?', '?')), '?');
        assert_eq!(tag_from_entry(&entry("", ' ', 'D')), 'D');
        assert_eq!(tag_from_entry(&entry("", 'D', ' ')), 'M');
    }
}
