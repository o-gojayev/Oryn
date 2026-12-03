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
    fn every_listed_extension_reads_back_as_its_own_type() {
        for (kind, list) in EXTENSIONS {
            for ext in list {
                assert_eq!(type_of(&format!("a.{ext}"), false), Some(kind));
            }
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
}
