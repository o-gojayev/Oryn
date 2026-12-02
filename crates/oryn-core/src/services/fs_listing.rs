use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

use crate::cloud::{self, CloudState};
use crate::folder_sizes::NO_STAMP;
use crate::links::LinkState;
use crate::services::ServiceResult;

#[derive(Debug, Clone)]
pub struct ListItem {
    pub name: String,
    pub is_dir: bool,
    pub size: Option<u64>,
    pub mtime: String,
    pub stamp: i128,
    pub cloud: CloudState,
    pub link: LinkState,
    pub hidden: bool,
}

pub fn list_dir(path: &Path) -> ServiceResult<Vec<ListItem>> {
    let path_buf;
    let effective_path = {
        let path_str = path.to_string_lossy();
        if path_str.len() == 2
            && path_str
                .chars()
                .next()
                .map(|c| c.is_ascii_alphabetic())
                .unwrap_or(false)
            && path_str.ends_with(':')
        {
            path_buf = std::path::PathBuf::from(format!("{}\\", path_str));
            &path_buf
        } else {
            path
        }
    };

    let entries = fs::read_dir(effective_path)?;
    let mut dirs: Vec<ListItem> = Vec::new();
    let mut files: Vec<ListItem> = Vec::new();

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name == "." {
            continue;
        }

        let is_symlink = entry.file_type().map(|t| t.is_symlink()).unwrap_or(false);
        let link_meta = entry.metadata().ok();
        let target_meta = if is_symlink {
            fs::metadata(entry.path()).ok()
        } else {
            None
        };
        let effective_meta = target_meta.as_ref().or(link_meta.as_ref());
        let mtime = effective_meta.map(filetime_to_iso).unwrap_or_default();

        let is_dir = target_meta
            .as_ref()
            .map(|m| m.is_dir())
            .or_else(|| link_meta.as_ref().map(|m| m.is_dir()))
            .unwrap_or(false);
        let own_meta = is_dir.then(|| fs::metadata(entry.path()).ok()).flatten();
        let stamp = own_meta
            .as_ref()
            .or(effective_meta)
            .map_or(NO_STAMP, modified_nanos);
        let size = if is_dir {
            None
        } else {
            effective_meta.map(|m| m.len())
        };

        let link = match (is_symlink, target_meta.is_some()) {
            (false, _) => LinkState::None,
            (true, true) => LinkState::Ok,
            (true, false) => LinkState::Broken,
        };

        let hidden = crate::hidden::is_hidden(&name, link_meta.as_ref());

        let cloud = match (&link_meta, is_dir) {
            (Some(m), false) => cloud::state_of(&entry.path(), m),
            _ => CloudState::Local,
        };

        if is_dir {
            dirs.push(ListItem {
                name,
                is_dir: true,
                size,
                mtime,
                stamp,
                cloud,
                link,
                hidden,
            });
        } else {
            files.push(ListItem {
                name,
                is_dir: false,
                size,
                mtime,
                stamp,
                cloud,
                link,
                hidden,
            });
        }
    }

    dirs.sort_by_cached_key(|item| item.name.to_lowercase());
    files.sort_by_cached_key(|item| item.name.to_lowercase());

    dirs.extend(files);
    Ok(dirs)
}

pub fn list_flat_branch(root: &Path, max_items: usize) -> ServiceResult<Vec<ListItem>> {
    let mut files: Vec<ListItem> = Vec::new();

    for entry in walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        if entry.file_type().is_file() {
            let path = entry.path();
            let rel = path.strip_prefix(root).unwrap_or(path);
            let name = rel.to_string_lossy().replace('\\', "/");

            let meta = entry.metadata().ok();
            let mtime = meta.as_ref().map(filetime_to_iso).unwrap_or_default();
            let size = meta.as_ref().map(|m| m.len());
            let stamp = meta.as_ref().map_or(NO_STAMP, modified_nanos);
            let cloud = meta
                .as_ref()
                .map(|m| cloud::state_of(path, m))
                .unwrap_or_default();

            files.push(ListItem {
                hidden: crate::hidden::is_hidden(&name, meta.as_ref()),
                name,
                is_dir: false,
                size,
                mtime,
                stamp,
                cloud,
                link: LinkState::None,
            });

            if files.len() >= max_items {
                break;
            }
        }
    }

    files.sort_by_cached_key(|item| item.name.to_lowercase());
    Ok(files)
}

pub fn modified_nanos(st: &fs::Metadata) -> i128 {
    st.modified()
        .map_or(NO_STAMP, |t| match t.duration_since(UNIX_EPOCH) {
            Ok(after) => after.as_nanos() as i128,
            Err(before) => -(before.duration().as_nanos() as i128),
        })
}

pub(crate) fn filetime_to_iso(st: &fs::Metadata) -> String {
    let t = st.modified().unwrap_or(UNIX_EPOCH);
    let secs = t.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
    chrono::DateTime::from_timestamp(secs, 0)
        .map(|d| d.to_rfc3339())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::list_dir;
    use std::fs;

    fn set_mtime(dir: &std::path::Path, when: std::time::SystemTime) {
        #[cfg(windows)]
        let handle = {
            use std::os::windows::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .write(true)
                .custom_flags(0x0200_0000)
                .open(dir)
                .unwrap()
        };
        #[cfg(not(windows))]
        let handle = fs::File::open(dir).unwrap();
        handle.set_modified(when).unwrap();
    }

    #[test]
    fn the_stamp_is_the_modified_time_read_back_from_the_file_system() {
        use std::time::{Duration, SystemTime};
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("d");
        fs::create_dir(&dir).unwrap();
        set_mtime(
            &dir,
            SystemTime::UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_789),
        );

        let items = list_dir(tmp.path()).unwrap();
        let read_back = super::modified_nanos(&fs::metadata(&dir).unwrap());
        assert_eq!(items[0].stamp, read_back);
        assert_eq!(items[0].stamp / 1_000_000_000, 1_700_000_000);
    }

    #[test]
    fn times_before_1970_keep_their_own_stamps() {
        use std::time::{Duration, SystemTime};
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("d");
        fs::create_dir(&dir).unwrap();
        let stamp_at = |secs: u64| {
            set_mtime(&dir, SystemTime::UNIX_EPOCH - Duration::from_secs(secs));
            list_dir(tmp.path()).unwrap()[0].stamp
        };
        let (first, second) = (stamp_at(5), stamp_at(9));
        assert_eq!((first, second), (-5_000_000_000, -9_000_000_000));
        assert_ne!(first, crate::folder_sizes::NO_STAMP);
    }

    #[test]
    fn dirs_first_then_files_sorted_case_insensitive() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir(root.join("Zeta")).unwrap();
        fs::create_dir(root.join("alpha")).unwrap();
        fs::write(root.join("b.txt"), b"bb").unwrap();
        fs::write(root.join("A.txt"), b"a").unwrap();

        let items = list_dir(root).unwrap();
        let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, vec!["alpha", "Zeta", "A.txt", "b.txt"]);

        assert!(items[0].is_dir && items[1].is_dir);
        assert!(!items[2].is_dir && !items[3].is_dir);
        assert_eq!(items[2].size, Some(1));
        assert_eq!(items[3].size, Some(2));
        assert_eq!(items[0].size, None, "dirs report no size");
    }

    #[test]
    fn listing_carries_the_cloud_state_of_files_only() {
        use crate::cloud::{simulate, CloudState};
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir(root.join("folder")).unwrap();
        fs::write(root.join("cloud.bin"), b"c").unwrap();
        fs::write(root.join("plain.bin"), b"p").unwrap();
        simulate(&root.join("cloud.bin"), Some(CloudState::Placeholder));
        simulate(&root.join("folder"), Some(CloudState::Placeholder));

        let states = |items: Vec<super::ListItem>| {
            items
                .into_iter()
                .map(|i| (i.name, i.cloud))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            states(list_dir(root).unwrap()),
            vec![
                ("folder".to_string(), CloudState::Local),
                ("cloud.bin".to_string(), CloudState::Placeholder),
                ("plain.bin".to_string(), CloudState::Local),
            ]
        );
        assert_eq!(
            states(super::list_flat_branch(root, 10).unwrap()),
            vec![
                ("cloud.bin".to_string(), CloudState::Placeholder),
                ("plain.bin".to_string(), CloudState::Local),
            ]
        );
        simulate(&root.join("cloud.bin"), None);
        simulate(&root.join("folder"), None);
    }

    #[test]
    fn listing_marks_working_and_broken_links() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let (file, gone) = (root.join("f.txt"), root.join("gone.txt"));
        fs::write(&file, b"x").unwrap();
        fs::write(&gone, b"x").unwrap();
        fs::create_dir(root.join("d")).unwrap();
        let good = crate::links::make_link(&file, &root.join("good"));
        let true = good.is_ok() else { return };
        crate::links::make_link(&gone, &root.join("bad")).unwrap();
        crate::links::make_link(&root.join("d"), &root.join("dir link")).unwrap();
        fs::remove_file(&gone).unwrap();

        let states: Vec<_> = list_dir(root)
            .unwrap()
            .into_iter()
            .map(|i| (i.name, i.is_dir, i.link))
            .collect();
        use crate::links::LinkState::{Broken, None, Ok};
        assert_eq!(
            states,
            vec![
                ("d".to_string(), true, None),
                ("dir link".to_string(), true, Ok),
                ("bad".to_string(), false, Broken),
                ("f.txt".to_string(), false, None),
                ("good".to_string(), false, Ok),
            ]
        );
    }

    #[test]
    fn missing_dir_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let gone = tmp.path().join("nope");
        assert!(list_dir(&gone).is_err());
    }

    #[test]
    fn directory_symlinks_are_listed_as_directories() {
        let tmp = tempfile::tempdir().unwrap();
        let target_dir = tmp.path().join("real_folder");
        fs::create_dir(&target_dir).unwrap();
        fs::write(target_dir.join("inner.txt"), b"hi").unwrap();

        let link = tmp.path().join("link_folder");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target_dir, &link).unwrap();
        #[cfg(windows)]
        let _ = std::os::windows::fs::symlink_dir(&target_dir, &link);

        let items = list_dir(tmp.path()).unwrap();
        let link_item = items.iter().find(|i| i.name == "link_folder");
        if let Some(item) = link_item {
            assert!(
                item.is_dir,
                "Symlink to a directory must be listed as is_dir: true"
            );
        }
    }

    #[test]
    fn test_sort_by_cached_key_speed() {
        let mut sample: Vec<String> = (0..10_000)
            .map(|i| {
                if i % 2 == 0 {
                    format!("Item_{:05}.TXT", i)
                } else {
                    format!("item_{:05}.txt", i)
                }
            })
            .collect();

        let start = std::time::Instant::now();
        sample.sort_by_cached_key(|item| item.to_lowercase());
        let duration = start.elapsed();
        println!(
            "Sorted 10,000 items with sort_by_cached_key in {:?}",
            duration
        );
        assert!(
            duration.as_millis() < 200,
            "Sorting 10k items must be fast (< 200ms)"
        );
        assert_eq!(sample.len(), 10_000);
    }
}
