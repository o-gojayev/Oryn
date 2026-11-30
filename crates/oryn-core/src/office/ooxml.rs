use std::fs::File;
use std::path::Path;

use super::xml::{attr, decode_entities, read_entry, scan, Node};
use super::{extension_of, slide_heading, slide_number, OfficeDoc, OfficeReader, MAX_PARAGRAPHS};
use crate::services::ServiceResult;

pub struct OoxmlReader;

impl OfficeReader for OoxmlReader {
    fn extensions(&self) -> &'static [&'static str] {
        &[
            "docx", "docm", "dotx", "dotm", "pptx", "pptm", "ppsx", "ppsm", "potx",
        ]
    }

    fn read(&self, path: &Path) -> ServiceResult<OfficeDoc> {
        let ext = extension_of(path);

        let file = File::open(path)?;
        let mut zip = zip::ZipArchive::new(file)
            .map_err(|e| anyhow::anyhow!("not a readable Office container: {e}"))?;

        match ext.chars().next() {
            Some('d') => {
                let xml = read_entry(&mut zip, "word/document.xml")
                    .ok_or_else(|| anyhow::anyhow!("word/document.xml is missing or too large"))?;
                Ok(OfficeDoc::text("docx", paragraphs_of(&xml, "w:p", "w:t")))
            }
            Some('p') => {
                let mut paragraphs = Vec::new();
                let slides = slide_names(&mut zip);
                for (index, name) in slides.iter().enumerate() {
                    if let Some(xml) = read_entry(&mut zip, name) {
                        paragraphs.push(slide_heading(index + 1));
                        paragraphs.extend(paragraphs_of(&xml, "a:p", "a:t"));
                    }
                    if paragraphs.len() >= MAX_PARAGRAPHS {
                        break;
                    }
                }
                Ok(OfficeDoc::text("pptx", paragraphs))
            }
            _ => anyhow::bail!("no Office reader for .{ext}"),
        }
    }
}

fn slide_names(zip: &mut zip::ZipArchive<File>) -> Vec<String> {
    let names: Vec<String> = zip
        .file_names()
        .filter_map(Result::ok)
        .map(|n| n.to_string())
        .collect();
    let listed: Vec<String> = deck_order(zip)
        .into_iter()
        .filter(|n| names.contains(n))
        .collect();
    if !listed.is_empty() {
        return listed;
    }
    let mut found: Vec<String> = names
        .into_iter()
        .filter(|n| n.starts_with("ppt/slides/slide") && n.ends_with(".xml"))
        .collect();
    found.sort_by_key(|n| slide_number(n));
    found
}

fn deck_order(zip: &mut zip::ZipArchive<File>) -> Vec<String> {
    let (Some(deck), Some(rels)) = (
        read_entry(zip, "ppt/presentation.xml"),
        read_entry(zip, "ppt/_rels/presentation.xml.rels"),
    ) else {
        return Vec::new();
    };
    let targets: Vec<(&str, &str)> = scan(&rels)
        .into_iter()
        .filter_map(|node| match node {
            Node::Empty("Relationship", a) | Node::Open("Relationship", a) => {
                Some((attr(a, "Id")?, attr(a, "Target")?))
            }
            _ => None,
        })
        .collect();
    scan(&deck)
        .into_iter()
        .filter_map(|node| match node {
            Node::Empty("p:sldId", a) | Node::Open("p:sldId", a) => attr(a, "r:id"),
            _ => None,
        })
        .filter_map(|id| targets.iter().find(|(rid, _)| *rid == id))
        .map(|(_, target)| part_name("ppt", target))
        .collect()
}

fn part_name(base: &str, target: &str) -> String {
    let joined = match target.strip_prefix('/') {
        Some(absolute) => absolute.to_string(),
        None => format!("{base}/{target}"),
    };
    let mut parts: Vec<&str> = Vec::new();
    for segment in joined.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

pub(super) fn paragraphs_of(xml: &str, para: &str, text_el: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut depth = 0usize;
    let mut in_text = false;

    for node in scan(xml) {
        match node {
            Node::Open(name, _) if name == para => {
                depth += 1;
                if depth == 1 {
                    current.clear();
                }
            }
            Node::Close(name) if name == para => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    out.push(current.trim_end().to_string());
                    if out.len() >= MAX_PARAGRAPHS {
                        return out;
                    }
                }
            }
            Node::Open(name, _) if name == text_el => in_text = true,
            Node::Close(name) if name == text_el => in_text = false,
            Node::Empty(name, _) if name.ends_with(":br") || name == "br" => current.push('\n'),
            Node::Empty(name, _) if name.ends_with(":tab") || name == "tab" => current.push('\t'),
            Node::Text(t) if in_text && depth > 0 => current.push_str(&decode_entities(t)),
            _ => {}
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::office::read_office;

    #[test]
    fn paragraphs_join_runs_and_split_on_paragraph_boundaries() {
        let xml = "<w:body><w:p><w:r><w:t>Hello </w:t></w:r>\
                   <w:r><w:t>world</w:t></w:r></w:p>\
                   <w:p><w:r><w:t>Second</w:t></w:r></w:p></w:body>";
        assert_eq!(
            paragraphs_of(xml, "w:p", "w:t"),
            vec!["Hello world", "Second"]
        );
    }

    #[test]
    fn paragraph_text_outside_a_run_is_not_collected() {
        let xml = "<w:p><w:pPr>styling</w:pPr><w:r><w:t>only this</w:t></w:r></w:p>";
        assert_eq!(paragraphs_of(xml, "w:p", "w:t"), vec!["only this"]);
    }

    fn office_file(dir: &tempfile::TempDir, name: &str, entries: &[(&str, &str)]) -> String {
        use std::io::Write;
        let path = dir.path().join(name);
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        for (entry, body) in entries {
            zip.start_file(*entry, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn pptx_slides_are_read_in_numeric_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = office_file(
            &dir,
            "deck.pptx",
            &[
                (
                    "ppt/slides/slide10.xml",
                    "<a:p><a:r><a:t>Ten</a:t></a:r></a:p>",
                ),
                (
                    "ppt/slides/slide2.xml",
                    "<a:p><a:r><a:t>Two</a:t></a:r></a:p>",
                ),
                ("ppt/slides/_rels/slide2.xml.rels", "<x/>"),
            ],
        );
        let doc = read_office(&path).unwrap();
        assert_eq!(doc.kind, "pptx");
        assert_eq!(
            doc.paragraphs,
            vec!["--- Slide 1 ---", "Two", "--- Slide 2 ---", "Ten"]
        );
    }

    #[test]
    fn pptx_slides_follow_the_deck_order_when_it_is_listed() {
        let dir = tempfile::tempdir().unwrap();
        let slide = |t: &str| format!("<a:p><a:r><a:t>{t}</a:t></a:r></a:p>");
        let (one, two, three) = (slide("One"), slide("Two"), slide("Three"));
        let deck = "<p:presentation><p:sldIdLst>\
                    <p:sldId id=\"256\" r:id=\"rId9\"/>\
                    <p:sldId id=\"257\" r:id=\"rId2\"></p:sldId>\
                    <p:sldId id=\"258\" r:id=\"rId7\"/>\
                    <p:sldId id=\"259\" r:id=\"rId404\"/>\
                    </p:sldIdLst></p:presentation>";
        let rels = "<Relationships>\
                    <Relationship Id=\"rId2\" Target=\"slides/slide1.xml\"/>\
                    <Relationship Id=\"rId7\" Target=\"./slides/../slides/intro.xml\"/>\
                    <Relationship Id=\"rId9\" Target=\"/ppt/slides/slide3.xml\"></Relationship>\
                    <Relationship Id=\"rId1\" Target=\"theme/theme1.xml\"/>\
                    </Relationships>";
        let path = office_file(
            &dir,
            "deck.pptx",
            &[
                ("ppt/presentation.xml", deck),
                ("ppt/_rels/presentation.xml.rels", rels),
                ("ppt/slides/slide1.xml", &one),
                ("ppt/slides/slide2.xml", &two),
                ("ppt/slides/slide3.xml", &three),
                ("ppt/slides/intro.xml", &slide("Intro")),
            ],
        );
        assert_eq!(
            read_office(&path).unwrap().paragraphs,
            vec![
                "--- Slide 1 ---",
                "Three",
                "--- Slide 2 ---",
                "One",
                "--- Slide 3 ---",
                "Intro"
            ]
        );
        let path = office_file(
            &dir,
            "odd.pptx",
            &[
                ("ppt/presentation.xml", "<p:sldId r:id=\"rId5\"/><p:sldId/>"),
                (
                    "ppt/_rels/presentation.xml.rels",
                    "<Relationship Id=\"rId5\"/><x/>",
                ),
                ("ppt/slides/slide2.xml", &two),
            ],
        );
        assert_eq!(
            read_office(&path).unwrap().paragraphs,
            vec!["--- Slide 1 ---", "Two"]
        );
    }

    #[test]
    fn relationship_targets_resolve_like_package_paths() {
        assert_eq!(
            part_name("ppt", "slides/slide1.xml"),
            "ppt/slides/slide1.xml"
        );
        assert_eq!(part_name("ppt", "/ppt/slides/a.xml"), "ppt/slides/a.xml");
        assert_eq!(
            part_name("ppt", "../ppt/./slides//b.xml"),
            "ppt/slides/b.xml"
        );
        assert_eq!(part_name("ppt", "../../x.xml"), "x.xml");
    }

    #[test]
    fn docx_family_reads_the_document_part() {
        let dir = tempfile::tempdir().unwrap();
        let body = "<w:body><w:p><w:r><w:t>Macro text</w:t></w:r></w:p></w:body>";
        for name in ["a.docx", "b.docm", "c.dotx"] {
            let path = office_file(&dir, name, &[("word/document.xml", body)]);
            let doc = read_office(&path).unwrap();
            assert_eq!(doc.kind, "docx");
            assert_eq!(doc.paragraphs, vec!["Macro text"]);
        }
    }

    #[test]
    fn a_docx_without_its_document_part_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let path = office_file(&dir, "a.docx", &[("other.xml", "<x/>")]);
        let err = read_office(&path).unwrap_err().to_string();
        assert!(err.contains("word/document.xml"), "got: {err}");
    }

    #[test]
    fn a_file_that_is_not_a_zip_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.pptx");
        std::fs::write(&path, b"plain").unwrap();
        let err = read_office(&path).unwrap_err().to_string();
        assert!(
            err.contains("not a readable Office container"),
            "got: {err}"
        );
    }

    #[test]
    fn an_extension_outside_the_family_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = office_file(&dir, "a.zip", &[("x.xml", "<x/>")]);
        let err = OoxmlReader.read(Path::new(&path)).unwrap_err().to_string();
        assert!(err.contains("no Office reader for .zip"), "got: {err}");
    }

    #[test]
    fn long_documents_and_decks_stop_at_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let para = "<w:p><w:r><w:t>x</w:t><w:br/><w:tab/></w:r></w:p>";
        let body = para.repeat(MAX_PARAGRAPHS + 2);
        let path = office_file(&dir, "a.docx", &[("word/document.xml", &body)]);
        let doc = read_office(&path).unwrap();
        assert_eq!(doc.paragraphs.len(), MAX_PARAGRAPHS);
        assert_eq!(doc.paragraphs[0], "x");
        assert!(doc.truncated);
        let slide = "<a:p><a:r><a:t>y</a:t></a:r></a:p>".repeat(MAX_PARAGRAPHS);
        let path = office_file(
            &dir,
            "a.pptx",
            &[
                ("ppt/slides/slide1.xml", &slide),
                ("ppt/slides/slide2.xml", &slide),
            ],
        );
        let doc = read_office(&path).unwrap();
        assert!(doc.truncated);
        assert!(!doc.paragraphs.contains(&"--- Slide 2 ---".to_string()));
    }

    #[test]
    fn nested_paragraphs_stay_in_their_outer_paragraph() {
        let xml = "<w:p><w:r><w:t>outer </w:t></w:r><w:txbx><w:p><w:r><w:t>inner</w:t></w:r></w:p></w:txbx></w:p>";
        assert_eq!(paragraphs_of(xml, "w:p", "w:t"), vec!["outer inner"]);
    }
}
