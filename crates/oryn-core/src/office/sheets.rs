use std::path::Path;

use calamine::{open_workbook_auto, Data, Reader};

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
        let ranges: Vec<_> = names
            .into_iter()
            .take(MAX_SHEETS)
            .filter_map(|name| book.worksheet_range(&name).ok().map(|r| (name, r)))
            .collect();
        for (name, range) in ranges {
            let (height, width) = range.get_size();
            let cut = width > MAX_COLS || height > MAX_ROWS;
            truncated |= cut;
            let rows = range
                .rows()
                .take(MAX_ROWS)
                .map(|row| {
                    let mut cells: Vec<String> = row.iter().take(MAX_COLS).map(cell_text).collect();
                    while cells.last().is_some_and(|c| c.is_empty()) {
                        cells.pop();
                    }
                    cells
                })
                .collect();
            sheets.push(OfficeSheet {
                name,
                rows,
                truncated: cut,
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
