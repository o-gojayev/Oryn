#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileType {
    Folders,
    Images,
    Videos,
    Audio,
    Documents,
    Archives,
    Code,
}

impl FileType {
    pub const ALL: [FileType; 7] = [
        FileType::Folders,
        FileType::Images,
        FileType::Videos,
        FileType::Audio,
        FileType::Documents,
        FileType::Archives,
        FileType::Code,
    ];

    pub fn label(self) -> &'static str {
        match self {
            FileType::Folders => "Folders",
            FileType::Images => "Images",
            FileType::Videos => "Videos",
            FileType::Audio => "Audio",
            FileType::Documents => "Documents",
            FileType::Archives => "Archives",
            FileType::Code => "Code",
        }
    }
}

pub const EXTENSIONS: [(FileType, &[&str]); 6] = [
    (
        FileType::Images,
        &[
            "png", "jpg", "jpeg", "gif", "webp", "bmp", "tiff", "tif", "heic", "heif", "svg",
            "ico", "raw", "cr2", "nef", "arw", "dng",
        ],
    ),
    (
        FileType::Videos,
        &[
            "mp4", "mov", "mkv", "avi", "webm", "m4v", "wmv", "flv", "mpg", "mpeg",
        ],
    ),
    (
        FileType::Audio,
        &[
            "mp3", "wav", "flac", "aac", "m4a", "ogg", "opus", "wma", "aiff",
        ],
    ),
    (
        FileType::Documents,
        &[
            "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "txt",
            "md", "pages", "numbers", "key", "csv", "epub",
        ],
    ),
    (
        FileType::Archives,
        &[
            "zip", "rar", "7z", "tar", "gz", "tgz", "bz2", "xz", "zst", "dmg", "iso",
        ],
    ),
    (
        FileType::Code,
        &[
            "rs", "py", "js", "ts", "tsx", "jsx", "go", "java", "c", "h", "cpp", "hpp", "cs",
            "swift", "kt", "rb", "php", "sh", "json", "toml", "yaml", "yml", "html", "css", "sql",
            "lua",
        ],
    ),
];

pub fn type_of(name: &str, is_dir: bool) -> Option<FileType> {
    if is_dir {
        return Some(FileType::Folders);
    }
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    EXTENSIONS
        .iter()
        .find(|(_, list)| list.contains(&ext.as_str()))
        .map(|(kind, _)| *kind)
}

pub fn matches(set: &[FileType], name: &str, is_dir: bool) -> bool {
    set.is_empty() || type_of(name, is_dir).is_some_and(|t| set.contains(&t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_extension_belongs_to_exactly_one_type() {
        let mut seen = std::collections::HashSet::new();
        for (_, list) in EXTENSIONS {
            for ext in list {
                assert!(seen.insert(*ext), "{ext} is listed twice");
                assert_eq!(*ext, ext.to_ascii_lowercase());
            }
        }
    }

    #[test]
    fn each_type_has_a_label_and_the_table_covers_every_file_type() {
        let labels: Vec<&str> = FileType::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(
            labels,
            [
                "Folders",
                "Images",
                "Videos",
                "Audio",
                "Documents",
                "Archives",
                "Code"
            ]
        );
        for (kind, list) in EXTENSIONS {
            assert!(FileType::ALL.contains(&kind));
            assert_eq!(type_of(&format!("a.{}", list[0]), false), Some(kind));
        }
    }

    #[test]
    fn extensions_are_read_without_regard_to_case() {
        assert_eq!(type_of("Holiday.JPG", false), Some(FileType::Images));
        assert_eq!(type_of("clip.Mp4", false), Some(FileType::Videos));
        assert_eq!(type_of("a.b.tar.GZ", false), Some(FileType::Archives));
    }

    #[test]
    fn folders_are_folders_whatever_their_name() {
        assert_eq!(type_of("photos.png", true), Some(FileType::Folders));
        assert_eq!(type_of("photos", true), Some(FileType::Folders));
    }

    #[test]
    fn unknown_or_missing_extensions_have_no_type() {
        assert_eq!(type_of("data.xyz", false), None);
        assert_eq!(type_of("Makefile", false), None);
    }

    #[test]
    fn an_empty_set_matches_everything_and_a_set_matches_any_of_its_types() {
        assert!(matches(&[], "data.xyz", false));
        let set = [FileType::Images, FileType::Videos];
        assert!(matches(&set, "a.png", false));
        assert!(matches(&set, "b.mp4", false));
        assert!(!matches(&set, "c.mp3", false));
        assert!(!matches(&set, "data.xyz", false));
        assert!(!matches(&set, "dir", true));
        assert!(matches(&[FileType::Folders], "dir", true));
    }
}
