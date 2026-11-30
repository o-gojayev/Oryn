use std::fs::File;
use std::path::Path;

use super::xml::{attr, decode_entities, read_entry, scan, Node};
use super::{slide_heading, OfficeDoc, OfficeReader, MAX_PARAGRAPHS};
use crate::services::ServiceResult;

const SKIPPED: &[&str] = &[
    "office:annotation",
    "presentation:notes",
    "text:tracked-changes",
];
const MAX_SPACES: usize = 64;

pub struct OdfReader;

impl OfficeReader for OdfReader {
    fn extensions(&self) -> &'static [&'static str] {
        &["odt", "ott", "odp", "otp"]
    }

    fn read(&self, path: &Path) -> ServiceResult<OfficeDoc> {
        let file = File::open(path)?;
        let mut zip = zip::ZipArchive::new(file)
            .map_err(|e| anyhow::anyhow!("not a readable OpenDocument file: {e}"))?;
        let xml = read_entry(&mut zip, "content.xml")
            .ok_or_else(|| anyhow::anyhow!("content.xml is missing or too large"))?;
        let kind = if xml.contains("<office:presentation") {
            "odp"
        } else {
            "odt"
        };
        Ok(OfficeDoc::text(kind, odf_paragraphs(&xml)))
    }
}

fn is_paragraph(name: &str) -> bool {
    name == "text:p" || name == "text:h"
}

pub(super) fn odf_paragraphs(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut depth = 0usize;
    let mut skip = 0usize;
    let mut slides = 0usize;

    for node in scan(xml) {
        match node {
            Node::Open(name, _) if SKIPPED.contains(&name) => skip += 1,
            Node::Close(name) if SKIPPED.contains(&name) => skip = skip.saturating_sub(1),
            _ if skip > 0 => {}
            Node::Open("draw:page", _) => {
                slides += 1;
                out.push(slide_heading(slides));
                if out.len() >= MAX_PARAGRAPHS {
                    return out;
                }
            }
            Node::Open(name, _) if is_paragraph(name) => {
                depth += 1;
                if depth == 1 {
                    current.clear();
                }
            }
            Node::Empty(name, _) if is_paragraph(name) && depth == 0 => {
                out.push(String::new());
                if out.len() >= MAX_PARAGRAPHS {
                    return out;
                }
            }
            Node::Close(name) if is_paragraph(name) => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    out.push(current.trim_end().to_string());
                    if out.len() >= MAX_PARAGRAPHS {
                        return out;
                    }
                }
            }
            Node::Empty("text:s", attrs) if depth > 0 => {
                let count = attr(attrs, "text:c")
                    .and_then(|c| c.parse::<usize>().ok())
                    .unwrap_or(1);
                current.push_str(&" ".repeat(count.min(MAX_SPACES)));
            }
            Node::Empty("text:tab", _) if depth > 0 => current.push('\t'),
            Node::Empty("text:line-break", _) if depth > 0 => current.push('\n'),
            Node::Text(t) if depth > 0 => current.push_str(&decode_entities(t)),
            _ => {}
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::office::read_office;

    fn odf_file(dir: &tempfile::TempDir, name: &str, content: Option<&str>) -> std::path::PathBuf {
        use std::io::Write;
        let path = dir.path().join(name);
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("mimetype", options).unwrap();
        zip.write_all(b"application/vnd.oasis.opendocument.text")
            .unwrap();
        if let Some(content) = content {
            zip.start_file("content.xml", options).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    #[test]
    fn text_documents_keep_spans_spaces_tabs_and_breaks() {
        let xml = "<office:document-content><office:body><office:text>\
                   <text:h text:outline-level=\"1\">Title</text:h>\
                   <text:p>A <text:span>bold</text:span> word<text:s text:c=\"3\"/>gap<text:s/>x</text:p>\
                   <text:p/>\
                   <text:p>one<text:tab/>two<text:line-break/>three &amp; four</text:p>\
                   <text:p>shown<office:annotation><text:p>hidden note</text:p></office:annotation></text:p>\
                   </office:text></office:body></office:document-content>";
        assert_eq!(
            odf_paragraphs(xml),
            vec![
                "Title",
                "A bold word   gap x",
                "",
                "one\ttwo\nthree & four",
                "shown"
            ]
        );
    }

    #[test]
    fn presentations_mark_each_slide_and_drop_speaker_notes() {
        let xml = "<office:presentation>\
                   <draw:page draw:name=\"a\"><draw:frame><draw:text-box><text:p>First</text:p></draw:text-box></draw:frame>\
                   <presentation:notes><text:p>Speaker</text:p></presentation:notes></draw:page>\
                   <draw:page draw:name=\"b\"><text:p>Second</text:p></draw:page>\
                   </office:presentation>";
        assert_eq!(
            odf_paragraphs(xml),
            vec!["--- Slide 1 ---", "First", "--- Slide 2 ---", "Second"]
        );
    }

    #[test]
    fn paragraphs_stop_at_the_limit() {
        let xml = "<text:p>x</text:p>".repeat(MAX_PARAGRAPHS + 5);
        assert_eq!(odf_paragraphs(&xml).len(), MAX_PARAGRAPHS);
        let xml = "<text:p/>".repeat(MAX_PARAGRAPHS + 5);
        assert_eq!(odf_paragraphs(&xml).len(), MAX_PARAGRAPHS);
        let xml = "<draw:page>".repeat(MAX_PARAGRAPHS + 5);
        assert_eq!(odf_paragraphs(&xml).len(), MAX_PARAGRAPHS);
    }

    #[test]
    fn reads_odt_and_odp_files_from_their_content_part() {
        let dir = tempfile::tempdir().unwrap();
        let odt = odf_file(
            &dir,
            "a.odt",
            Some("<office:text><text:p>Hello</text:p></office:text>"),
        );
        let doc = read_office(&odt).unwrap();
        assert_eq!(doc.kind, "odt");
        assert_eq!(doc.paragraphs, vec!["Hello"]);
        let odp = odf_file(
            &dir,
            "a.odp",
            Some("<office:presentation><draw:page><text:p>Hi</text:p></draw:page></office:presentation>"),
        );
        let doc = read_office(&odp).unwrap();
        assert_eq!(doc.kind, "odp");
        assert_eq!(doc.paragraphs, vec!["--- Slide 1 ---", "Hi"]);
    }

    #[test]
    fn broken_files_explain_what_is_wrong() {
        let dir = tempfile::tempdir().unwrap();
        let empty = odf_file(&dir, "a.odt", None);
        let err = read_office(&empty).unwrap_err().to_string();
        assert!(err.contains("content.xml"), "got: {err}");
        let plain = dir.path().join("b.odt");
        std::fs::write(&plain, b"not a zip").unwrap();
        let err = read_office(&plain).unwrap_err().to_string();
        assert!(
            err.contains("not a readable OpenDocument file"),
            "got: {err}"
        );
    }

    #[test]
    fn nested_paragraphs_stay_in_their_outer_paragraph() {
        let xml = "<text:p>outer <draw:frame><text:p>inner</text:p></draw:frame> end</text:p>";
        assert_eq!(odf_paragraphs(xml), vec!["outer inner end"]);
    }
}
