mod compound;
mod odf;
mod ods;
mod ooxml;
mod ppt;
mod rtf;
mod sheets;
mod word;
pub mod xml;

use std::path::Path;
use std::sync::LazyLock;

use crate::services::ServiceResult;

pub use odf::OdfReader;
pub use ods::OdsReader;
pub use ooxml::OoxmlReader;
pub use ppt::PowerPointReader;
pub use rtf::RtfReader;
pub use sheets::SpreadsheetReader;
pub use word::WordReader;

pub(crate) const MAX_PARAGRAPHS: usize = 4000;

#[derive(Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfficeSheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    pub truncated: bool,
}

#[derive(Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfficeDoc {
    pub kind: String,
    pub paragraphs: Vec<String>,
    pub sheets: Vec<OfficeSheet>,
    pub truncated: bool,
}

impl OfficeDoc {
    pub fn text(kind: &str, paragraphs: Vec<String>) -> Self {
        let truncated = paragraphs.len() >= MAX_PARAGRAPHS;
        Self {
            kind: kind.into(),
            paragraphs,
            sheets: Vec::new(),
            truncated,
        }
    }
}

pub trait OfficeReader: Send + Sync {
    fn extensions(&self) -> &'static [&'static str];

    fn read(&self, path: &Path) -> ServiceResult<OfficeDoc>;

    fn accepts(&self, ext: &str) -> bool {
        self.extensions().contains(&ext)
    }
}

pub struct OfficeReaders {
    readers: Vec<Box<dyn OfficeReader>>,
}

impl OfficeReaders {
    pub fn new(readers: Vec<Box<dyn OfficeReader>>) -> Self {
        Self { readers }
    }

    pub fn standard() -> &'static OfficeReaders {
        static STANDARD: LazyLock<OfficeReaders> = LazyLock::new(OfficeReaders::default);
        &STANDARD
    }

    pub fn reader_for(&self, ext: &str) -> Option<&dyn OfficeReader> {
        self.readers
            .iter()
            .find(|r| r.accepts(ext))
            .map(|r| r.as_ref())
    }
}

impl Default for OfficeReaders {
    fn default() -> Self {
        Self::new(vec![
            Box::new(OoxmlReader),
            Box::new(OdfReader),
            Box::new(OdsReader),
            Box::new(SpreadsheetReader),
            Box::new(WordReader),
            Box::new(PowerPointReader),
            Box::new(RtfReader),
        ])
    }
}

impl OfficeReader for OfficeReaders {
    fn extensions(&self) -> &'static [&'static str] {
        &[]
    }

    fn accepts(&self, ext: &str) -> bool {
        self.reader_for(ext).is_some()
    }

    fn read(&self, path: &Path) -> ServiceResult<OfficeDoc> {
        let ext = extension_of(path);
        match self.reader_for(&ext) {
            Some(reader) => reader.read(path),
            None => anyhow::bail!("no Office reader for .{ext}"),
        }
    }
}

pub fn is_office(ext: &str) -> bool {
    OfficeReaders::standard().accepts(ext)
}

pub fn read_office(path: impl AsRef<Path>) -> ServiceResult<OfficeDoc> {
    OfficeReaders::standard().read(path.as_ref())
}

pub fn extension_of(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub(crate) fn slide_number(name: &str) -> u32 {
    name.chars()
        .rev()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<String>()
        .parse()
        .unwrap_or(0)
}

pub(crate) fn slide_heading(number: usize) -> String {
    format!("--- Slide {number} ---")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed(&'static str);

    impl OfficeReader for Fixed {
        fn extensions(&self) -> &'static [&'static str] {
            &["abc"]
        }

        fn read(&self, _: &Path) -> ServiceResult<OfficeDoc> {
            Ok(OfficeDoc::text(self.0, vec!["hi".into()]))
        }
    }

    #[test]
    fn readers_route_by_extension_and_refuse_the_rest() {
        let readers = OfficeReaders::new(vec![Box::new(Fixed("fixed"))]);
        assert!(readers.accepts("abc"));
        assert!(!readers.accepts("docx"));
        assert!(readers.extensions().is_empty());
        let doc = readers.read(Path::new("/x/file.ABC")).unwrap();
        assert_eq!(doc.kind, "fixed");
        assert!(!doc.truncated);
        let err = readers.read(Path::new("/x/file.zzz")).unwrap_err();
        assert_eq!(err.to_string(), "no Office reader for .zzz");
    }

    #[test]
    fn the_standard_set_covers_every_common_office_format() {
        for ext in [
            "docx", "docm", "dotx", "doc", "dot", "rtf", "odt", "ott", "xlsx", "xlsm", "xls",
            "xlsb", "ods", "pptx", "pptm", "ppsx", "ppt", "pps", "odp",
        ] {
            assert!(is_office(ext), "{ext}");
        }
        assert!(!is_office("pdf"));
        assert!(!is_office("txt"));
    }

    #[test]
    fn long_documents_are_marked_as_cut() {
        let doc = OfficeDoc::text("doc", vec![String::new(); MAX_PARAGRAPHS]);
        assert!(doc.truncated);
    }

    #[test]
    fn slide_number_orders_numerically_not_lexically() {
        let mut names = vec!["ppt/slides/slide10.xml", "ppt/slides/slide2.xml"];
        names.sort_by_key(|n| slide_number(n));
        assert_eq!(
            names,
            vec!["ppt/slides/slide2.xml", "ppt/slides/slide10.xml"]
        );
        assert_eq!(slide_number("none"), 0);
        assert_eq!(slide_heading(3), "--- Slide 3 ---");
    }
}
