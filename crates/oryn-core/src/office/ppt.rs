use std::path::Path;

use super::compound::{sniff, u16_at, u32_at, utf16, Compound};
use super::{slide_heading, OfficeDoc, OfficeReader, OoxmlReader, MAX_PARAGRAPHS};
use crate::services::ServiceResult;

const SLIDE: u16 = 0x03ee;
const NOTES: u16 = 0x03f0;
const SLIDE_PERSIST: u16 = 0x03f3;
const MAIN_MASTER: u16 = 0x03f8;
const HANDOUT: u16 = 0x0fc9;
const TEXT_CHARS: u16 = 0x0fa0;
const TEXT_BYTES: u16 = 0x0fa8;
const SLIDE_LIST: u16 = 0x0ff0;
const MAX_DEPTH: usize = 32;

pub struct PowerPointReader;

impl OfficeReader for PowerPointReader {
    fn extensions(&self) -> &'static [&'static str] {
        &["ppt", "pps", "pot"]
    }

    fn read(&self, path: &Path) -> ServiceResult<OfficeDoc> {
        if sniff(path).starts_with(b"PK") {
            return OoxmlReader.read(path);
        }
        let mut file = Compound::open(path)?;
        let stream = file
            .stream("PowerPoint Document")
            .ok_or_else(|| anyhow::anyhow!("this file has no PowerPoint slides in it"))?;
        Ok(OfficeDoc::text("ppt", slide_text(&stream)))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Target {
    Nowhere,
    List,
    Slide,
}

#[derive(Default)]
struct Slides {
    listed: Vec<Vec<String>>,
    drawn: Vec<Vec<String>>,
}

impl Slides {
    fn add(&mut self, target: Target, text: String) {
        let slides = match target {
            Target::Nowhere => return,
            Target::List => &mut self.listed,
            Target::Slide => &mut self.drawn,
        };
        if slides.is_empty() {
            slides.push(Vec::new());
        }
        let slide = slides.last_mut().expect("a slide");
        for line in text.split('\r') {
            let line = line.replace('\u{b}', "\n");
            let line = line.trim_end();
            if !line.is_empty() && line != "*" {
                slide.push(line.to_string());
            }
        }
    }

    fn walk(&mut self, data: &[u8], target: Target, depth: usize) {
        let mut at = 0usize;
        while let (Some(head), Some(kind), Some(len)) =
            (u16_at(data, at), u16_at(data, at + 2), u32_at(data, at + 4))
        {
            let body = at + 8;
            let Some(rec) = data.get(body..body.saturating_add(len as usize)) else {
                return;
            };
            let container = head & 0x000f == 0x000f;
            let instance = head >> 4;
            match kind {
                MAIN_MASTER | NOTES | HANDOUT => {}
                SLIDE if container => {
                    self.drawn.push(Vec::new());
                    self.walk(rec, Target::Slide, depth + 1);
                }
                SLIDE_LIST if container && instance == 0 => self.walk(rec, Target::List, depth + 1),
                SLIDE_LIST => {}
                SLIDE_PERSIST if target == Target::List => self.listed.push(Vec::new()),
                TEXT_CHARS => self.add(target, utf16(rec)),
                TEXT_BYTES => self.add(target, rec.iter().map(|b| *b as char).collect()),
                _ if container && depth < MAX_DEPTH => self.walk(rec, target, depth + 1),
                _ => {}
            }
            at = body + rec.len();
        }
    }

    fn paragraphs(self) -> Vec<String> {
        let count = self.listed.len().max(self.drawn.len());
        let mut out = Vec::new();
        for i in 0..count {
            let mut lines: Vec<String> = self.listed.get(i).cloned().unwrap_or_default();
            for line in self.drawn.get(i).into_iter().flatten() {
                if !lines.contains(line) {
                    lines.push(line.clone());
                }
            }
            out.push(slide_heading(i + 1));
            out.extend(lines);
            if out.len() >= MAX_PARAGRAPHS {
                out.truncate(MAX_PARAGRAPHS);
                break;
            }
        }
        out
    }
}

fn slide_text(stream: &[u8]) -> Vec<String> {
    let mut slides = Slides::default();
    slides.walk(stream, Target::Nowhere, 0);
    slides.paragraphs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::office::compound::tests::compound_file;
    use crate::office::read_office;

    fn record(kind: u16, instance: u16, container: bool, body: &[u8]) -> Vec<u8> {
        let head = (instance << 4) | if container { 0x0f } else { 0 };
        let mut out = head.to_le_bytes().to_vec();
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
        out
    }

    fn chars(text: &str) -> Vec<u8> {
        let body: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        record(TEXT_CHARS, 0, false, &body)
    }

    fn bytes(text: &str) -> Vec<u8> {
        record(TEXT_BYTES, 0, false, text.as_bytes())
    }

    fn deck() -> Vec<u8> {
        let list = [
            record(SLIDE_PERSIST, 0, false, &[0; 4]),
            chars("Title\rFirst point\u{b}continued"),
            record(SLIDE_PERSIST, 0, false, &[0; 4]),
            bytes("Second\r*"),
        ]
        .concat();
        let notes_list = record(SLIDE_LIST, 2, true, &chars("Not shown"));
        let document = record(
            0x03e8,
            0,
            true,
            &[record(SLIDE_LIST, 0, true, &list), notes_list].concat(),
        );
        let drawing = record(
            0xf00d,
            0,
            true,
            &[chars("Title"), bytes("Shape text")].concat(),
        );
        let slide_one = record(SLIDE, 0, true, &record(0xf002, 0, true, &drawing));
        let slide_two = record(SLIDE, 0, true, &[]);
        let slide_three = record(SLIDE, 0, true, &bytes("Only drawn"));
        let master = record(MAIN_MASTER, 0, true, &chars("Click to edit"));
        let notes = record(NOTES, 0, true, &chars("Speaker"));
        let stray = chars("Loose");
        [
            document,
            slide_one,
            slide_two,
            slide_three,
            master,
            notes,
            stray,
        ]
        .concat()
    }

    #[test]
    fn slides_merge_listed_and_drawn_text_without_repeats() {
        assert_eq!(
            slide_text(&deck()),
            vec![
                "--- Slide 1 ---",
                "Title",
                "First point\ncontinued",
                "Shape text",
                "--- Slide 2 ---",
                "Second",
                "--- Slide 3 ---",
                "Only drawn",
            ]
        );
    }

    #[test]
    fn truncated_records_and_deep_nesting_stop_safely() {
        let mut cut = chars("Whole");
        cut.extend_from_slice(&record(TEXT_CHARS, 0, false, b"ab")[..9]);
        assert_eq!(
            slide_text(&record(SLIDE, 0, true, &cut)),
            vec!["--- Slide 1 ---", "Whole"]
        );
        let mut deep = chars("Deep");
        for _ in 0..MAX_DEPTH + 4 {
            deep = record(0x1000, 0, true, &deep);
        }
        assert!(slide_text(&record(SLIDE, 0, true, &deep)).len() == 1);
    }

    #[test]
    fn many_slides_stop_at_the_paragraph_limit() {
        let slides: Vec<u8> = (0..MAX_PARAGRAPHS)
            .flat_map(|_| record(SLIDE, 0, true, &bytes("x")))
            .collect();
        assert_eq!(slide_text(&slides).len(), MAX_PARAGRAPHS);
    }

    #[test]
    fn reads_ppt_files_and_explains_missing_slides() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.ppt");
        compound_file(&path, &[("PowerPoint Document", &deck())]);
        let doc = read_office(&path).unwrap();
        assert_eq!(doc.kind, "ppt");
        assert_eq!(doc.paragraphs[1], "Title");
        compound_file(&path, &[("Pictures", b"x")]);
        let err = read_office(&path).unwrap_err().to_string();
        assert!(err.contains("no PowerPoint slides"), "got: {err}");
        let zip = dir.path().join("x.pps");
        std::fs::write(&zip, b"PK\x03\x04").unwrap();
        assert!(read_office(&zip).is_err());
    }

    #[test]
    fn listed_text_before_any_slide_marker_starts_the_first_slide() {
        let list = record(SLIDE_LIST, 0, true, &chars("Early"));
        assert_eq!(slide_text(&list), vec!["--- Slide 1 ---", "Early"]);
    }
}
