use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::no_replace::rename_to_free_name;
use crate::ui::rename::{numbered_name, split_name};
use crate::undo::Change;

const FALLBACK: &str = "New Folder";
const MIN_CHARS: usize = 3;

pub struct Grouped {
    pub folder: PathBuf,
    pub changes: Vec<Change>,
}

pub fn suggested_name(names: &[&str]) -> String {
    let stems: Vec<Vec<char>> = names
        .iter()
        .map(|n| split_name(n).0.chars().collect())
        .collect();
    let Some(first) = stems.first() else {
        return FALLBACK.into();
    };
    let shared = stems.iter().fold(first.len(), |len, s| {
        first
            .iter()
            .zip(s)
            .take(len)
            .take_while(|(a, b)| a == b)
            .count()
    });
    let cut_in_number = shared > 0
        && first[shared - 1].is_ascii_digit()
        && stems
            .iter()
            .any(|s| s.get(shared).is_some_and(char::is_ascii_digit));
    let mut start = &first[..shared];
    if cut_in_number {
        start = trim_end(start, |c| c.is_ascii_digit());
    }
    let start = trim_end(start, |c| matches!(c, '_' | '-' | ' ' | '.'));
    if start.len() < MIN_CHARS {
        return FALLBACK.into();
    }
    start.iter().collect()
}

fn trim_end(chars: &[char], drop: impl Fn(char) -> bool) -> &[char] {
    let keep = chars.iter().rposition(|&c| !drop(c)).map_or(0, |i| i + 1);
    &chars[..keep]
}

fn undo_moves(moved: &[(&PathBuf, PathBuf)], folder: &Path) -> String {
    let stayed: Vec<String> = moved
        .iter()
        .rev()
        .filter(|(from, now)| fs::rename(now, from).is_err())
        .map(|(_, now)| format!("\u{201c}{}\u{201d}", now.display()))
        .collect();
    if !stayed.is_empty() {
        return format!(
            " These items stayed in the new folder: {}.",
            stayed.join(", ")
        );
    }
    match fs::remove_dir(folder) {
        Ok(()) => String::new(),
        Err(e) => format!(
            " The new folder \u{201c}{}\u{201d} could not be removed: {e}",
            folder.file_name().unwrap_or_default().to_string_lossy()
        ),
    }
}

pub fn group_into_folder(dir: &Path, sources: &[PathBuf]) -> Result<Grouped, String> {
    let names: Vec<String> = sources
        .iter()
        .map(|s| {
            s.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    let mut seen = HashSet::new();
    if let Some(twin) = names.iter().find(|n| !seen.insert(n.as_str())) {
        return Err(format!("Two items are both named \u{201c}{twin}\u{201d}."));
    }
    let base = suggested_name(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let taken = |n: &str| dir.join(n).symlink_metadata().is_ok();
    let name = if taken(&base) {
        numbered_name(&base, true, taken)
    } else {
        base
    };
    let folder = dir.join(&name);
    fs::create_dir(&folder).map_err(|e| e.to_string())?;
    let mut moved: Vec<(&PathBuf, PathBuf)> = Vec::new();
    for (source, file) in sources.iter().zip(&names) {
        let to = folder.join(file);
        if let Err(e) = rename_to_free_name(source, &to) {
            let note = undo_moves(&moved, &folder);
            return Err(format!("Could not move \u{201c}{file}\u{201d}: {e}{note}"));
        }
        moved.push((source, to));
    }
    let mut changes: Vec<Change> = Change::created(&folder, true).into_iter().collect();
    changes.extend(
        moved
            .iter()
            .filter_map(|(from, to)| Change::moved(from, to)),
    );
    Ok(Grouped { folder, changes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::undo::Journal;

    fn suggest(names: &[&str]) -> String {
        suggested_name(names)
    }

    #[test]
    fn a_shared_start_names_the_folder() {
        assert_eq!(suggest(&["IMG_2024_01.jpg", "IMG_2024_02.jpg"]), "IMG_2024");
        assert_eq!(
            suggest(&["report1.txt", "report2.txt", "report3.md"]),
            "report"
        );
        assert_eq!(
            suggest(&["Trip - day one.txt", "Trip - day two.txt"]),
            "Trip - day"
        );
    }

    #[test]
    fn a_number_that_is_whole_in_every_name_stays() {
        assert_eq!(suggest(&["IMG_2024.jpg", "IMG_2024_edit.jpg"]), "IMG_2024");
    }

    #[test]
    fn no_shared_start_or_a_short_one_gives_the_default() {
        assert_eq!(suggest(&["alpha.txt", "beta.txt"]), "New Folder");
        assert_eq!(suggest(&["ab_1.txt", "ab_2.txt"]), "New Folder");
        assert_eq!(suggest(&["2024.txt", "2025.txt"]), "New Folder");
        assert_eq!(suggest(&[]), "New Folder");
    }

    #[test]
    fn one_item_suggests_its_own_stem() {
        assert_eq!(suggest(&["holiday.jpg"]), "holiday");
        assert_eq!(suggest(&["a.txt"]), "New Folder");
    }

    #[test]
    fn names_are_compared_by_characters_not_bytes() {
        assert_eq!(
            suggest(&[
                "caf\u{e9} \u{fc}n\u{ef}_1.txt",
                "caf\u{e9} \u{fc}n\u{ef}_2.txt"
            ]),
            "caf\u{e9} \u{fc}n\u{ef}"
        );
        assert_eq!(
            suggest(&["\u{e9}t\u{e9}1.txt", "\u{e9}t\u{e8}2.txt"]),
            "New Folder"
        );
    }

    fn touch(dir: &Path, names: &[&str]) -> Vec<PathBuf> {
        names
            .iter()
            .map(|n| {
                fs::write(dir.join(n), n).unwrap();
                dir.join(n)
            })
            .collect()
    }

    fn listed(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn items_move_into_the_new_folder() {
        let t = tempfile::tempdir().unwrap();
        let sources = touch(
            t.path(),
            &["IMG_2024_01.jpg", "IMG_2024_02.jpg", "other.txt"],
        );
        let grouped = group_into_folder(t.path(), &sources[..2]).unwrap();
        assert_eq!(grouped.folder, t.path().join("IMG_2024"));
        assert_eq!(
            listed(&grouped.folder),
            ["IMG_2024_01.jpg", "IMG_2024_02.jpg"]
        );
        assert_eq!(listed(t.path()), ["IMG_2024", "other.txt"]);
        assert_eq!(grouped.changes.len(), 3);
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir(t.path().join("New Folder")).unwrap();
        fs::create_dir(t.path().join("New Folder (2)")).unwrap();
        let sources = touch(t.path(), &["alpha.txt", "beta.txt"]);
        let grouped = group_into_folder(t.path(), &sources).unwrap();
        assert_eq!(grouped.folder, t.path().join("New Folder (3)"));
    }

    #[test]
    fn folders_can_be_grouped_too() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir(t.path().join("one")).unwrap();
        fs::write(t.path().join("one").join("x.txt"), "x").unwrap();
        let sources = vec![t.path().join("one")];
        let grouped = group_into_folder(t.path(), &sources).unwrap();
        assert_eq!(grouped.folder, t.path().join("one (2)"));
        assert!(grouped.folder.join("one").join("x.txt").is_file());
    }

    #[test]
    fn two_items_with_one_name_are_refused() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir(t.path().join("sub")).unwrap();
        let sources = vec![
            t.path().join("same.txt"),
            t.path().join("sub").join("same.txt"),
        ];
        let err = group_into_folder(t.path(), &sources).err().unwrap();
        assert_eq!(err, "Two items are both named \u{201c}same.txt\u{201d}.");
        assert_eq!(listed(t.path()), ["sub"]);
    }

    #[test]
    fn a_failed_move_puts_everything_back() {
        let t = tempfile::tempdir().unwrap();
        let mut sources = touch(t.path(), &["alpha.txt", "beta.txt"]);
        sources.push(t.path().join("missing.txt"));
        let err = group_into_folder(t.path(), &sources).err().unwrap();
        assert!(err.starts_with("Could not move \u{201c}missing.txt\u{201d}: "));
        assert_eq!(listed(t.path()), ["alpha.txt", "beta.txt"]);
    }

    #[test]
    fn a_folder_that_cannot_be_made_is_reported() {
        let t = tempfile::tempdir().unwrap();
        let sources = touch(t.path(), &["alpha.txt"]);
        let err = group_into_folder(&t.path().join("gone"), &sources)
            .err()
            .unwrap();
        assert!(!err.is_empty());
        assert_eq!(listed(t.path()), ["alpha.txt"]);
    }

    #[test]
    fn one_undo_puts_the_items_back_and_redo_groups_them_again() {
        let t = tempfile::tempdir().unwrap();
        let sources = touch(t.path(), &["alpha.txt", "beta.txt", "keep.txt"]);
        let grouped = group_into_folder(t.path(), &sources[..2]).unwrap();
        let mut journal = Journal::default();
        journal.record("Group", grouped.changes);
        journal.undo().unwrap();
        assert_eq!(listed(t.path()), ["alpha.txt", "beta.txt", "keep.txt"]);
        journal.redo().unwrap();
        assert_eq!(listed(t.path()), ["New Folder", "keep.txt"]);
        journal.undo().unwrap();
        assert_eq!(listed(t.path()), ["alpha.txt", "beta.txt", "keep.txt"]);
    }

    #[test]
    fn undoing_an_inner_grouping_keeps_the_outer_undo_valid() {
        let t = tempfile::tempdir().unwrap();
        let sources = touch(t.path(), &["alpha.txt", "beta.txt"]);
        let outer = group_into_folder(t.path(), &sources).unwrap();
        let mut journal = Journal::default();
        journal.record("outer", outer.changes);
        let inner_sources = vec![
            outer.folder.join("alpha.txt"),
            outer.folder.join("beta.txt"),
        ];
        let inner = group_into_folder(&outer.folder, &inner_sources).unwrap();
        journal.record("inner", inner.changes);
        journal.undo().unwrap();
        journal.undo().unwrap();
        assert_eq!(listed(t.path()), ["alpha.txt", "beta.txt"]);
    }

    #[test]
    fn an_added_entry_still_blocks_undoing_the_folder() {
        let t = tempfile::tempdir().unwrap();
        let sources = touch(t.path(), &["alpha.txt", "beta.txt"]);
        let grouped = group_into_folder(t.path(), &sources).unwrap();
        let mut journal = Journal::default();
        journal.record("outer", grouped.changes);
        fs::write(grouped.folder.join("extra.txt"), "x").unwrap();
        assert!(journal.undo().is_err());
    }

    #[test]
    fn rollback_reports_items_that_stayed_in_the_folder() {
        let t = tempfile::tempdir().unwrap();
        let folder = t.path().join("G");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("a.txt"), "a").unwrap();
        let from = t.path().join("no").join("a.txt");
        let moved = vec![(&from, folder.join("a.txt"))];
        let note = undo_moves(&moved, &folder);
        assert!(note.contains("stayed in the new folder"));
        assert!(note.contains("a.txt"));
        assert!(folder.is_dir());
    }

    #[test]
    fn rollback_reports_a_folder_that_could_not_be_removed() {
        let t = tempfile::tempdir().unwrap();
        let folder = t.path().join("G");
        let note = undo_moves(&[], &folder);
        assert!(note.contains("could not be removed"));
        assert!(note.contains("\u{201c}G\u{201d}"));
    }

    #[test]
    fn a_clean_rollback_says_nothing() {
        let t = tempfile::tempdir().unwrap();
        let folder = t.path().join("G");
        fs::create_dir(&folder).unwrap();
        assert_eq!(undo_moves(&[], &folder), "");
        assert!(!folder.exists());
    }

    #[test]
    fn items_whose_names_differ_only_in_case_never_replace_each_other() {
        let t = tempfile::tempdir().unwrap();
        let (a, b) = (t.path().join("one/a.txt"), t.path().join("two/A.TXT"));
        fs::create_dir_all(a.parent().unwrap()).unwrap();
        fs::create_dir_all(b.parent().unwrap()).unwrap();
        fs::write(&a, "first").unwrap();
        fs::write(&b, "second").unwrap();
        match group_into_folder(t.path(), &[a.clone(), b.clone()]) {
            Ok(grouped) => {
                assert_eq!(fs::read_dir(&grouped.folder).unwrap().count(), 2);
            }
            Err(_) => {
                assert_eq!(fs::read_to_string(&a).unwrap(), "first");
                assert_eq!(fs::read_dir(t.path()).unwrap().count(), 2);
            }
        }
        let texts: Vec<String> = walkdir::WalkDir::new(t.path())
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_file())
            .map(|e| fs::read_to_string(e.path()).unwrap())
            .collect();
        assert!(texts.contains(&"first".to_string()), "{texts:?}");
        assert!(texts.contains(&"second".to_string()), "{texts:?}");
    }
}
