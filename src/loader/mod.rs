//! ファイル形式ごとのローダー。拡張子で振り分ける。

mod detect;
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
        // CSV・Markdownは専用ローダーができるまでプレーンテキストとして表示する
        Format::Text | Format::Markdown | Format::Csv | Format::Tsv => text::load(path)?,
        other => return Err(LoadError::Unsupported(other)),
    };
    Ok((format, doc))
}
