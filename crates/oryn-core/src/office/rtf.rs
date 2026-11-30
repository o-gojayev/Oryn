use std::path::Path;

use encoding_rs::Encoding;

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
    encoding: &'static Encoding,
    raw: Vec<u8>,
    high: Option<u32>,
}

fn code_page(number: Option<i32>) -> &'static Encoding {
    let label = match number {
        Some(874) => "windows-874",
        Some(932) => "shift_jis",
        Some(936) => "gbk",
        Some(949) => "euc-kr",
        Some(950) => "big5",
        Some(n @ 1250..=1258) => return windows(n),
        Some(10000) => "macintosh",
        Some(20866) => "koi8-r",
        Some(65001) => "utf-8",
        _ => "windows-1252",
    };
    Encoding::for_label(label.as_bytes()).unwrap_or(encoding_rs::WINDOWS_1252)
}

fn windows(number: i32) -> &'static Encoding {
    Encoding::for_label(format!("windows-{number}").as_bytes()).unwrap_or(encoding_rs::WINDOWS_1252)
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
            encoding: encoding_rs::WINDOWS_1252,
            raw: Vec::new(),
            high: None,
        }
    }

    fn byte(&mut self, b: u8) {
        if self.pending_skip > 0 {
            self.pending_skip -= 1;
        } else if !self.group.hidden {
            let high = self.high.take();
            self.orphan(high);
            self.raw.push(b);
        }
    }

    fn flush(&mut self) {
        if !self.raw.is_empty() {
            let (text, _) = self.encoding.decode_without_bom_handling(&self.raw);
            self.text.push_str(&text);
            self.raw.clear();
        }
    }

    fn emit(&mut self, c: char) {
        self.flush();
        if self.pending_skip > 0 {
            self.pending_skip -= 1;
        } else if !self.group.hidden {
            let high = self.high.take();
            self.orphan(high);
            self.text.push(c);
        }
    }

    fn paragraph(&mut self) {
        self.flush();
        let high = self.high.take();
        self.orphan(high);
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

    fn unicode(&mut self, code: u32) {
        let pending = self.high.take();
        match (pending, code) {
            (Some(high), 0xdc00..=0xdfff) => {
                let joined = 0x10000 + ((high - 0xd800) << 10) + (code - 0xdc00);
                self.emit(char::from_u32(joined).unwrap_or('\u{fffd}'));
            }
            (_, 0xd800..=0xdbff) => {
                self.orphan(pending);
                self.high = Some(code);
            }
            _ => {
                self.orphan(pending);
                self.emit(char::from_u32(code).unwrap_or('\u{fffd}'));
            }
        }
        self.pending_skip = self.group.skip_after_unicode;
    }

    fn orphan(&mut self, high: Option<u32>) {
        if high.is_some() && !self.group.hidden {
            self.flush();
            self.text.push('\u{fffd}');
        }
    }

    fn control(&mut self, name: &str, param: Option<i32>) {
        self.flush();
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
                self.unicode(if code < 0 { code + 65536 } else { code } as u32);
            }
            "ansicpg" => self.encoding = code_page(param),
            "bin" => self.at = self.at.saturating_add(param.unwrap_or(0).max(0) as usize),
            _ if HIDDEN.contains(&name) => self.group.hidden = true,
            _ => {}
        }
    }

    fn run(mut self) -> Vec<String> {
        while let Some(&b) = self.data.get(self.at) {
            self.at += 1;
            match b {
                b'{' => {
                    self.flush();
                    if self.stack.len() >= MAX_GROUPS {
                        break;
                    }
                    self.stack.push(self.group);
                    self.pending_skip = 0;
                }
                b'}' => {
                    self.flush();
                    if let Some(group) = self.stack.pop() {
                        self.group = group;
                    }
                    self.pending_skip = 0;
                }
                b'\\' => self.escape(),
                b'\r' | b'\n' => {}
                b => self.byte(b),
            }
            if self.out.len() >= MAX_PARAGRAPHS {
                return self.out;
            }
        }
        self.flush();
        let high = self.high.take();
        self.orphan(high);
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
                    self.byte(byte);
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
    fn code_pages_surrogate_pairs_and_binary_data_are_handled() {
        let rtf = "{\\rtf1\\ansi\\ansicpg1251 \\'cf\\'f0\\'e8\\'e2\\'e5\\'f2 \\u-10179?\\u-8704? ok\\bin3 a}b end}";
        assert_eq!(
            text(rtf),
            vec!["\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442} \u{1f600} ok end"]
        );
        let rtf = "{\\rtf1\\ansicpg932 \\'93\\'fa\\'96\\'7b}";
        assert_eq!(text(rtf), vec!["\u{65e5}\u{672c}"]);
        let rtf = "{\\rtf1\\ansicpg950 \\'a4\\'a4 \\u-10179?x}";
        assert_eq!(text(rtf), vec!["\u{4e2d} \u{fffd}x"]);
        let rtf = "{\\rtf1\\uc0\\u-10179x\\u-8704 \\u-10179\\u-10179\\u-8704 \\u-10179\\u65 end}";
        assert_eq!(
            text(rtf),
            vec!["\u{fffd}x\u{fffd}\u{fffd}\u{1f600}\u{fffd}Aend"]
        );
        for page in [874, 936, 949, 10000, 20866, 65001, 1] {
            assert!(!code_page(Some(page)).name().is_empty());
        }
    }

    #[test]
    fn lone_high_surrogates_at_breaks_and_the_end_become_replacements() {
        let rtf = "{\\rtf1\\uc0\\u-10179\\par\\u-8704}";
        assert_eq!(text(rtf), vec!["\u{fffd}", "\u{fffd}"]);
        assert_eq!(text("{\\rtf1\\uc0 a\\u-10179}"), vec!["a\u{fffd}"]);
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
