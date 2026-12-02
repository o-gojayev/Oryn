use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CloudState {
    #[default]
    Local,
    Placeholder,
    Synced,
}

const WIN_OFFLINE: u32 = 0x0000_1000;
const WIN_RECALL_ON_OPEN: u32 = 0x0004_0000;
const WIN_PINNED: u32 = 0x0008_0000;
const WIN_UNPINNED: u32 = 0x0010_0000;
const WIN_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
const MAC_DATALESS: u32 = 0x4000_0000;

static SIMULATED: Mutex<Vec<(PathBuf, CloudState)>> = Mutex::new(Vec::new());

pub fn windows_state(attributes: u32) -> CloudState {
    if attributes & (WIN_RECALL_ON_DATA_ACCESS | WIN_RECALL_ON_OPEN | WIN_OFFLINE) != 0 {
        CloudState::Placeholder
    } else if attributes & (WIN_PINNED | WIN_UNPINNED) != 0 {
        CloudState::Synced
    } else {
        CloudState::Local
    }
}

pub fn mac_state(flags: u32, in_cloud_root: bool) -> CloudState {
    if flags & MAC_DATALESS != 0 {
        CloudState::Placeholder
    } else if in_cloud_root {
        CloudState::Synced
    } else {
        CloudState::Local
    }
}

#[cfg(target_os = "macos")]
pub fn from_bits(bits: u32, in_cloud_root: bool) -> CloudState {
    mac_state(bits, in_cloud_root)
}

#[cfg(not(target_os = "macos"))]
pub fn from_bits(bits: u32, _in_cloud_root: bool) -> CloudState {
    windows_state(bits)
}

pub fn under_cloud_root(path: &Path, home: &Path) -> bool {
    let library = home.join("Library");
    path.starts_with(library.join("Mobile Documents"))
        || path.starts_with(library.join("CloudStorage"))
}

pub fn simulate(path: &Path, state: Option<CloudState>) {
    let mut marked = SIMULATED.lock().unwrap_or_else(|e| e.into_inner());
    marked.retain(|(p, _)| p != path);
    if let Some(state) = state {
        marked.push((path.to_path_buf(), state));
    }
}

fn simulated(path: &Path) -> Option<CloudState> {
    let marked = SIMULATED.lock().unwrap_or_else(|e| e.into_inner());
    marked.iter().find(|(p, _)| p == path).map(|(_, s)| *s)
}

#[cfg(windows)]
fn read(_path: &Path, meta: &Metadata) -> CloudState {
    use std::os::windows::fs::MetadataExt;
    from_bits(meta.file_attributes(), false)
}

#[cfg(target_os = "macos")]
fn read(path: &Path, meta: &Metadata) -> CloudState {
    use std::os::macos::fs::MetadataExt;
    let in_root = dirs::home_dir().is_some_and(|home| under_cloud_root(path, &home));
    from_bits(meta.st_flags(), in_root)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn read(_path: &Path, _meta: &Metadata) -> CloudState {
    CloudState::Local
}

pub fn state_of(path: &Path, meta: &Metadata) -> CloudState {
    simulated(path).unwrap_or_else(|| read(path, meta))
}

pub fn listing_state(path: &Path) -> CloudState {
    match path.symlink_metadata() {
        Ok(meta) => state_of(path, &meta),
        Err(_) => simulated(path).unwrap_or_default(),
    }
}

pub fn download_bytes(paths: &[PathBuf]) -> u64 {
    paths
        .iter()
        .filter_map(|p| {
            let meta = p.symlink_metadata().ok()?;
            (meta.is_file() && state_of(p, &meta) == CloudState::Placeholder).then_some(meta.len())
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn windows_recall_and_offline_bits_mark_a_placeholder() {
        for bits in [WIN_RECALL_ON_DATA_ACCESS, WIN_RECALL_ON_OPEN, WIN_OFFLINE] {
            assert_eq!(windows_state(bits), CloudState::Placeholder);
            assert_eq!(windows_state(bits | WIN_PINNED), CloudState::Placeholder);
        }
    }

    #[test]
    fn windows_pin_bits_without_recall_mark_a_synced_file() {
        assert_eq!(windows_state(WIN_PINNED), CloudState::Synced);
        assert_eq!(windows_state(WIN_UNPINNED), CloudState::Synced);
        assert_eq!(windows_state(0x20), CloudState::Local);
        assert_eq!(windows_state(0), CloudState::Local);
    }

    #[test]
    fn mac_dataless_flag_marks_a_placeholder_even_outside_the_cloud_root() {
        assert_eq!(mac_state(MAC_DATALESS, false), CloudState::Placeholder);
        assert_eq!(mac_state(MAC_DATALESS, true), CloudState::Placeholder);
    }

    #[test]
    fn mac_cloud_root_without_the_flag_is_synced() {
        assert_eq!(mac_state(0, true), CloudState::Synced);
        assert_eq!(mac_state(0, false), CloudState::Local);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn from_bits_uses_the_mac_flags_and_cloud_root() {
        assert_eq!(from_bits(MAC_DATALESS, false), CloudState::Placeholder);
        assert_eq!(from_bits(0, true), CloudState::Synced);
        assert_eq!(from_bits(0, false), CloudState::Local);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn from_bits_uses_the_windows_attributes_and_ignores_the_cloud_root() {
        assert_eq!(from_bits(WIN_OFFLINE, false), CloudState::Placeholder);
        assert_eq!(from_bits(WIN_PINNED, true), CloudState::Synced);
        assert_eq!(from_bits(0, true), CloudState::Local);
        assert_eq!(from_bits(0, false), CloudState::Local);
    }

    #[test]
    fn cloud_roots_are_the_icloud_and_file_provider_folders() {
        let home = Path::new("/Users/me");
        assert!(under_cloud_root(
            Path::new("/Users/me/Library/Mobile Documents/com~apple~CloudDocs/a.txt"),
            home
        ));
        assert!(under_cloud_root(
            Path::new("/Users/me/Library/CloudStorage/Dropbox/a.txt"),
            home
        ));
        assert!(!under_cloud_root(
            Path::new("/Users/me/Documents/a.txt"),
            home
        ));
        assert!(!under_cloud_root(
            Path::new("/Users/me/Library/Caches/a.txt"),
            home
        ));
    }

    #[test]
    fn a_plain_file_is_local_and_a_missing_file_too() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.txt");
        fs::write(&file, b"x").unwrap();
        assert_eq!(listing_state(&file), CloudState::Local);
        assert_eq!(listing_state(&tmp.path().join("gone")), CloudState::Local);
    }

    #[test]
    fn simulation_overrides_replaces_and_clears() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.txt");
        fs::write(&file, b"x").unwrap();
        let meta = file.symlink_metadata().unwrap();

        simulate(&file, Some(CloudState::Placeholder));
        assert_eq!(state_of(&file, &meta), CloudState::Placeholder);
        assert_eq!(listing_state(&file), CloudState::Placeholder);

        simulate(&file, Some(CloudState::Synced));
        assert_eq!(listing_state(&file), CloudState::Synced);

        simulate(&file, None);
        assert_eq!(listing_state(&file), CloudState::Local);
    }

    #[test]
    fn a_simulated_path_that_is_missing_still_reports_its_state() {
        let tmp = tempfile::tempdir().unwrap();
        let ghost = tmp.path().join("ghost");
        simulate(&ghost, Some(CloudState::Placeholder));
        assert_eq!(listing_state(&ghost), CloudState::Placeholder);
        simulate(&ghost, None);
    }

    #[test]
    fn download_bytes_counts_only_placeholder_files() {
        let tmp = tempfile::tempdir().unwrap();
        let cloud = tmp.path().join("cloud.bin");
        let kept = tmp.path().join("kept.bin");
        let plain = tmp.path().join("plain.bin");
        fs::write(&cloud, vec![0u8; 100]).unwrap();
        fs::write(&kept, vec![0u8; 40]).unwrap();
        fs::write(&plain, vec![0u8; 7]).unwrap();
        fs::create_dir(tmp.path().join("dir")).unwrap();
        simulate(&cloud, Some(CloudState::Placeholder));
        simulate(&kept, Some(CloudState::Synced));
        let all = [
            cloud.clone(),
            kept.clone(),
            plain,
            tmp.path().join("dir"),
            tmp.path().join("gone"),
        ];
        assert_eq!(download_bytes(&all), 100);
        simulate(&cloud, None);
        simulate(&kept, None);
        assert_eq!(download_bytes(&all), 0);
    }
}
