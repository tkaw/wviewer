//! ファイル形式ごとのローダー。拡張子で振り分ける。

mod detect;
mod markdown;
mod ooxml;
mod pdf;
mod table;
mod text;

use std::path::Path;

use crate::document::Document;

pub use detect::Format;

/// 読み込みの失敗。
#[derive(Debug)]
pub enum LoadError {
    /// 表示できない形式
    Unsupported(Format),
    /// 読み込み中のエラー
    Io(std::io::Error),
    /// ファイルの中身が壊れている、または読めない
    Broken(String),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Unsupported(
                fmt @ (Format::Pdf | Format::Docx | Format::Xlsx | Format::Pptx),
            ) => {
                write!(f, "{} はまだ表示できません（対応予定）", fmt.label())
            }
            LoadError::Unsupported(fmt) => write!(f, "{} は表示できません", fmt.label()),
            LoadError::Io(e) => write!(f, "読み込みに失敗しました: {e}"),
            LoadError::Broken(e) => write!(f, "ファイルを読めませんでした: {e}"),
        }
    }
}

impl From<std::io::Error> for LoadError {
    fn from(e: std::io::Error) -> Self {
        LoadError::Io(e)
    }
}

/// 中身から形式を判定し、対応するローダーで読み込む。
pub fn load(path: &Path) -> Result<(Format, Document), LoadError> {
    let format = detect::detect(path)?;
    let doc = match format {
        Format::Text => text::load(path)?,
        Format::Markdown => markdown::load(path)?,
        Format::Csv => table::load_delimited(path, b',')?,
        Format::Tsv => table::load_delimited(path, b'\t')?,
        Format::Xlsx => table::load_workbook(path, table::Workbook::Xlsx)?,
        Format::Pdf => pdf::load(path)?,
        Format::Image => image_file(path)?,
        Format::Docx => ooxml::load_docx(path)?,
        Format::Pptx => ooxml::load_pptx(path)?,
        // 旧形式のうち、Excel（.xls）だけは読める
        Format::LegacyOffice if has_extension(path, "xls") => {
            table::load_workbook(path, table::Workbook::Xls)?
        }
        other => return Err(LoadError::Unsupported(other)),
    };
    Ok((format, doc))
}

/// 画像ファイルを、画像1枚だけの文書にする。
fn image_file(path: &Path) -> Result<Document, LoadError> {
    Ok(Document {
        pages: vec![crate::document::Page {
            title: None,
            blocks: vec![crate::document::Block::Image(0)],
        }],
        encoding: None,
        images: vec![std::fs::read(path)?],
    })
}

fn has_extension(path: &Path, ext: &str) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}
