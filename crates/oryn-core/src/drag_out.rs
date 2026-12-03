use std::path::PathBuf;

#[cfg(windows)]
mod shell;

pub type Launcher = fn(&[PathBuf]) -> Outcome;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Refused,
    Cancelled,
    Dropped,
}

#[cfg(any(windows, test))]
fn from_drop_effect(effect: u32) -> Outcome {
    if effect == 0 {
        Outcome::Cancelled
    } else {
        Outcome::Dropped
    }
}

pub fn offerable(paths: &[PathBuf]) -> Vec<PathBuf> {
    paths
        .iter()
        .filter(|p| !crate::vfs::is_virtual(p))
        .cloned()
        .collect()
}

#[cfg(windows)]
pub fn launcher() -> Option<Launcher> {
    Some(shell::start)
}

#[cfg(not(windows))]
pub fn launcher() -> Option<Launcher> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_files_and_folders_are_offered_in_the_given_order() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.txt");
        let folder = tmp.path().join("docs");
        std::fs::write(&file, "x").unwrap();
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(offerable(&[folder.clone(), file.clone()]), [folder, file]);
    }

    #[test]
    fn files_inside_an_archive_are_not_offered() {
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("pack.zip");
        std::fs::write(&zip, "x").unwrap();
        let inside = zip.join("inner.txt");
        assert_eq!(offerable(&[inside.clone(), zip.clone()]), [zip]);
        assert!(offerable(&[inside]).is_empty());
    }

    #[test]
    fn files_on_a_server_are_not_offered() {
        let remote = crate::services::remote::mount::remote_path("abc", "/docs/a.txt");
        assert!(offerable(&[remote]).is_empty());
    }

    #[test]
    fn nothing_selected_offers_nothing() {
        assert!(offerable(&[]).is_empty());
    }

    #[test]
    fn a_drag_that_ended_with_no_effect_was_cancelled() {
        assert_eq!(from_drop_effect(0), Outcome::Cancelled);
    }

    #[test]
    fn a_drag_that_ended_with_an_effect_was_dropped() {
        assert_eq!(from_drop_effect(1), Outcome::Dropped);
        assert_eq!(from_drop_effect(3), Outcome::Dropped);
    }

    #[test]
    fn only_windows_has_a_system_drag_loop_of_its_own() {
        assert_eq!(launcher().is_some(), cfg!(windows));
    }
}
