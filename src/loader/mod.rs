//! ファイル形式ごとのローダー。拡張子で振り分ける。

mod text;

use std::path::Path;

use crate::document::Document;

/// 読み込みの失敗。
#[derive(Debug)]
pub enum LoadError {
    /// まだ対応していない形式
    Unsupported(String),
    /// 読み込み中のエラー
    Io(std::io::Error),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Unsupported(ext) => write!(f, "未対応の形式です: {ext}"),
            LoadError::Io(e) => write!(f, "読み込みに失敗しました: {e}"),
        }
    }
}

impl From<std::io::Error> for LoadError {
    fn from(e: std::io::Error) -> Self {
        LoadError::Io(e)
    }
}

/// パスの拡張子を見て、対応するローダーで読み込む。
pub fn load(path: &Path) -> Result<Document, LoadError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        // CSV・Markdownは専用ローダーができるまでプレーンテキストとして表示する
        "txt" | "text" | "log" | "md" | "markdown" | "csv" | "tsv" | "" => text::load(path),
        other => Err(LoadError::Unsupported(other.to_owned())),
    }
}
