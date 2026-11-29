use std::path::Path;

use super::compound::cp1252;
use super::{OfficeDoc, OfficeReader, MAX_PARAGRAPHS};
use crate::services::ServiceResult;

const MAX_BYTES: u64 = 32 * 1024 * 1024;
const MAX_GROUPS: usize = 256;

const HIDDEN: &[&str] = &[
    "fonttbl",
    "colortbl",
    "stylesheet",
    "info",
    "pict",
    "object",
    "header",
    "headerl",
    "headerr",
    "headerf",
    "footer",
    "footerl",
    "footerr",
    "footerf",
    "footnote",
    "fldinst",
    "listtable",
    "listoverridetable",
    "revtbl",
    "rsidtbl",
    "generator",
    "themedata",
    "colorschememapping",
    "latentstyles",
    "datastore",
    "xmlnstbl",
    "pgdsctbl",
    "filetbl",
];

pub struct RtfReader;

impl OfficeReader for RtfReader {
    fn extensions(&self) -> &'static [&'static str] {
        &["rtf"]
    }

    fn read(&self, path: &Path) -> ServiceResult<OfficeDoc> {
        if std::fs::metadata(path)?.len() > MAX_BYTES {
            anyhow::bail!("this RTF file is too large to preview");
        }
        let data = std::fs::read(path)?;
        if !data.starts_with(b"{\\rtf") {
            anyhow::bail!("this is not an RTF document");
        }
        Ok(OfficeDoc::text("rtf", rtf_paragraphs(&data)))
    }
}

#[derive(Clone, Copy)]
struct Group {
    hidden: bool,
    skip_after_unicode: usize,
}

struct Parser<'a> {
    data: &'a [u8],
    at: usize,
    stack: Vec<Group>,
    group: Group,
    pending_skip: usize,
    text: String,
    out: Vec<String>,
}

impl<'a> Parser<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            at: 0,
            stack: Vec::new(),
            group: Group {
                hidden: false,
                skip_after_unicode: 1,
            },
            pending_skip: 0,
            text: String::new(),
            out: Vec::new(),
        }
    }

    fn emit(&mut self, c: char) {
        if self.pending_skip > 0 {
            self.pending_skip -= 1;
        } else if !self.group.hidden {
            self.text.push(c);
        }
    }

    fn paragraph(&mut self) {
        if !self.group.hidden {
            self.out.push(self.text.trim_end().to_string());
            self.text.clear();
        }
    }

    fn word(&mut self) -> (String, Option<i32>) {
        let start = self.at;
        while self.data.get(self.at).is_some_and(u8::is_ascii_alphabetic) {
            self.at += 1;
        }
        let name = String::from_utf8_lossy(&self.data[start..self.at]).into_owned();
        let num_start = self.at;
        if self.data.get(self.at) == Some(&b'-') {
            self.at += 1;
        }
        while self.data.get(self.at).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
        }
        let param = std::str::from_utf8(&self.data[num_start..self.at])
            .ok()
            .and_then(|n| n.parse::<i32>().ok());
        if self.data.get(self.at) == Some(&b' ') {
            self.at += 1;
        }
        (name, param)
    }

    fn control(&mut self, name: &str, param: Option<i32>) {
        match name {
            "par" | "sect" | "page" | "row" => self.paragraph(),
            "line" => self.emit('\n'),
            "tab" | "cell" => self.emit('\t'),
            "emdash" => self.emit('\u{2014}'),
            "endash" => self.emit('\u{2013}'),
            "bullet" => self.emit('\u{2022}'),
            "lquote" => self.emit('\u{2018}'),
            "rquote" => self.emit('\u{2019}'),
            "ldblquote" => self.emit('\u{201c}'),
            "rdblquote" => self.emit('\u{201d}'),
            "uc" => self.group.skip_after_unicode = param.unwrap_or(1).max(0) as usize,
            "u" => {
                let code = param.unwrap_or(0);
                let code = if code < 0 { code + 65536 } else { code } as u32;
                self.emit(char::from_u32(code).unwrap_or('\u{fffd}'));
                self.pending_skip = self.group.skip_after_unicode;
            }
            _ if HIDDEN.contains(&name) => self.group.hidden = true,
            _ => {}
        }
    }

    fn run(mut self) -> Vec<String> {
        while let Some(&b) = self.data.get(self.at) {
            self.at += 1;
            match b {
                b'{' => {
                    if self.stack.len() >= MAX_GROUPS {
                        break;
                    }
                    self.stack.push(self.group);
                    self.pending_skip = 0;
                }
                b'}' => {
                    if let Some(group) = self.stack.pop() {
                        self.group = group;
                    }
                    self.pending_skip = 0;
                }
                b'\\' => self.escape(),
                b'\r' | b'\n' => {}
                b => self.emit(cp1252(b)),
            }
            if self.out.len() >= MAX_PARAGRAPHS {
                return self.out;
            }
        }
        if !self.text.trim().is_empty() {
            self.group.hidden = false;
            self.paragraph();
        }
        self.out
    }

    fn escape(&mut self) {
        let Some(&next) = self.data.get(self.at) else {
            return;
        };
        match next {
            b'\'' => {
                let hex = self.data.get(self.at + 1..self.at + 3);
                self.at += 3;
                if let Some(byte) = hex
                    .and_then(|h| std::str::from_utf8(h).ok())
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
                {
                    self.emit(cp1252(byte));
                }
            }
            b'*' => {
                self.at += 1;
                self.group.hidden = true;
            }
            b'~' => {
                self.at += 1;
                self.emit('\u{a0}');
            }
            b'_' => {
                self.at += 1;
                self.emit('-');
            }
            b'\r' | b'\n' => {
                self.at += 1;
                self.paragraph();
            }
            c if c.is_ascii_alphabetic() => {
                let (name, param) = self.word();
                self.control(&name, param);
            }
            c => {
                self.at += 1;
                if matches!(c, b'\\' | b'{' | b'}') {
                    self.emit(c as char);
                }
            }
        }
    }
}

pub(super) fn rtf_paragraphs(data: &[u8]) -> Vec<String> {
    Parser::new(data).run()
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use super::*;
    use crate::office::read_office;

    fn text(rtf: &str) -> Vec<String> {
        rtf_paragraphs(rtf.as_bytes())
    }

    #[test]
    fn plain_paragraphs_drop_tables_of_fonts_and_styles() {
        let rtf = "{\\rtf1\\ansi{\\fonttbl{\\f0 Arial;}}{\\colortbl;\\red0;}\
                   {\\*\\generator Writer}\\f0\\fs24 Hello {\\b bold} world.\\par\n\
                   Second\\line line\\tab tabbed\\par}";
        assert_eq!(text(rtf), vec!["Hello bold world.", "Second\nline\ttabbed"]);
    }

    #[test]
    fn escapes_hex_and_unicode_are_decoded() {
        let rtf = "{\\rtf1 caf\\'e9 \\u8364? \\uc2\\u-3913 ab end \\{x\\}\\\\ \\~a\\_b\\-c\
                   \\emdash\\endash\\bullet\\lquote\\rquote\\ldblquote\\rdblquote\\'zz}";
        assert_eq!(
            text(rtf),
            vec![
                "caf\u{e9} \u{20ac} \u{f0b7} end {x}\\ \u{a0}a-bc\u{2014}\u{2013}\u{2022}\u{2018}\u{2019}\u{201c}\u{201d}"
            ]
        );
    }

    #[test]
    fn table_cells_rows_and_escaped_breaks_split_text() {
        let rtf = "{\\rtf1 a\\cell b\\cell\\row c\\\nd\\page e\\sect f}";
        assert_eq!(text(rtf), vec!["a\tb", "c", "d", "e", "f"]);
    }

    #[test]
    fn hidden_groups_hide_their_paragraphs_too() {
        let rtf = "{\\rtf1 {\\header head\\par}{\\pict 0a0b}{\\field{\\*\\fldinst HYPERLINK}{\\fldrslt link}} body}";
        assert_eq!(text(rtf), vec!["link body"]);
    }

    #[test]
    fn deep_nesting_and_huge_documents_stop_safely() {
        let deep = format!("{{\\rtf1 x{}", "{".repeat(MAX_GROUPS + 10));
        assert_eq!(text(&deep), vec!["x"]);
        let long = format!("{{\\rtf1 {}}}", "p\\par ".repeat(MAX_PARAGRAPHS + 5));
        assert_eq!(text(&long).len(), MAX_PARAGRAPHS);
        assert_eq!(text("{\\rtf1 tail\\"), vec!["tail"]);
    }

    #[test]
    fn reads_files_and_refuses_other_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.rtf");
        std::fs::write(&path, b"{\\rtf1 Hi\\par}").unwrap();
        let doc = read_office(&path).unwrap();
        assert_eq!(doc.kind, "rtf");
        assert_eq!(doc.paragraphs, vec!["Hi"]);
        std::fs::write(&path, b"plain").unwrap();
        let err = read_office(&path).unwrap_err().to_string();
        assert!(err.contains("not an RTF document"), "got: {err}");
    }

    #[test]
    fn huge_files_are_refused_before_reading() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.rtf");
        File::create(&path).unwrap().set_len(MAX_BYTES + 1).unwrap();
        let err = read_office(&path).unwrap_err().to_string();
        assert!(err.contains("too large"), "got: {err}");
    }
}
