use std::path::Path;

use calamine::{open_workbook_auto, Cell, Data, DataRef, Reader, Sheets};

use super::{OfficeDoc, OfficeReader, OfficeSheet};
use crate::services::ServiceResult;

const MAX_ROWS: usize = 2000;
const MAX_COLS: usize = 64;
const MAX_SHEETS: usize = 24;

pub struct SpreadsheetReader;

impl OfficeReader for SpreadsheetReader {
    fn extensions(&self) -> &'static [&'static str] {
        &[
            "xlsx", "xlsm", "xltx", "xltm", "xls", "xlt", "xla", "xlsb", "ods", "ots",
        ]
    }

    fn read(&self, path: &Path) -> ServiceResult<OfficeDoc> {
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
struct Grid {
    rows: Vec<Vec<String>>,
    cut: bool,
}

impl Grid {
    fn put(&mut self, row: usize, col: usize, cell: &Data) -> bool {
        if row >= MAX_ROWS {
            self.cut = true;
            return false;
        }
        if col >= MAX_COLS {
            self.cut = true;
            return true;
        }
        let text = cell_text(cell);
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
