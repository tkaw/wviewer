//! CSV・TSV と表計算ファイル（Excel など）のローダー。

use std::io::{Read, Seek};
use std::path::Path;

use calamine::{Data, Reader};

use crate::document::{Block, Document, Page};

use super::LoadError;
use super::text::decode;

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
    let rows: Vec<Vec<String>> = reader
        .records()
        // 壊れた行は読み飛ばさず、そこで打ち切る
        .map_while(Result::ok)
        .map(|r| r.iter().map(str::to_owned).collect())
        .collect();
    Document {
        pages: vec![Page {
            title: None,
            blocks: vec![Block::Table(rows)],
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
pub fn load_workbook(path: &Path, kind: Workbook) -> Result<Document, LoadError> {
    let file = std::io::BufReader::new(std::fs::File::open(path)?);
    match kind {
        Workbook::Xlsx => sheets::<calamine::Xlsx<_>, _>(file),
        Workbook::Xls => sheets::<calamine::Xls<_>, _>(file),
    }
}

fn sheets<W, RS>(reader: RS) -> Result<Document, LoadError>
where
    RS: Read + Seek,
    W: Reader<RS>,
    W::Error: std::fmt::Display,
{
    let broken = |e: W::Error| LoadError::Broken(e.to_string());
    let mut workbook: W = calamine::open_workbook_from_rs(reader).map_err(broken)?;
    let mut pages = Vec::new();
    for name in workbook.sheet_names() {
        let range = workbook.worksheet_range(&name).map_err(broken)?;
        let rows: Vec<Vec<String>> = range
            .rows()
            .map(|row| row.iter().map(cell_text).collect())
            .collect();
        let blocks = if rows.is_empty() {
            vec![Block::Paragraph("（空のシート）".into())]
        } else {
            vec![Block::Table(rows)]
        };
        pages.push(Page {
            title: Some(name),
            blocks,
        });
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
            Block::Table(vec![
                vec!["品名".into(), "数量".into(), "備考".into()],
                vec!["りんご".into(), "3".into(), "赤い, 大きい".into()],
                vec!["みかん".into(), "10".into()],
            ])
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
        let doc = load_workbook(&path, Workbook::Xlsx).unwrap();
        let titles: Vec<_> = doc
            .pages
            .iter()
            .map(|p| p.title.as_deref().unwrap())
            .collect();
        assert_eq!(titles, vec!["売上", "メモ", "空"]);
        assert_eq!(
            doc.pages[0].blocks[0],
            Block::Table(vec![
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
            ])
        );
        assert_eq!(
            doc.pages[2].blocks[0],
            Block::Paragraph("（空のシート）".into())
        );
        assert_eq!(doc.render().page_starts.len(), 3);
    }
}
