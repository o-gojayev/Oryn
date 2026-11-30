use std::path::Path;

use super::compound::{cp1252, sniff, u16_at, u32_at, utf16, Compound};
use super::{OfficeDoc, OfficeReader, OoxmlReader, RtfReader, MAX_PARAGRAPHS};
use crate::services::ServiceResult;

const WORD_IDENT: u16 = 0xa5ec;
const FLAG_ENCRYPTED: u16 = 0x0100;
const FLAG_TABLE_ONE: u16 = 0x0200;
const CLX_INDEX: usize = 33;
const PIECE_COMPRESSED: u32 = 0x4000_0000;
const MAX_CHARS: usize = 8 * 1024 * 1024;

pub struct WordReader;

impl OfficeReader for WordReader {
    fn extensions(&self) -> &'static [&'static str] {
        &["doc", "dot"]
    }

    fn read(&self, path: &Path) -> ServiceResult<OfficeDoc> {
        let head = sniff(path);
        if head.starts_with(b"{\\rtf") {
            return RtfReader.read(path);
        }
        if head.starts_with(b"PK") {
            return OoxmlReader.read(path);
        }
        let mut file = Compound::open(path)?;
        let word = file
            .stream("WordDocument")
            .ok_or_else(|| anyhow::anyhow!("this file has no Word text in it"))?;
        let text = document_text(&word, |name| file.stream(name))?;
        Ok(OfficeDoc::text("doc", paragraphs(&text)))
    }
}

struct Piece {
    start: usize,
    end: usize,
    offset: usize,
    compressed: bool,
}

fn fib_text_limits(word: &[u8]) -> ServiceResult<(usize, usize, usize)> {
    let bad = || anyhow::anyhow!("this Word file is damaged or from Word 95 or older");
    let csw = u16_at(word, 32).ok_or_else(bad)? as usize;
    let lw = 34 + csw * 2;
    let cslw = u16_at(word, lw).ok_or_else(bad)? as usize;
    let ccp_text = u32_at(word, lw + 2 + 12).ok_or_else(bad)? as usize;
    let fc_at = lw + 2 + cslw * 4;
    let pairs = u16_at(word, fc_at).ok_or_else(bad)? as usize;
    if pairs <= CLX_INDEX {
        return Err(bad());
    }
    let clx = fc_at + 2 + CLX_INDEX * 8;
    let fc = u32_at(word, clx).ok_or_else(bad)? as usize;
    let lcb = u32_at(word, clx + 4).ok_or_else(bad)? as usize;
    Ok((ccp_text, fc, lcb))
}

fn document_text(
    word: &[u8],
    mut table: impl FnMut(&str) -> Option<Vec<u8>>,
) -> ServiceResult<String> {
    if u16_at(word, 0) != Some(WORD_IDENT) {
        anyhow::bail!("this is not a Word document");
    }
    let flags = u16_at(word, 0x0a).unwrap_or(0);
    if flags & FLAG_ENCRYPTED != 0 {
        anyhow::bail!("this Word document is password-protected");
    }
    let (ccp_text, fc, lcb) = fib_text_limits(word)?;
    let name = if flags & FLAG_TABLE_ONE != 0 {
        "1Table"
    } else {
        "0Table"
    };
    let table = table(name).ok_or_else(|| anyhow::anyhow!("the {name} stream is missing"))?;
    let clx = table
        .get(fc..fc.saturating_add(lcb))
        .ok_or_else(|| anyhow::anyhow!("the text table is damaged"))?;
    let pieces = pieces(clx).ok_or_else(|| anyhow::anyhow!("the text table is damaged"))?;
    let limit = if ccp_text == 0 { usize::MAX } else { ccp_text }.min(MAX_CHARS);

    let mut text = String::new();
    for piece in pieces.iter().filter(|p| p.start < limit) {
        let count = piece.end.min(limit).saturating_sub(piece.start);
        if piece.compressed {
            if let Some(bytes) = word.get(piece.offset..piece.offset.saturating_add(count)) {
                text.extend(bytes.iter().map(|b| cp1252(*b)));
            }
        } else if let Some(bytes) = word.get(piece.offset..piece.offset.saturating_add(count * 2)) {
            text.push_str(&utf16(bytes));
        }
    }
    Ok(text)
}

fn pieces(clx: &[u8]) -> Option<Vec<Piece>> {
    let mut at = 0usize;
    while clx.get(at) == Some(&0x01) {
        let size = u16_at(clx, at + 1)? as usize;
        at += 3 + size;
    }
    if clx.get(at) != Some(&0x02) {
        return None;
    }
    let lcb = u32_at(clx, at + 1)? as usize;
    let plc = clx.get(at + 5..at + 5 + lcb)?;
    if plc.len() < 4 {
        return None;
    }
    let count = (plc.len() - 4) / 12;
    let pcd_at = (count + 1) * 4;
    let pieces: Vec<Piece> = (0..count)
        .map(|i| {
            let start = u32_at(plc, i * 4)? as usize;
            let end = u32_at(plc, i * 4 + 4)? as usize;
            let fc = u32_at(plc, pcd_at + i * 8 + 2)?;
            let compressed = fc & PIECE_COMPRESSED != 0;
            let raw = (fc & !PIECE_COMPRESSED & 0x3fff_ffff) as usize;
            Some(Piece {
                start,
                end,
                offset: if compressed { raw / 2 } else { raw },
                compressed,
            })
        })
        .collect::<Option<_>>()?;
    let ordered =
        pieces.iter().all(|p| p.start < p.end) && pieces.windows(2).all(|w| w[0].end <= w[1].start);
    ordered.then_some(pieces)
}

fn paragraphs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut fields: Vec<bool> = Vec::new();
    let mut after_cell = false;
    let end = |current: &mut String, out: &mut Vec<String>| {
        out.push(current.trim_end_matches(['\t', ' ']).to_string());
        current.clear();
    };

    for c in text.chars() {
        let cell = c == '\u{7}';
        match c {
            '\u{13}' => fields.push(true),
            '\u{14}' => {
                if let Some(code) = fields.last_mut() {
                    *code = false;
                }
            }
            '\u{15}' => {
                fields.pop();
            }
            _ if fields.iter().any(|code| *code) => {}
            '\r' | '\u{c}' => end(&mut current, &mut out),
            '\u{7}' if after_cell => end(&mut current, &mut out),
            '\u{7}' => current.push('\t'),
            '\u{b}' => current.push('\n'),
            '\u{1e}' => current.push('-'),
            '\t' => current.push('\t'),
            c if (c as u32) < 0x20 => {}
            c => current.push(c),
        }
        after_cell = cell;
        if out.len() >= MAX_PARAGRAPHS {
            return out;
        }
    }
    if !current.trim().is_empty() {
        end(&mut current, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::office::compound::tests::compound_file;
    use crate::office::read_office;

    fn fib(flags: u16, ccp_text: u32, fc_clx: u32, lcb_clx: u32) -> Vec<u8> {
        let mut w = vec![0u8; 32];
        w[0..2].copy_from_slice(&WORD_IDENT.to_le_bytes());
        w[0x0a..0x0c].copy_from_slice(&flags.to_le_bytes());
        w.extend_from_slice(&0u16.to_le_bytes());
        w.extend_from_slice(&4u16.to_le_bytes());
        for v in [0u32, 0, 0, ccp_text] {
            w.extend_from_slice(&v.to_le_bytes());
        }
        let pairs = (CLX_INDEX + 1) as u16;
        w.extend_from_slice(&pairs.to_le_bytes());
        for i in 0..pairs as usize {
            let (fc, lcb) = if i == CLX_INDEX {
                (fc_clx, lcb_clx)
            } else {
                (0, 0)
            };
            w.extend_from_slice(&fc.to_le_bytes());
            w.extend_from_slice(&lcb.to_le_bytes());
        }
        w
    }

    fn clx(pieces: &[(u32, u32, u32)]) -> Vec<u8> {
        let mut plc = Vec::new();
        for (start, _, _) in pieces {
            plc.extend_from_slice(&start.to_le_bytes());
        }
        plc.extend_from_slice(&pieces.last().unwrap().1.to_le_bytes());
        for (_, _, fc) in pieces {
            plc.extend_from_slice(&[0, 0]);
            plc.extend_from_slice(&fc.to_le_bytes());
            plc.extend_from_slice(&[0, 0]);
        }
        let mut out = vec![0x01, 2, 0, 0xaa, 0xbb, 0x02];
        out.extend_from_slice(&(plc.len() as u32).to_le_bytes());
        out.extend_from_slice(&plc);
        out
    }

    fn word_file(dir: &tempfile::TempDir, name: &str, flags: u16) -> std::path::PathBuf {
        let latin = b"Caf\xe9 \x93quoted\x94\r";
        let unicode: Vec<u8> = "\u{3b1}\u{3b2}\rcut"
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        let mut word = fib(flags, 0, 0, 0);
        let latin_at = word.len();
        word.extend_from_slice(latin);
        let unicode_at = word.len();
        word.extend_from_slice(&unicode);
        let latin_len = latin.len() as u32;
        let ccp = latin_len + 3;
        let table = clx(&[
            (0, latin_len, PIECE_COMPRESSED | (latin_at as u32 * 2)),
            (latin_len, latin_len + 6, unicode_at as u32),
        ]);
        let mut head = fib(flags, ccp, 0, table.len() as u32);
        head.extend_from_slice(&word[head.len()..]);
        let path = dir.path().join(name);
        let table_name = if flags & FLAG_TABLE_ONE != 0 {
            "1Table"
        } else {
            "0Table"
        };
        compound_file(&path, &[("WordDocument", &head), (table_name, &table)]);
        path
    }

    #[test]
    fn reads_mixed_latin_and_unicode_pieces_up_to_the_main_text() {
        let dir = tempfile::tempdir().unwrap();
        for flags in [0, FLAG_TABLE_ONE] {
            let doc = read_office(word_file(&dir, "a.doc", flags)).unwrap();
            assert_eq!(doc.kind, "doc");
            assert_eq!(
                doc.paragraphs,
                vec!["Caf\u{e9} \u{201c}quoted\u{201d}", "\u{3b1}\u{3b2}"]
            );
        }
    }

    #[test]
    fn password_protected_and_foreign_streams_are_explained() {
        let dir = tempfile::tempdir().unwrap();
        let err = read_office(word_file(&dir, "a.doc", FLAG_ENCRYPTED))
            .unwrap_err()
            .to_string();
        assert!(err.contains("password-protected"), "got: {err}");
        let path = dir.path().join("b.doc");
        compound_file(&path, &[("WordDocument", b"nope")]);
        let err = read_office(&path).unwrap_err().to_string();
        assert!(err.contains("not a Word document"), "got: {err}");
        compound_file(&path, &[("Other", b"x")]);
        let err = read_office(&path).unwrap_err().to_string();
        assert!(err.contains("no Word text"), "got: {err}");
    }

    #[test]
    fn damaged_tables_are_reported_not_trusted() {
        let mut short = vec![0u8; 34];
        short[0..2].copy_from_slice(&WORD_IDENT.to_le_bytes());
        let err = document_text(&short, |_| None).unwrap_err().to_string();
        assert!(err.contains("Word 95"), "got: {err}");
        let mut few = fib(0, 0, 0, 0);
        let at = few.len() - (CLX_INDEX + 1) * 8 - 2;
        few[at..at + 2].copy_from_slice(&2u16.to_le_bytes());
        assert!(document_text(&few, |_| None).is_err());
        let word = fib(0, 0, 0, 4);
        let err = document_text(&word, |_| None).unwrap_err().to_string();
        assert!(err.contains("0Table stream is missing"), "got: {err}");
        let err = document_text(&word, |_| Some(vec![0x02]))
            .unwrap_err()
            .to_string();
        assert!(err.contains("damaged"), "got: {err}");
        let err = document_text(&word, |_| Some(vec![0x07, 0, 0, 0]))
            .unwrap_err()
            .to_string();
        assert!(err.contains("damaged"), "got: {err}");
        assert!(pieces(&[0x02, 2, 0, 0, 0, 0, 0]).is_none());
        assert!(pieces(&clx(&[(0, 3, 0), (3, 8, 0)])).is_some());
        assert!(pieces(&clx(&[(5, 9, 0), (2, 9, 0)])).is_none());
        assert!(pieces(&clx(&[(4, 4, 0)])).is_none());
    }

    #[test]
    fn files_saved_as_rtf_or_docx_with_a_doc_name_still_open() {
        let dir = tempfile::tempdir().unwrap();
        let rtf = dir.path().join("a.doc");
        std::fs::write(&rtf, b"{\\rtf1 Hello\\par}").unwrap();
        assert_eq!(read_office(&rtf).unwrap().paragraphs, vec!["Hello"]);
        let zip = dir.path().join("b.doc");
        std::fs::write(&zip, b"PK\x03\x04junk").unwrap();
        let err = read_office(&zip).unwrap_err().to_string();
        assert!(err.contains("Office container"), "got: {err}");
    }

    #[test]
    fn fields_tables_and_breaks_become_plain_text() {
        let text = "See \u{13} HYPERLINK x \u{14}site\u{15} now\r\
                    a\u{7}b\u{7}\u{7}line\u{b}two\u{c}non\u{1e}stop\u{1}\ttab\r tail ";
        assert_eq!(
            paragraphs(text),
            vec![
                "See site now",
                "a\tb",
                "line\ntwo",
                "non-stop\ttab",
                " tail"
            ]
        );
        assert_eq!(paragraphs("\u{14}x\u{15}"), vec!["x"]);
        let many = "x\r".repeat(MAX_PARAGRAPHS + 3);
        assert_eq!(paragraphs(&many).len(), MAX_PARAGRAPHS);
    }

    #[test]
    fn pieces_pointing_past_the_stream_are_skipped() {
        let table = clx(&[(0, 4, PIECE_COMPRESSED | 0x00ff_0000), (4, 6, 0x00ff_0000)]);
        let mut word = fib(0, 0, 0, table.len() as u32);
        word.extend_from_slice(b"pad");
        let text = document_text(&word, |_| Some(table.clone())).unwrap();
        assert_eq!(text, "");
    }
}
