//! Loader for CSV, TSV and spreadsheet files (Excel and others).

use std::io::{Read, Seek};
use std::path::Path;

use calamine::{Data, Reader};

use crate::document::{Block, Document, Page, Table, table_truncated};

use super::text::decode;
use super::{LoadError, Progress};

/// Rows read when showing a large sheet first.
const HEAD_ROWS: u32 = 200;

/// Read CSV / TSV as a table. The text encoding is detected automatically, as for text.
pub fn load_delimited(path: &Path, delimiter: u8) -> Result<Document, LoadError> {
    let bytes = std::fs::read(path)?;
    Ok(delimited_from_bytes(&bytes, delimiter))
}

pub fn delimited_from_bytes(bytes: &[u8], delimiter: u8) -> Document {
    let (text, encoding) = decode(bytes);
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes());
    // Reuse one container per row; cells are appended to the table's single string
    let mut table = Table::default();
    let mut record = csv::StringRecord::new();
    let mut blocks = Vec::new();
    // Broken rows are not skipped; reading stops there
    while let Ok(true) = reader.read_record(&mut record) {
        if !table.push_row(record.iter()) {
            blocks.push(Block::Paragraph(table_truncated().into()));
            break;
        }
    }
    table.shrink_to_fit();
    blocks.insert(0, Block::Table(table));
    Document {
        pages: vec![Page {
            title: None,
            blocks,
        }],
        encoding: Some(encoding.name()),
        images: Vec::new(),
        math: Vec::new(),
    }
}

/// Kind of spreadsheet file.
#[derive(Debug, Clone, Copy)]
pub enum Workbook {
    /// .xlsx / .xlsm
    Xlsx,
    /// Legacy .xls
    Xls,
}

/// Read a workbook, one page per sheet.
///
/// Each sheet is passed to `progress` as it is read. For .xlsx, the start of the first sheet is read and shown first.
pub fn load_workbook(
    path: &Path,
    kind: Workbook,
    progress: Progress,
) -> Result<Document, LoadError> {
    let file = std::io::BufReader::new(std::fs::File::open(path)?);
    match kind {
        Workbook::Xlsx => {
            let broken = |e: calamine::XlsxError| LoadError::Broken(e.to_string());
            let mut workbook: calamine::Xlsx<_> =
                calamine::open_workbook_from_rs(file).map_err(broken)?;
            if let Some(name) = workbook.sheet_names().first().cloned() {
                let rows = xlsx_head(&mut workbook, &name).map_err(broken)?;
                let page = table_page(name, rows.into());
                if !progress(&[page], None) {
                    return Err(LoadError::Cancelled);
                }
            }
            xlsx_sheets(workbook, progress)
        }
        Workbook::Xls => {
            let workbook: calamine::Xls<_> = calamine::open_workbook_from_rs(file)
                .map_err(|e: calamine::XlsError| LoadError::Broken(e.to_string()))?;
            sheets(workbook, progress)
        }
    }
}

/// Read only the first `HEAD_ROWS` rows of an .xlsx sheet. Fast, since the whole sheet is not unpacked.
fn xlsx_head<RS: Read + Seek>(
    workbook: &mut calamine::Xlsx<RS>,
    name: &str,
) -> Result<Vec<Vec<String>>, calamine::XlsxError> {
    let mut cells = workbook.worksheet_cells_reader(name)?;
    let mut found = Vec::new();
    while let Some(cell) = cells.next_cell()? {
        let (row, col) = cell.get_position();
        // From the first row up to HEAD_ROWS rows (in row order)
        if found
            .first()
            .is_some_and(|&(r0, _, _): &(u32, u32, String)| row >= r0 + HEAD_ROWS)
        {
            break;
        }
        let data: Data = cell.get_value().clone().into();
        found.push((row, col, cell_text(&data)));
    }
    // Align the first non-empty row and column to the top left (same as reading the whole sheet)
    let Some(r0) = found.iter().map(|c| c.0).min() else {
        return Ok(Vec::new());
    };
    let c0 = found.iter().map(|c| c.1).min().unwrap_or(0);
    let mut rows: Vec<Vec<String>> = Vec::new();
    for (row, col, text) in found {
        let (r, c) = ((row - r0) as usize, (col - c0) as usize);
        if rows.len() <= r {
            rows.resize(r + 1, Vec::new());
        }
        let cells = &mut rows[r];
        if cells.len() <= c {
            cells.resize(c + 1, String::new());
        }
        cells[c] = text;
    }
    Ok(rows)
}

/// Read the .xlsx sheets in order. Instead of building a cell table of the whole sheet (calamine's `Range`),
/// cells are added to the table as they are read (about half the memory while loading a 200,000-row sheet).
fn xlsx_sheets<RS: Read + Seek>(
    mut workbook: calamine::Xlsx<RS>,
    progress: Progress,
) -> Result<Document, LoadError> {
    let names = workbook.sheet_names();
    let mut pages = Vec::new();
    for name in names.iter().cloned() {
        let page = match xlsx_stream(&mut workbook, &name) {
            Ok(Some(page)) => page,
            // When cells are not in row order (normally they are), read the whole sheet and sort it
            Ok(None) => {
                let range = workbook
                    .worksheet_range(&name)
                    .map_err(|e| LoadError::Broken(e.to_string()))?;
                range_page(name, range)
            }
            Err(e) => return Err(e),
        };
        pages.push(page);
        if !progress(&pages, Some((pages.len(), names.len()))) {
            return Err(LoadError::Cancelled);
        }
    }
    Ok(Document {
        pages,
        encoding: None,
        images: Vec::new(),
        math: Vec::new(),
    })
}

/// Turn an .xlsx sheet into a table while reading cells. None if cells are not in row and column order.
///
/// As when reading the whole sheet (`worksheet_range`), the first non-empty row and column go to the top left.
fn xlsx_stream<RS: Read + Seek>(
    workbook: &mut calamine::Xlsx<RS>,
    name: &str,
) -> Result<Option<Page>, LoadError> {
    let broken = |e: calamine::XlsxError| LoadError::Broken(e.to_string());
    let mut cells = match workbook.worksheet_cells_reader(name) {
        Ok(cells) => cells,
        // Sheets with only charts and so on
        Err(calamine::XlsxError::NotAWorksheet(_)) => {
            return Ok(Some(table_page(name.into(), Table::default())));
        }
        Err(e) => return Err(broken(e)),
    };
    let mut table = Table::default();
    let mut blocks = Vec::new();
    // Row being built (from column 0, empty cells in between included) and its row number
    let mut row: Vec<String> = Vec::new();
    let mut row_no: Option<u32> = None;
    let mut first_col = u32::MAX;
    let mut last = None;
    // Cells added (counting empty cells and empty rows). So that a crafted sheet cannot use up memory just by filling
    // the gaps between distant cells, the limit is the same as when reading the whole sheet (calamine)
    let mut filled = 0usize;
    let mut truncated = false;
    while let Some(cell) = cells.next_cell().map_err(broken)? {
        if matches!(cell.get_value(), calamine::DataRef::Empty) {
            continue;
        }
        let (r, c) = cell.get_position();
        if last.is_some_and(|l| (r, c) <= l) {
            return Ok(None);
        }
        last = Some((r, c));
        first_col = first_col.min(c);
        let gap = row_no
            .filter(|&p| p != r)
            .map_or(0, |p| (r - p - 1) as usize);
        let width = if row_no == Some(r) { row.len() } else { 0 };
        filled += gap + c as usize + 1 - width;
        if filled > calamine::MAX_CELLS {
            return Err(LoadError::Broken(tr!(
                "Sheet \"{name}\" has too many cells (the limit is {})",
                "シート「{name}」のセルが多すぎます（上限は {} 個）",
                calamine::MAX_CELLS
            )));
        }
        if let Some(prev) = row_no.filter(|&p| p != r) {
            if !table.push_row(&row) {
                truncated = true;
                break;
            }
            row.clear();
            // Empty rows in between
            for _ in prev + 1..r {
                table.push_row(std::iter::empty::<&str>());
            }
        }
        row_no = Some(r);
        row.resize(c as usize, String::new());
        let data: Data = cell.get_value().clone().into();
        row.push(cell_text(&data));
    }
    if !truncated && !row.is_empty() && !table.push_row(&row) {
        truncated = true;
    }
    drop(cells);
    // Align the first non-empty column to the left
    if first_col > 0 && first_col != u32::MAX {
        let skip = first_col as usize;
        let mut moved = Table::default();
        for r in table.rows() {
            moved.push_row(r.iter().skip(skip));
        }
        table = moved;
    }
    table.shrink_to_fit();
    if truncated {
        blocks.push(Block::Paragraph(table_truncated().into()));
    }
    let mut page = table_page(name.into(), table);
    page.blocks.extend(blocks);
    Ok(Some(page))
}

/// Turn a cell table of a whole sheet into one page.
fn range_page(name: String, range: calamine::Range<Data>) -> Page {
    let mut rows = Table::default();
    for row in range.rows() {
        rows.push_row(row.iter().map(cell_text));
    }
    drop(range);
    rows.shrink_to_fit();
    table_page(name, rows)
}

/// Turn a sheet's contents into one page.
fn table_page(name: String, rows: Table) -> Page {
    let blocks = if rows.is_empty() {
        vec![Block::Paragraph(
            crate::lang::pick("(empty sheet)", "（空のシート）").into(),
        )]
    } else {
        vec![Block::Table(rows)]
    };
    Page {
        title: Some(name),
        blocks,
    }
}

fn sheets<W, RS>(mut workbook: W, progress: Progress) -> Result<Document, LoadError>
where
    RS: Read + Seek,
    W: Reader<RS>,
    W::Error: std::fmt::Display,
{
    let broken = |e: W::Error| LoadError::Broken(e.to_string());
    let names = workbook.sheet_names();
    let mut pages = Vec::new();
    for name in names.iter().cloned() {
        let range = workbook.worksheet_range(&name).map_err(broken)?;
        pages.push(range_page(name, range));
        if !progress(&pages, Some((pages.len(), names.len()))) {
            return Err(LoadError::Cancelled);
        }
    }
    Ok(Document {
        pages,
        encoding: None,
        images: Vec::new(),
        math: Vec::new(),
    })
}

fn cell_text(cell: &Data) -> String {
    match cell {
        Data::DateTime(dt) if dt.is_datetime() => excel_serial_to_string(dt.as_f64()),
        Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", *f as i64),
        other => other.to_string(),
    }
}

/// Turn an Excel serial value (1900 date system) into a date/time string.
fn excel_serial_to_string(serial: f64) -> String {
    let days = serial.floor() as i64;
    let secs = ((serial - serial.floor()) * 86_400.0).round() as i64;
    let (days, secs) = if secs >= 86_400 {
        (days + 1, 0)
    } else {
        (days, secs)
    };
    let time = format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60);
    if days == 0 {
        return time;
    }
    // Day 0 is 1899-12-30 (matches Excel's counting, including the 1900 leap year bug)
    let (y, m, d) = civil_from_days(days - 25_569);
    if secs == 0 {
        format!("{y:04}-{m:02}-{d:02}")
    } else {
        format!("{y:04}-{m:02}-{d:02} {time}")
    }
}

/// Turn days since 1970-01-01 into year, month, day (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_in_shift_jis_with_quotes() {
        let src = "品名,数量,備考\r\nりんご,3,\"赤い, 大きい\"\r\nみかん,10\r\n";
        let (bytes, _, _) = encoding_rs::SHIFT_JIS.encode(src);
        let doc = delimited_from_bytes(&bytes, b',');
        assert_eq!(doc.encoding, Some("Shift_JIS"));
        assert_eq!(
            doc.pages[0].blocks[0],
            Block::Table(
                vec![
                    vec!["品名".into(), "数量".into(), "備考".into()],
                    vec!["りんご".into(), "3".into(), "赤い, 大きい".into()],
                    vec!["みかん".into(), "10".into()],
                ]
                .into()
            )
        );
    }

    #[test]
    fn tsv() {
        let doc = delimited_from_bytes(b"a\tb\n1\t2\n", b'\t');
        assert_eq!(doc.to_lines(), vec!["a │ b", "──┼──", "1 │ 2"]);
    }

    #[test]
    fn excel_dates() {
        assert_eq!(excel_serial_to_string(45_658.0), "2025-01-01");
        assert_eq!(excel_serial_to_string(45_658.5), "2025-01-01 12:00:00");
        assert_eq!(excel_serial_to_string(0.75), "18:00:00");
        assert_eq!(excel_serial_to_string(61.0), "1900-03-01");
    }

    #[test]
    fn whole_floats_print_as_integers() {
        assert_eq!(cell_text(&Data::Float(3.0)), "3");
        assert_eq!(cell_text(&Data::Float(2.5)), "2.5");
    }

    #[test]
    fn xlsx_sheets_become_pages() {
        // File made with tests/fixtures/make_xlsx.py
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.xlsx");
        assert_eq!(
            super::super::detect::detect(&path).unwrap(),
            super::super::Format::Xlsx
        );
        let mut seen = Vec::new();
        let doc = load_workbook(&path, Workbook::Xlsx, &mut |pages, progress| {
            seen.push((pages.to_vec(), progress));
            true
        })
        .unwrap();
        // The start of the first sheet is shown first, then progress is reported sheet by sheet
        let progress: Vec<_> = seen.iter().map(|s| s.1).collect();
        assert_eq!(
            progress,
            vec![None, Some((1, 3)), Some((2, 3)), Some((3, 3))]
        );
        assert_eq!(seen[0].0, vec![doc.pages[0].clone()]);
        let titles: Vec<_> = doc
            .pages
            .iter()
            .map(|p| p.title.as_deref().unwrap())
            .collect();
        assert_eq!(titles, vec!["売上", "メモ", "空"]);
        assert_eq!(
            doc.pages[0].blocks[0],
            Block::Table(
                vec![
                    vec!["日付".into(), "品名".into(), "数量".into(), "単価".into()],
                    vec![
                        "2025-01-01".into(),
                        "りんご".into(),
                        "3".into(),
                        "120.5".into()
                    ],
                    vec![
                        "2025-01-02 09:30:00".into(),
                        "みかん".into(),
                        "10".into(),
                        "80".into()
                    ],
                ]
                .into()
            )
        );
        assert_eq!(
            doc.pages[2].blocks[0],
            Block::Paragraph("（空のシート）".into())
        );
        assert_eq!(doc.render().page_starts.len(), 3);
    }

    #[test]
    fn streamed_xlsx_matches_whole_range() {
        // Sheet with empty rows and columns in between, made with tests/fixtures/make_sparse_xlsx.py
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sparse.xlsx");
        let open = || -> calamine::Xlsx<_> {
            calamine::open_workbook_from_rs(std::io::BufReader::new(
                std::fs::File::open(&path).unwrap(),
            ))
            .unwrap()
        };
        let streamed = xlsx_stream(&mut open(), "まばら").unwrap().unwrap();
        let range = open().worksheet_range("まばら").unwrap();
        let whole = range_page("まばら".into(), range);
        let lines = |page: Page| {
            Document {
                pages: vec![page],
                ..Document::default()
            }
            .to_lines()
        };
        let streamed = lines(streamed);
        assert_eq!(streamed, lines(whole));
        assert_eq!(streamed[0].split('│').next().unwrap().trim(), "見出し");
        assert_eq!(streamed.len(), 8);
    }
}
