use std::path::Path;

use oryn_core::ui::edit_text::save_text;

#[test]
fn save_text_writes_in_place_and_says_why_it_cannot() {
    let original_dir = std::env::current_dir().unwrap();
    let root = tempfile::tempdir().unwrap();
    std::env::set_current_dir(root.path()).unwrap();

    save_text(Path::new("fresh.txt"), "made from a bare name").unwrap();
    assert_eq!(
        std::fs::read_to_string(root.path().join("fresh.txt")).unwrap(),
        "made from a bare name"
    );

    let folder = root.path().join("folder");
    std::fs::create_dir(&folder).unwrap();
    let err = save_text(&folder, "cannot replace a folder").unwrap_err();
    assert_eq!(err, "Could not save folder. The file was not changed.");
    assert!(folder.is_dir());
    let leftovers: Vec<String> = std::fs::read_dir(root.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".oryn-save"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");

    let err = save_text(Path::new("/"), "no name").unwrap_err();
    assert_eq!(err, "Could not save: the file has no name.");

    std::env::set_current_dir(original_dir).unwrap();
}
