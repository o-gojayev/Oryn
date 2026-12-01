use std::fs::File;
use std::path::Path;

use super::sheets::{Grid, MAX_COLS, MAX_ROWS, MAX_SHEETS};
use super::xml::{attr, decode_entities, read_entry, scan, Node};
use super::{OfficeDoc, OfficeReader, OfficeSheet};
use crate::services::ServiceResult;

const MAX_SPACES: usize = 64;

pub struct OdsReader;

impl OfficeReader for OdsReader {
    fn extensions(&self) -> &'static [&'static str] {
        &["ods", "ots"]
    }

    fn read(&self, path: &Path) -> ServiceResult<OfficeDoc> {
        let file = File::open(path)?;
        let mut zip = zip::ZipArchive::new(file)
            .map_err(|e| anyhow::anyhow!("this spreadsheet can't be read: {e}"))?;
        let xml = read_entry(&mut zip, "content.xml")
            .ok_or_else(|| anyhow::anyhow!("content.xml is missing or too large"))?;
        let (sheets, truncated) = ods_sheets(&xml);
        Ok(OfficeDoc {
            kind: "sheet".into(),
            paragraphs: Vec::new(),
            sheets,
            truncated,
        })
    }
}

fn repeat(attrs: &str, key: &str) -> usize {
    attr(attrs, key)
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1)
}

#[derive(Default)]
struct Table {
    name: String,
    grid: Grid,
    row: usize,
    row_repeat: usize,
    col: usize,
    cells: Vec<(usize, String)>,
}

impl Table {
    fn open_row(&mut self, attrs: &str) {
        self.row_repeat = repeat(attrs, "table:number-rows-repeated");
        self.col = 0;
        self.cells.clear();
    }

    fn close_row(&mut self) {
        if !self.cells.is_empty() {
            let copies = self.row_repeat.min(MAX_ROWS.saturating_sub(self.row) + 1);
            for row in self.row..self.row + copies {
                for (col, text) in &self.cells {
                    self.grid.put_text(row, *col, text.clone());
                }
            }
        }
        self.row = self.row.saturating_add(self.row_repeat);
    }

    fn close_cell(&mut self, repeat: usize, text: &str) {
        let text = text.trim_end().to_string();
        if !text.is_empty() {
            let copies = repeat.min(MAX_COLS.saturating_sub(self.col) + 1);
            for col in self.col..self.col + copies {
                self.cells.push((col, text.clone()));
            }
        }
        self.col = self.col.saturating_add(repeat);
    }

    fn finish(self) -> OfficeSheet {
        OfficeSheet {
            name: self.name,
            rows: self.grid.rows,
            truncated: self.grid.cut,
        }
    }
}

fn is_cell(name: &str) -> bool {
    name == "table:table-cell" || name == "table:covered-table-cell"
}

pub(super) fn ods_sheets(xml: &str) -> (Vec<OfficeSheet>, bool) {
    let mut sheets = Vec::new();
    let mut truncated = false;
    let mut table: Option<Table> = None;
    let mut cell: Option<(usize, String)> = None;
    let mut paragraphs = 0usize;
    let mut skip = 0usize;

    for node in scan(xml) {
        match node {
            Node::Open("office:annotation", _) => skip += 1,
            Node::Close("office:annotation") => skip = skip.saturating_sub(1),
            _ if skip > 0 => {}
            Node::Open("table:table", attrs) => {
                table = Some(Table {
                    name: attr(attrs, "table:name")
                        .map(decode_entities)
                        .unwrap_or_default(),
                    ..Table::default()
                });
            }
            Node::Close("table:table") => {
                if let Some(done) = table.take() {
                    truncated |= done.grid.cut;
                    if sheets.len() < MAX_SHEETS {
                        sheets.push(done.finish());
                    } else {
                        truncated = true;
                    }
                }
            }
            Node::Open("table:table-row", attrs) => {
                if let Some(t) = table.as_mut() {
                    t.open_row(attrs);
                }
            }
            Node::Empty("table:table-row", attrs) => {
                if let Some(t) = table.as_mut() {
                    t.open_row(attrs);
                    t.close_row();
                }
            }
            Node::Close("table:table-row") => {
                if let Some(t) = table.as_mut() {
                    t.close_row();
                }
            }
            Node::Open(name, attrs) if is_cell(name) => {
                cell = Some((
                    repeat(attrs, "table:number-columns-repeated"),
                    String::new(),
                ));
                paragraphs = 0;
            }
            Node::Empty(name, attrs) if is_cell(name) => {
                if let Some(t) = table.as_mut() {
                    t.close_cell(repeat(attrs, "table:number-columns-repeated"), "");
                }
            }
            Node::Close(name) if is_cell(name) => {
                if let (Some(t), Some((repeat, text))) = (table.as_mut(), cell.take()) {
                    t.close_cell(repeat, &text);
                }
            }
            Node::Open("text:p", _) | Node::Empty("text:p", _) => {
                if let Some((_, text)) = cell.as_mut() {
                    if paragraphs > 0 {
                        text.push('\n');
                    }
                    paragraphs += 1;
                }
            }
            Node::Empty("text:s", attrs) => {
                if let Some((_, text)) = cell.as_mut() {
                    let count = attr(attrs, "text:c")
                        .and_then(|c| c.parse::<usize>().ok())
                        .unwrap_or(1);
                    text.push_str(&" ".repeat(count.min(MAX_SPACES)));
                }
            }
            Node::Empty("text:tab", _) => {
                if let Some((_, text)) = cell.as_mut() {
                    text.push('\t');
                }
            }
            Node::Empty("text:line-break", _) => {
                if let Some((_, text)) = cell.as_mut() {
                    text.push('\n');
                }
            }
            Node::Text(t) => {
                if let Some((_, text)) = cell.as_mut() {
                    text.push_str(&decode_entities(t));
                }
            }
            _ => {}
        }
    }

    (sheets, truncated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::office::read_office;

    fn sheet(rows: &str) -> String {
        format!("<table:table table:name=\"S &amp; T\">{rows}</table:table>")
    }

    #[test]
    fn cells_keep_their_shown_text_spaces_and_lines() {
        let xml = sheet(
            "<table:table-row><table:table-cell office:value-type=\"date\" office:date-value=\"2024-03-01\">\
             <text:p>01/03/24</text:p></table:table-cell><table:table-cell/>\
             <table:table-cell><text:p>a<text:s text:c=\"2\"/>b<text:s/>c<text:tab/>d</text:p>\
             <text:p>two<text:line-break/>three &amp; <text:span>four</text:span></text:p>\
             <office:annotation><text:p>note</text:p></office:annotation></table:table-cell>\
             <table:covered-table-cell/></table:table-row>\
             <table:table-row><table:table-cell><text:p/><text:p>after</text:p></table:table-cell></table:table-row>",
        );
        let (sheets, truncated) = ods_sheets(&xml);
        assert!(!truncated);
        assert_eq!(sheets[0].name, "S & T");
        assert_eq!(
            sheets[0].rows,
            vec![
                vec!["01/03/24", "", "a  b c\td\ntwo\nthree & four"],
                vec!["\nafter"]
            ]
        );
    }

    #[test]
    fn huge_repeats_are_cut_without_being_expanded() {
        let xml = sheet(
            "<table:table-row table:number-rows-repeated=\"1048570\">\
             <table:table-cell table:number-columns-repeated=\"16384\"/></table:table-row>\
             <table:table-row table:number-rows-repeated=\"1000000\">\
             <table:table-cell table:number-columns-repeated=\"16000\"><text:p>x</text:p></table:table-cell>\
             </table:table-row>\
             <table:table-row table:number-rows-repeated=\"9\"/>",
        );
        let (sheets, truncated) = ods_sheets(&xml);
        assert!(truncated);
        assert!(sheets[0].truncated);
        assert!(sheets[0].rows.is_empty());
        let xml = sheet(
            "<table:table-row table:number-rows-repeated=\"3\">\
             <table:table-cell/><table:table-cell table:number-columns-repeated=\"100\"><text:p>y</text:p></table:table-cell>\
             </table:table-row>",
        );
        let (sheets, truncated) = ods_sheets(&xml);
        assert!(truncated);
        assert_eq!(sheets[0].rows.len(), 3);
        assert_eq!(sheets[0].rows[2].len(), MAX_COLS);
        assert_eq!(sheets[0].rows[2][1], "y");
        let tall = sheet(&format!(
            "<table:table-row table:number-rows-repeated=\"{}\"><table:table-cell><text:p>z</text:p></table:table-cell></table:table-row>",
            MAX_ROWS * 10
        ));
        let (sheets, _) = ods_sheets(&tall);
        assert_eq!(sheets[0].rows.len(), MAX_ROWS);
    }

    #[test]
    fn stray_rows_and_cells_outside_a_table_are_ignored() {
        let xml = "<table:table-row><table:table-cell><text:p>x</text:p></table:table-cell></table:table-row>\
                   <table:table-row/><table:table-cell/></table:table>";
        assert_eq!(ods_sheets(xml), (Vec::new(), false));
    }

    #[test]
    fn many_sheets_stop_at_the_sheet_limit() {
        let xml = sheet("").repeat(MAX_SHEETS + 2);
        let (sheets, truncated) = ods_sheets(&xml);
        assert_eq!(sheets.len(), MAX_SHEETS);
        assert!(truncated);
    }

    #[test]
    fn broken_files_explain_what_is_wrong() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.ods");
        std::fs::write(&path, b"nope").unwrap();
        let err = read_office(&path).unwrap_err().to_string();
        assert!(err.contains("this spreadsheet can't be read"), "got: {err}");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        zip.start_file("mimetype", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.finish().unwrap();
        let err = read_office(&path).unwrap_err().to_string();
        assert!(err.contains("content.xml"), "got: {err}");
    }
}
