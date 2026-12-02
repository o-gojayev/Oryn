use std::path::Path;

use oryn_core::bookmarks::Bookmarks;
use oryn_core::saved_searches::{SavedSearch, SavedSearches};
use oryn_core::tools::tag_defs::TagDefs;

#[test]
fn bookmarks_and_tag_names_persist_in_the_data_folder() {
    let root = tempfile::tempdir().unwrap();
    std::env::set_var("ORYN_DATA_DIR", root.path());

    assert_eq!(Bookmarks::load(), Bookmarks::default());
    let mut marks = Bookmarks::default();
    marks
        .add("Work", Path::new("/work"), Some("plan.md"))
        .unwrap();
    marks.save();
    assert_eq!(
        Bookmarks::path().unwrap(),
        root.path().join("bookmarks.json")
    );
    assert_eq!(Bookmarks::load(), marks);

    let mut searches = SavedSearches::default();
    searches
        .add(
            "Notes",
            &SavedSearch {
                name_query: "notes".into(),
                ..SavedSearch::default()
            },
        )
        .unwrap();
    searches.save();
    assert_eq!(
        SavedSearches::path().unwrap(),
        root.path().join("saved_searches.json")
    );
    assert_eq!(SavedSearches::load(), searches);

    let mut defs = TagDefs::default();
    defs.add("Later", 0x64d2ff).unwrap();
    defs.save();
    assert_eq!(TagDefs::load(), defs);
    assert!(root.path().join("tag_defs.json").exists());

    let blocker = root.path().join("file.txt");
    std::fs::write(&blocker, "a file, not a folder").unwrap();
    std::env::set_var("ORYN_DATA_DIR", blocker.join("inside"));
    assert!(Bookmarks::path().is_none());
    marks.save();
    searches.save();
    defs.save();
    assert_eq!(Bookmarks::load(), Bookmarks::default());
    assert_eq!(SavedSearches::load(), SavedSearches::default());
    assert_eq!(TagDefs::load(), TagDefs::default());
    assert_eq!(
        std::fs::read_to_string(&blocker).unwrap(),
        "a file, not a folder"
    );
}
