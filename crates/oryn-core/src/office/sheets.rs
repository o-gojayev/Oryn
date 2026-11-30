use std::path::Path;

use calamine::{open_workbook_auto, Cell, Data, DataRef, Reader, Sheets};

use super::compound::{sniff, u16_at, u32_at, Compound};
use super::{OdsReader, OfficeDoc, OfficeReader, OfficeSheet};
use crate::services::ServiceResult;

pub(super) const MAX_ROWS: usize = 2000;
pub(super) const MAX_COLS: usize = 64;
pub(super) const MAX_SHEETS: usize = 24;
const MAX_CELLS: usize = 4_000_000;
const COMPOUND: [u8; 4] = [0xd0, 0xcf, 0x11, 0xe0];
const BOF: u16 = 0x0809;
const EOF: u16 = 0x000a;
const MULRK: u16 = 0x00bd;
const MULBLANK: u16 = 0x00be;
const DIMENSIONS: u16 = 0x0200;
const CELLS: &[u16] = &[
    0x0006, MULRK, MULBLANK, 0x00d6, 0x00fd, 0x0201, 0x0203, 0x0204, 0x0205, 0x027e,
];

pub struct SpreadsheetReader;

impl OfficeReader for SpreadsheetReader {
    fn extensions(&self) -> &'static [&'static str] {
        &["xlsx", "xlsm", "xltx", "xltm", "xls", "xlt", "xla", "xlsb"]
    }

    fn read(&self, path: &Path) -> ServiceResult<OfficeDoc> {
        let head = sniff(path);
        if head.starts_with(b"PK") && is_open_document(path) {
            return OdsReader.read(path);
        }
        if head.starts_with(&COMPOUND) && xls_cells(path).is_some_and(|n| n > MAX_CELLS) {
            anyhow::bail!("this spreadsheet is too large to preview");
        }

        let mut book = open_workbook_auto(path)
            .map_err(|e| anyhow::anyhow!("this spreadsheet can't be read: {e}"))?;
        let names = book.sheet_names();
        let mut truncated = names.len() > MAX_SHEETS;
        let mut sheets = Vec::new();
        for name in names.into_iter().take(MAX_SHEETS) {
            let Some(grid) = sheet_grid(&mut book, &name) else {
                continue;
            };
            truncated |= grid.cut;
            sheets.push(OfficeSheet {
                name,
                rows: grid.rows,
                truncated: grid.cut,
            });
        }
        Ok(OfficeDoc {
            kind: "sheet".into(),
            paragraphs: Vec::new(),
            sheets,
            truncated,
        })
    }
}

#[derive(Default)]
pub(super) struct Grid {
    pub(super) rows: Vec<Vec<String>>,
    pub(super) cut: bool,
}

impl Grid {
    fn put(&mut self, row: usize, col: usize, cell: &Data) -> bool {
        self.put_text(row, col, cell_text(cell))
    }

    pub(super) fn put_text(&mut self, row: usize, col: usize, text: String) -> bool {
        if row >= MAX_ROWS {
            self.cut = true;
            return false;
        }
        if col >= MAX_COLS {
            self.cut = true;
            return true;
        }
        if text.is_empty() {
            return true;
        }
        if self.rows.len() <= row {
            self.rows.resize_with(row + 1, Vec::new);
        }
        let cells = &mut self.rows[row];
        if cells.len() <= col {
            cells.resize(col + 1, String::new());
        }
        cells[col] = text;
        true
    }

    fn drain<'a, E>(
        mut self,
        start: (u32, u32),
        mut next: impl FnMut() -> Result<Option<Cell<DataRef<'a>>>, E>,
    ) -> Self {
        while let Ok(Some(cell)) = next() {
            let (row, col) = cell.get_position();
            let value = Data::from(cell.get_value().clone());
            let row = row.saturating_sub(start.0) as usize;
            let col = col.saturating_sub(start.1) as usize;
            if !self.put(row, col, &value) {
                break;
            }
        }
        self
    }
}

fn sheet_grid<R: std::io::Read + std::io::Seek>(book: &mut Sheets<R>, name: &str) -> Option<Grid> {
    match book {
        Sheets::Xlsx(xlsx) => {
            let mut cells = xlsx.worksheet_cells_reader(name).ok()?;
            let start = cells.dimensions().start;
            Some(Grid::default().drain(start, || cells.next_cell()))
        }
        Sheets::Xlsb(xlsb) => {
            let mut cells = xlsb.worksheet_cells_reader(name).ok()?;
            let start = cells.dimensions().start;
            Some(Grid::default().drain(start, || cells.next_cell()))
        }
        other => {
            let range = other.worksheet_range(name).ok()?;
            let mut grid = Grid::default();
            'rows: for (r, row) in range.rows().enumerate() {
                for (c, cell) in row.iter().take(MAX_COLS + 1).enumerate() {
                    if !grid.put(r, c, cell) {
                        break 'rows;
                    }
                }
            }
            Some(grid)
        }
    }
}

#[derive(Clone, Copy)]
struct Extent {
    rows: (u16, u16),
    cols: (u16, u16),
}

impl Extent {
    fn grow(this: Option<Self>, row: u16, first: u16, last: u16) -> Self {
        let (first, last) = (first.min(last), first.max(last));
        match this {
            None => Self {
                rows: (row, row),
                cols: (first, last),
            },
            Some(e) => Self {
                rows: (e.rows.0.min(row), e.rows.1.max(row)),
                cols: (e.cols.0.min(first), e.cols.1.max(last)),
            },
        }
    }

    fn area(this: Option<Self>) -> usize {
        this.map_or(0, |e| {
            ((e.rows.1 - e.rows.0) as usize + 1).saturating_mul((e.cols.1 - e.cols.0) as usize + 1)
        })
    }
}

fn is_open_document(path: &Path) -> bool {
    std::fs::File::open(path)
        .ok()
        .and_then(|f| zip::ZipArchive::new(f).ok())
        .is_some_and(|zip| {
            zip.index_for_name("content.xml").is_some()
                && zip.index_for_name("[Content_Types].xml").is_none()
        })
}

fn xls_cells(path: &Path) -> Option<usize> {
    let mut file = Compound::open(path).ok()?;
    for name in ["Workbook", "Book"] {
        if file.has(name) {
            return Some(file.stream(name).map_or(usize::MAX, |s| biff_cells(&s)));
        }
    }
    None
}

fn dimensions(body: &[u8]) -> Option<(u32, u32, u16, u16)> {
    if body.len() >= 14 {
        Some((
            u32_at(body, 0)?,
            u32_at(body, 4)?,
            u16_at(body, 8)?,
            u16_at(body, 10)?,
        ))
    } else {
        Some((
            u16_at(body, 0)? as u32,
            u16_at(body, 2)? as u32,
            u16_at(body, 4)?,
            u16_at(body, 6)?,
        ))
    }
}

fn biff_cells(stream: &[u8]) -> usize {
    let mut total = 0usize;
    let mut extent = None;
    let mut at = 0usize;
    while let (Some(kind), Some(len)) = (u16_at(stream, at), u16_at(stream, at + 2)) {
        let body = stream.get(at + 4..at + 4 + len as usize).unwrap_or(&[]);
        match kind {
            BOF | EOF => total = total.saturating_add(Extent::area(extent.take())),
            DIMENSIONS => {
                let reserved = dimensions(body).map_or(0, |(top, bottom, left, right)| {
                    (bottom.saturating_sub(top) as usize)
                        .saturating_mul(right.saturating_sub(left) as usize)
                });
                total = total.saturating_add(reserved);
            }
            k if CELLS.contains(&k) => {
                if let (Some(row), Some(first)) = (u16_at(body, 0), u16_at(body, 2)) {
                    let last = match k {
                        MULRK | MULBLANK => u16_at(body, body.len() - 2).unwrap_or(first),
                        _ => first,
                    };
                    extent = Some(Extent::grow(extent, row, first, last));
                }
            }
            _ => {}
        }
        at += 4 + len as usize;
    }
    total.saturating_add(Extent::area(extent))
}

pub(super) fn cell_text(cell: &Data) -> String {
    match cell {
        Data::DateTime(dt) if dt.is_duration() => dt
            .as_duration()
            .map(|d| {
                let secs = d.num_seconds();
                format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
            })
            .unwrap_or_default(),
        Data::DateTime(dt) => dt
            .as_datetime()
            .map(|t| {
                if t.time() == chrono::NaiveTime::MIN {
                    t.format("%Y-%m-%d").to_string()
                } else {
                    t.format("%Y-%m-%d %H:%M:%S").to_string()
                }
            })
            .unwrap_or_else(|| dt.to_string()),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::Write;

    use calamine::{ExcelDateTime, ExcelDateTimeType};

    use super::*;
    use crate::office::read_office;

    fn ods(dir: &tempfile::TempDir, tables: &str) -> std::path::PathBuf {
        let path = dir.path().join("book.ods");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.start_file("mimetype", options).unwrap();
        zip.write_all(b"application/vnd.oasis.opendocument.spreadsheet")
            .unwrap();
        zip.start_file("META-INF/manifest.xml", options).unwrap();
        zip.write_all(b"<manifest:manifest/>").unwrap();
        zip.start_file("content.xml", options).unwrap();
        write!(
            zip,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
             <office:document-content \
             xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
             xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
             xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\">\
             <office:body><office:spreadsheet>{tables}</office:spreadsheet></office:body>\
             </office:document-content>"
        )
        .unwrap();
        zip.finish().unwrap();
        path
    }

    fn row(cells: &[&str]) -> String {
        let cells: String = cells
            .iter()
            .map(|c| {
                if c.is_empty() {
                    "<table:table-cell/>".to_string()
                } else {
                    format!(
                        "<table:table-cell office:value-type=\"string\"><text:p>{c}</text:p></table:table-cell>"
                    )
                }
            })
            .collect();
        format!("<table:table-row>{cells}</table:table-row>")
    }

    #[test]
    fn ods_sheets_are_read_by_name_with_their_rows() {
        let dir = tempfile::tempdir().unwrap();
        let tables = format!(
            "<table:table table:name=\"Budget\">{}{}</table:table>\
             <table:table table:name=\"Notes\">{}</table:table>",
            row(&["Item", "Cost", "Note"]),
            row(&["Tea", "4"]),
            row(&["ok"]),
        );
        let doc = read_office(ods(&dir, &tables)).unwrap();
        assert_eq!(doc.kind, "sheet");
        assert!(!doc.truncated);
        assert_eq!(doc.sheets.len(), 2);
        assert_eq!(doc.sheets[0].name, "Budget");
        assert_eq!(
            doc.sheets[0].rows,
            vec![vec!["Item", "Cost", "Note"], vec!["Tea", "4"]]
        );
        assert_eq!(doc.sheets[1].rows, vec![vec!["ok"]]);
    }

    #[test]
    fn wide_sheets_are_cut_and_marked() {
        let dir = tempfile::tempdir().unwrap();
        let wide: Vec<String> = (0..MAX_COLS + 3).map(|i| format!("c{i}")).collect();
        let wide: Vec<&str> = wide.iter().map(String::as_str).collect();
        let tables = format!("<table:table table:name=\"W\">{}</table:table>", row(&wide));
        let doc = read_office(ods(&dir, &tables)).unwrap();
        assert!(doc.truncated);
        assert!(doc.sheets[0].truncated);
        assert_eq!(doc.sheets[0].rows[0].len(), MAX_COLS);
    }

    fn xlsx(dir: &tempfile::TempDir, cells: &str) -> std::path::PathBuf {
        let path = dir.path().join("book.xlsx");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
        let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let parts = [
            (
                "[Content_Types].xml".to_string(),
                "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>"
                    .to_string(),
            ),
            (
                "_rels/.rels".into(),
                format!(
                    "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
                     <Relationship Id=\"rId1\" Type=\"{rel}/officeDocument\" Target=\"xl/workbook.xml\"/>\
                     </Relationships>"
                ),
            ),
            (
                "xl/workbook.xml".into(),
                format!(
                    "<workbook xmlns=\"{main}\" xmlns:r=\"{rel}\"><sheets>\
                     <sheet name=\"Big\" sheetId=\"1\" r:id=\"rId1\"/>\
                     <sheet name=\"Gone\" sheetId=\"2\" r:id=\"rId2\"/>\
                     </sheets></workbook>"
                ),
            ),
            (
                "xl/_rels/workbook.xml.rels".into(),
                format!(
                    "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
                     <Relationship Id=\"rId1\" Type=\"{rel}/worksheet\" Target=\"worksheets/sheet1.xml\"/>\
                     <Relationship Id=\"rId2\" Type=\"{rel}/worksheet\" Target=\"worksheets/sheet2.xml\"/>\
                     </Relationships>"
                ),
            ),
            (
                "xl/worksheets/sheet1.xml".into(),
                format!(
                    "<worksheet xmlns=\"{main}\"><dimension ref=\"A1:XFD1048576\"/>\
                     <sheetData>{cells}</sheetData></worksheet>"
                ),
            ),
        ];
        for (name, body) in parts {
            zip.start_file(name, options).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    fn cell(at: &str, text: &str) -> String {
        format!("<c r=\"{at}\" t=\"inlineStr\"><is><t>{text}</t></is></c>")
    }

    #[test]
    fn huge_xlsx_extents_are_streamed_and_cut_without_filling_the_gaps() {
        let dir = tempfile::tempdir().unwrap();
        let cells = format!(
            "<row r=\"1\">{}{}{}</row><row r=\"3\">{}</row><row r=\"1048576\">{}</row>",
            cell("A1", "Name"),
            cell("C1", "Total"),
            cell("XFD1", "Far right"),
            cell("B3", "x"),
            cell("XFD1048576", "Corner"),
        );
        let doc = read_office(xlsx(&dir, &cells)).unwrap();
        assert!(doc.truncated);
        assert_eq!(doc.sheets.len(), 1);
        assert_eq!(doc.sheets[0].name, "Big");
        assert!(doc.sheets[0].truncated);
        assert_eq!(
            doc.sheets[0].rows,
            vec![vec!["Name", "", "Total"], vec![], vec!["", "x"]]
        );
    }

    fn biff(kind: u16, body: &[u8]) -> Vec<u8> {
        let mut out = kind.to_le_bytes().to_vec();
        out.extend_from_slice(&(body.len() as u16).to_le_bytes());
        out.extend_from_slice(body);
        out
    }

    fn number(row: u16, col: u16) -> Vec<u8> {
        let body = [row.to_le_bytes(), col.to_le_bytes(), [0, 0]].concat();
        biff(0x0203, &[body, vec![0; 8]].concat())
    }

    #[test]
    fn xls_cell_extents_are_measured_per_sheet() {
        let mulrk = biff(
            MULRK,
            &[
                3u16.to_le_bytes(),
                2u16.to_le_bytes(),
                [0; 2],
                [0; 2],
                [0; 2],
                9u16.to_le_bytes(),
            ]
            .concat(),
        );
        let stream = [
            biff(BOF, &[0; 4]),
            number(0, 0),
            mulrk,
            biff(EOF, &[]),
            biff(BOF, &[0; 4]),
            number(10, 1),
            number(11, 1),
            biff(0x0203, &[1]),
            biff(0x0042, &[0; 2]),
            biff(EOF, &[]),
            number(0, 0),
            vec![0x03, 0x02, 0xff],
        ]
        .concat();
        assert_eq!(biff_cells(&stream), 4 * 10 + 2 + 1);
        assert_eq!(Extent::area(Some(Extent::grow(None, 0, 7, 3))), 5);
    }

    #[test]
    fn declared_xls_dimensions_count_toward_the_limit() {
        let biff8 = [0u32.to_le_bytes(), 65536u32.to_le_bytes()].concat();
        let biff8 = [
            biff8,
            0u16.to_le_bytes().to_vec(),
            256u16.to_le_bytes().to_vec(),
            vec![0; 2],
        ]
        .concat();
        assert_eq!(biff_cells(&biff(DIMENSIONS, &biff8)), 65536 * 256);
        let biff5 = [2u16, 12, 1, 4, 0].map(u16::to_le_bytes).concat();
        assert_eq!(biff_cells(&biff(DIMENSIONS, &biff5)), 30);
        let backwards = [9u16, 2, 4, 1, 0].map(u16::to_le_bytes).concat();
        assert_eq!(biff_cells(&biff(DIMENSIONS, &backwards)), 0);
        assert_eq!(biff_cells(&biff(DIMENSIONS, &[1])), 0);
    }

    #[test]
    fn open_document_sheets_with_other_names_use_the_ods_reader() {
        let dir = tempfile::tempdir().unwrap();
        let ods = ods(&dir, "<table:table table:name=\"T\"><table:table-row><table:table-cell><text:p>v</text:p></table:table-cell></table:table-row></table:table>");
        let renamed = dir.path().join("book.xltx");
        std::fs::rename(&ods, &renamed).unwrap();
        let doc = read_office(&renamed).unwrap();
        assert_eq!(doc.sheets[0].rows, vec![vec!["v"]]);
    }

    #[test]
    fn xls_files_with_huge_extents_are_refused_before_loading() {
        use crate::office::compound::tests::compound_file;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.xls");
        let stream = [
            biff(BOF, &[0; 4]),
            number(0, 0),
            number(65535, 255),
            biff(EOF, &[]),
        ]
        .concat();
        compound_file(&path, &[("Workbook", &stream)]);
        let err = read_office(&path).unwrap_err().to_string();
        assert_eq!(err, "this spreadsheet is too large to preview");
        compound_file(
            &path,
            &[("Book", &[biff(BOF, &[0; 4]), number(0, 0)].concat())],
        );
        assert!(read_office(&path).unwrap().sheets.is_empty());
        compound_file(&path, &[("Other", b"x")]);
        assert!(read_office(&path).is_err());
        let mut huge = vec![0u8; 64 * 1024 * 1024 + 1];
        huge[..4].copy_from_slice(&biff(BOF, &[])[..4]);
        compound_file(&path, &[("Workbook", &huge)]);
        let err = read_office(&path).unwrap_err().to_string();
        assert_eq!(err, "this spreadsheet is too large to preview");
    }

    #[test]
    fn files_that_are_not_spreadsheets_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.xls");
        std::fs::write(&path, b"nope").unwrap();
        let err = read_office(&path).unwrap_err().to_string();
        assert!(err.contains("this spreadsheet can't be read"), "got: {err}");
    }

    #[test]
    fn cells_show_dates_times_and_durations_readably() {
        let date = Data::DateTime(ExcelDateTime::new(
            45000.0,
            ExcelDateTimeType::DateTime,
            false,
        ));
        assert_eq!(cell_text(&date), "2023-03-15");
        let stamp = Data::DateTime(ExcelDateTime::new(
            45000.5,
            ExcelDateTimeType::DateTime,
            false,
        ));
        assert_eq!(cell_text(&stamp), "2023-03-15 12:00:00");
        let span = Data::DateTime(ExcelDateTime::new(1.5, ExcelDateTimeType::TimeDelta, false));
        assert_eq!(cell_text(&span), "36:00:00");
        assert_eq!(cell_text(&Data::Float(2.5)), "2.5");
        assert_eq!(cell_text(&Data::Empty), "");
    }

    #[test]
    fn dates_outside_the_calendar_fall_back_to_the_raw_number() {
        let odd = Data::DateTime(ExcelDateTime::new(1e12, ExcelDateTimeType::DateTime, false));
        assert_eq!(cell_text(&odd), "1000000000000");
    }
}
