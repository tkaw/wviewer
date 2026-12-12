//! CSV・TSV と表計算ファイル（Excel など）のローダー。

use std::io::{Read, Seek};
use std::path::Path;

use calamine::{Data, Reader};

use crate::document::{Block, Document, Page, Table};

use super::text::decode;
use super::{LoadError, Progress};

/// 大きなシートを先に見せる時に読む行数。
const HEAD_ROWS: u32 = 200;

/// CSV / TSV を表として読む。文字コードはテキストと同じく自動判定する。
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
    // 行ごとに同じ入れ物を使い回し、セルは表の1つの文字列に足していく
    let mut table = Table::default();
    let mut record = csv::StringRecord::new();
    // 壊れた行は読み飛ばさず、そこで打ち切る
    while let Ok(true) = reader.read_record(&mut record) {
        table.push_row(record.iter());
    }
    table.shrink_to_fit();
    Document {
        pages: vec![Page {
            title: None,
            blocks: vec![Block::Table(table)],
        }],
        encoding: Some(encoding.name()),
        images: Vec::new(),
    }
}

/// 表計算ファイルの種類。
#[derive(Debug, Clone, Copy)]
pub enum Workbook {
    /// .xlsx / .xlsm
    Xlsx,
    /// 旧形式の .xls
    Xls,
}

/// ワークブックを読み、シートごとに1ページにする。
///
/// シートを読み終えるごとに `progress` に渡す。.xlsx は最初のシートの先頭だけを先に読んで見せる。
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
            sheets(workbook, progress)
        }
        Workbook::Xls => {
            let workbook: calamine::Xls<_> = calamine::open_workbook_from_rs(file)
                .map_err(|e: calamine::XlsError| LoadError::Broken(e.to_string()))?;
            sheets(workbook, progress)
        }
    }
}

/// .xlsx のシートの先頭 `HEAD_ROWS` 行だけを読む。シート全体を展開しないので速い。
fn xlsx_head<RS: Read + Seek>(
    workbook: &mut calamine::Xlsx<RS>,
    name: &str,
) -> Result<Vec<Vec<String>>, calamine::XlsxError> {
    let mut cells = workbook.worksheet_cells_reader(name)?;
    let mut found = Vec::new();
    while let Some(cell) = cells.next_cell()? {
        let (row, col) = cell.get_position();
        // 先頭の行から HEAD_ROWS 行まで（行の順に並んでいる）
        if found
            .first()
            .is_some_and(|&(r0, _, _): &(u32, u32, String)| row >= r0 + HEAD_ROWS)
        {
            break;
        }
        let data: Data = cell.get_value().clone().into();
        found.push((row, col, cell_text(&data)));
    }
    // 空でない最初の行・列を左上にそろえる（シート全体を読んだ時と同じ）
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

/// シートの中身を1ページにする。
fn table_page(name: String, rows: Table) -> Page {
    let blocks = if rows.is_empty() {
        vec![Block::Paragraph("（空のシート）".into())]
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
        let mut rows = Table::default();
        for row in range.rows() {
            rows.push_row(row.iter().map(cell_text));
        }
        drop(range);
        rows.shrink_to_fit();
        pages.push(table_page(name, rows));
        if !progress(&pages, Some((pages.len(), names.len()))) {
            return Err(LoadError::Cancelled);
        }
    }
    Ok(Document {
        pages,
        encoding: None,
        images: Vec::new(),
    })
}

fn cell_text(cell: &Data) -> String {
    match cell {
        Data::DateTime(dt) if dt.is_datetime() => excel_serial_to_string(dt.as_f64()),
        Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", *f as i64),
        other => other.to_string(),
    }
}

/// Excel のシリアル値（1900年基準）を日付・時刻の文字列にする。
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
    // 1899-12-30 を 0 日目とする（1900年のうるう年バグを含めた Excel の数え方に合う）
    let (y, m, d) = civil_from_days(days - 25_569);
    if secs == 0 {
        format!("{y:04}-{m:02}-{d:02}")
    } else {
        format!("{y:04}-{m:02}-{d:02} {time}")
    }
}

/// 1970-01-01 からの日数を年月日にする（Howard Hinnant のアルゴリズム）。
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
        // tests/fixtures/make_xlsx.py で作ったファイル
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
        // 最初のシートの先頭を先に見せ、その後シートごとに進み具合を知らせる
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
}
