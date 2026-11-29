use std::collections::HashMap;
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
const USER_EDIT: u16 = 0x0ff5;
const PERSIST_DIRECTORY: u16 = 0x1772;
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
        let current = file.stream("Current User");
        Ok(OfficeDoc::text(
            "ppt",
            slide_text(&stream, current.as_deref())?,
        ))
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
    ids: Vec<Option<u32>>,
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
        if depth > MAX_DEPTH {
            return;
        }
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
                SLIDE_PERSIST if target == Target::List => {
                    self.listed.push(Vec::new());
                    self.ids.push(u32_at(rec, 0));
                }
                TEXT_CHARS => self.add(target, utf16(rec)),
                TEXT_BYTES => self.add(target, rec.iter().map(|b| *b as char).collect()),
                _ if container => self.walk(rec, target, depth + 1),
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

fn record_at(stream: &[u8], offset: usize) -> Option<&[u8]> {
    let len = u32_at(stream, offset.checked_add(4)?)? as usize;
    stream.get(offset..offset.checked_add(8)?.checked_add(len)?)
}

fn read_directory(stream: &[u8], offset: usize, offsets: &mut HashMap<u32, usize>) -> Option<()> {
    let record = record_at(stream, offset)?;
    if u16_at(record, 2)? != PERSIST_DIRECTORY {
        return None;
    }
    let body = &record[8..];
    let mut at = 0usize;
    while let Some(entry) = u32_at(body, at) {
        let first = entry & 0x000f_ffff;
        let count = (entry >> 20) as usize;
        for k in 0..count {
            let target = u32_at(body, at + 4 + k * 4)? as usize;
            offsets.entry(first + k as u32).or_insert(target);
        }
        at += 4 + count * 4;
    }
    Some(())
}

fn persist_offsets(stream: &[u8], current_user: &[u8]) -> Option<(HashMap<u32, usize>, u32)> {
    let mut edit = u32_at(current_user, 16)? as usize;
    let mut offsets = HashMap::new();
    let mut document = None;
    loop {
        let record = record_at(stream, edit)?;
        if u16_at(record, 2)? != USER_EDIT {
            return None;
        }
        let last = u32_at(record, 16)? as usize;
        read_directory(stream, u32_at(record, 20)? as usize, &mut offsets)?;
        document.get_or_insert(u32_at(record, 24)?);
        if last == 0 {
            break;
        }
        if last >= edit {
            return None;
        }
        edit = last;
    }
    Some((offsets, document?))
}

fn live_slides(stream: &[u8], current_user: &[u8]) -> Option<Slides> {
    let (offsets, document) = persist_offsets(stream, current_user)?;
    let mut slides = Slides::default();
    slides.walk(
        record_at(stream, *offsets.get(&document)?)?,
        Target::Nowhere,
        0,
    );
    slides.drawn = slides
        .ids
        .iter()
        .map(|id| {
            let mut one = Slides::default();
            if let Some(record) = id
                .and_then(|id| offsets.get(&id))
                .and_then(|at| record_at(stream, *at))
            {
                one.walk(record, Target::Nowhere, 0);
            }
            one.drawn.into_iter().next().unwrap_or_default()
        })
        .collect();
    Some(slides)
}

fn slide_text(stream: &[u8], current_user: Option<&[u8]>) -> ServiceResult<Vec<String>> {
    let slides = match current_user {
        Some(current) => live_slides(stream, current)
            .ok_or_else(|| anyhow::anyhow!("this presentation's slide index is damaged"))?,
        None => {
            let mut slides = Slides::default();
            slides.walk(stream, Target::Nowhere, 0);
            slides
        }
    };
    Ok(slides.paragraphs())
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
            slide_text(&deck(), None).unwrap(),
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
            slide_text(&record(SLIDE, 0, true, &cut), None).unwrap(),
            vec!["--- Slide 1 ---", "Whole"]
        );
        let mut deep = chars("Deep");
        for _ in 0..MAX_DEPTH + 4 {
            deep = record(0x1000, 0, true, &deep);
        }
        assert!(
            slide_text(&record(SLIDE, 0, true, &deep), None)
                .unwrap()
                .len()
                == 1
        );
        let mut slides = record(SLIDE, 0, true, &bytes("Deep slide"));
        for _ in 0..MAX_DEPTH + 4 {
            slides = record(SLIDE, 0, true, &slides);
        }
        assert!(!slide_text(&slides, None)
            .unwrap()
            .contains(&"Deep slide".to_string()));
    }

    #[test]
    fn many_slides_stop_at_the_paragraph_limit() {
        let slides: Vec<u8> = (0..MAX_PARAGRAPHS)
            .flat_map(|_| record(SLIDE, 0, true, &bytes("x")))
            .collect();
        assert_eq!(slide_text(&slides, None).unwrap().len(), MAX_PARAGRAPHS);
    }

    #[test]
    fn reads_ppt_files_and_explains_missing_slides() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.ppt");
        compound_file(&path, &[("PowerPoint Document", &deck())]);
        let doc = read_office(&path).unwrap();
        assert_eq!(doc.kind, "ppt");
        assert_eq!(doc.paragraphs[1], "Title");
        let (stream, current) = saved_twice();
        compound_file(
            &path,
            &[("PowerPoint Document", &stream), ("Current User", &current)],
        );
        assert_eq!(read_office(&path).unwrap().paragraphs[1], "Beta");
        compound_file(&path, &[("Pictures", b"x")]);
        let err = read_office(&path).unwrap_err().to_string();
        assert!(err.contains("no PowerPoint slides"), "got: {err}");
        let zip = dir.path().join("x.pps");
        std::fs::write(&zip, b"PK\x03\x04").unwrap();
        assert!(read_office(&zip).is_err());
    }

    fn persist(id: u32) -> Vec<u8> {
        record(
            SLIDE_PERSIST,
            0,
            false,
            &[id.to_le_bytes(), [0; 4]].concat(),
        )
    }

    fn directory(first: u32, offsets: &[usize]) -> Vec<u8> {
        let mut body = (first | (offsets.len() as u32) << 20)
            .to_le_bytes()
            .to_vec();
        for at in offsets {
            body.extend_from_slice(&(*at as u32).to_le_bytes());
        }
        record(PERSIST_DIRECTORY, 0, false, &body)
    }

    fn user_edit(last: usize, directory: usize, document: u32) -> Vec<u8> {
        let mut body = vec![0u8; 8];
        body.extend_from_slice(&(last as u32).to_le_bytes());
        body.extend_from_slice(&(directory as u32).to_le_bytes());
        body.extend_from_slice(&document.to_le_bytes());
        record(USER_EDIT, 0, false, &body)
    }

    fn current_user(edit: usize) -> Vec<u8> {
        let mut out = record(0x0ff6, 0, false, &[0; 12]);
        out[16..20].copy_from_slice(&(edit as u32).to_le_bytes());
        out
    }

    fn saved_twice() -> (Vec<u8>, Vec<u8>) {
        let mut stream = Vec::new();
        let put = |stream: &mut Vec<u8>, part: Vec<u8>| {
            let at = stream.len();
            stream.extend(part);
            at
        };
        let list = |body: Vec<u8>| record(0x03e8, 0, true, &record(SLIDE_LIST, 0, true, &body));
        let old = put(&mut stream, list([persist(2), chars("Old")].concat()));
        let first_dir = put(&mut stream, directory(1, &[old]));
        let first_edit = put(&mut stream, user_edit(0, first_dir, 1));
        let alpha = put(&mut stream, record(SLIDE, 0, true, &bytes("Alpha drawn")));
        let beta = put(&mut stream, record(SLIDE, 0, true, &bytes("Beta drawn")));
        let live = put(
            &mut stream,
            list(
                [
                    persist(3),
                    chars("Beta"),
                    persist(2),
                    chars("Alpha"),
                    persist(9),
                ]
                .concat(),
            ),
        );
        let dir = put(&mut stream, directory(1, &[live, alpha, beta]));
        let edit = put(&mut stream, user_edit(first_edit, dir, 1));
        (stream, current_user(edit))
    }

    #[test]
    fn saved_edits_show_only_the_live_slides_in_their_listed_order() {
        let (stream, current) = saved_twice();
        assert_eq!(
            slide_text(&stream, Some(&current)).unwrap(),
            vec![
                "--- Slide 1 ---",
                "Beta",
                "Beta drawn",
                "--- Slide 2 ---",
                "Alpha",
                "Alpha drawn",
                "--- Slide 3 ---",
            ]
        );
    }

    fn damaged(stream: &[u8], current: &[u8]) {
        let err = slide_text(stream, Some(current)).unwrap_err().to_string();
        assert_eq!(err, "this presentation's slide index is damaged");
    }

    #[test]
    fn a_broken_edit_chain_is_reported_not_guessed() {
        let (stream, _) = saved_twice();
        assert!(slide_text(&stream, None)
            .unwrap()
            .contains(&"Old".to_string()));
        damaged(&stream, &current_user(0));
        damaged(&stream, &[0; 4]);
        let mut bad_dir = stream.clone();
        let edit = bad_dir.len();
        bad_dir.extend(user_edit(0, 0, 1));
        damaged(&bad_dir, &current_user(edit));
        let mut short_dir = record(PERSIST_DIRECTORY, 0, false, &(1u32 | 2 << 20).to_le_bytes());
        let edit = short_dir.len();
        short_dir.extend(user_edit(0, 0, 1));
        damaged(&short_dir, &current_user(edit));
        let mut no_doc = directory(1, &[]);
        let edit = no_doc.len();
        no_doc.extend(user_edit(0, 0, 1));
        damaged(&no_doc, &current_user(edit));
        let mut looped = directory(1, &[]);
        let edit = looped.len();
        looped.extend(user_edit(edit, 0, 1));
        damaged(&looped, &current_user(edit));
    }

    #[test]
    fn long_edit_chains_are_followed_to_the_first_save() {
        let mut stream = Vec::new();
        let slide_at = stream.len();
        stream.extend(record(SLIDE, 0, true, &bytes("First save")));
        let doc_at = stream.len();
        stream.extend(record(
            0x03e8,
            0,
            true,
            &record(SLIDE_LIST, 0, true, &[persist(2), chars("Listed")].concat()),
        ));
        let mut last = 0;
        for i in 0..100 {
            let dir_at = stream.len();
            if i == 0 {
                stream.extend(directory(1, &[doc_at, slide_at]));
            } else {
                stream.extend(directory(1, &[doc_at]));
            }
            let edit = stream.len();
            stream.extend(user_edit(last, dir_at, 1));
            last = edit;
        }
        assert_eq!(
            slide_text(&stream, Some(&current_user(last))).unwrap(),
            vec!["--- Slide 1 ---", "Listed", "First save"]
        );
    }

    #[test]
    fn listed_text_before_any_slide_marker_starts_the_first_slide() {
        let list = record(SLIDE_LIST, 0, true, &chars("Early"));
        assert_eq!(
            slide_text(&list, None).unwrap(),
            vec!["--- Slide 1 ---", "Early"]
        );
    }
}
