use std::fs;
use std::path::Path;

use serde::de::DeserializeOwned;
use serde::Serialize;

pub fn load<T: DeserializeOwned>(path: &Path, accept: impl FnOnce(&T) -> bool) -> Option<T> {
    let bytes = fs::read(path).ok()?;
    let value = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|text| serde_json::from_str::<T>(text).ok())
        .filter(accept);
    if value.is_none() {
        let _ = fs::rename(path, path.with_extension("json.bad"));
    }
    value
}

pub fn save<T: Serialize + ?Sized>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_string_pretty(value).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text)?;
    fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    struct Sample {
        n: u32,
    }

    #[test]
    fn a_missing_file_gives_none_and_no_bad_file() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("sample.json");
        assert_eq!(load::<Sample>(&file, |_| true), None);
        assert!(!tmp.path().join("sample.json.bad").exists());
    }

    #[test]
    fn a_good_file_gives_its_value_and_no_bad_file() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("sample.json");
        fs::write(&file, r#"{"n": 7}"#).unwrap();
        assert_eq!(load::<Sample>(&file, |_| true), Some(Sample { n: 7 }));
        assert!(file.exists());
        assert!(!tmp.path().join("sample.json.bad").exists());
    }

    #[test]
    fn bad_json_is_moved_to_bad_with_its_old_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("sample.json");
        let bad = tmp.path().join("sample.json.bad");
        fs::write(&file, "{ not json").unwrap();
        assert_eq!(load::<Sample>(&file, |_| true), None);
        assert!(!file.exists());
        assert_eq!(fs::read_to_string(&bad).unwrap(), "{ not json");
    }

    #[test]
    fn non_utf8_bytes_are_moved_to_bad_with_their_old_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("sample.json");
        let bad = tmp.path().join("sample.json.bad");
        let old = [0xff, 0xfe, b'{', b'"', b'n', b'"', b':', b'1', b'}'];
        fs::write(&file, old).unwrap();
        assert_eq!(load::<Sample>(&file, |_| true), None);
        assert!(!file.exists());
        assert_eq!(fs::read(&bad).unwrap(), old);
    }

    #[test]
    fn a_value_the_check_rejects_is_moved_to_bad() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("sample.json");
        let bad = tmp.path().join("sample.json.bad");
        fs::write(&file, r#"{"n": 0}"#).unwrap();
        assert_eq!(load::<Sample>(&file, |s| s.n > 0), None);
        assert!(!file.exists());
        assert_eq!(fs::read_to_string(&bad).unwrap(), r#"{"n": 0}"#);
    }

    #[test]
    fn a_directory_in_place_of_the_file_gives_none_and_is_left_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("sample.json");
        fs::create_dir(&file).unwrap();
        assert_eq!(load::<Sample>(&file, |_| true), None);
        assert!(file.is_dir());
        assert!(!tmp.path().join("sample.json.bad").exists());
    }

    #[test]
    fn save_creates_the_folder_and_writes_pretty_json_without_a_tmp_file() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("deep").join("sample.json");
        save(&file, &Sample { n: 3 }).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "{\n  \"n\": 3\n}");
        assert!(!tmp.path().join("deep").join("sample.json.tmp").exists());
        assert_eq!(load::<Sample>(&file, |_| true), Some(Sample { n: 3 }));
    }

    #[test]
    fn save_accepts_an_unsized_value_such_as_a_slice() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("list.json");
        let items = vec![Sample { n: 1 }, Sample { n: 2 }];
        save(&file, items.as_slice()).unwrap();
        assert_eq!(
            load::<Vec<Sample>>(&file, |_| true),
            Some(vec![Sample { n: 1 }, Sample { n: 2 }])
        );
    }

    #[test]
    fn save_replaces_an_existing_file() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("sample.json");
        save(&file, &Sample { n: 1 }).unwrap();
        save(&file, &Sample { n: 2 }).unwrap();
        assert_eq!(load::<Sample>(&file, |_| true), Some(Sample { n: 2 }));
    }

    #[test]
    fn save_keeps_a_map_as_an_object() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("map.json");
        let mut map = BTreeMap::new();
        map.insert("a".to_string(), vec![1]);
        save(&file, &map).unwrap();
        assert_eq!(
            load::<BTreeMap<String, Vec<u8>>>(&file, |_| true),
            Some(map)
        );
    }

    #[test]
    fn save_reports_an_error_when_the_path_is_a_directory() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(save(tmp.path(), &Sample { n: 1 }).is_err());
    }

    #[test]
    fn save_reports_an_error_for_a_path_with_no_parent() {
        assert!(save(Path::new("/"), &Sample { n: 1 }).is_err());
    }
}
