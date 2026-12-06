//! プレーンテキストのローダー。

use std::path::Path;

use crate::document::{Block, Document, Page};

use super::LoadError;

pub fn load(path: &Path) -> Result<Document, LoadError> {
    let bytes = std::fs::read(path)?;
    Ok(from_bytes(&bytes))
}

/// UTF-8として読めない部分は置換文字にして表示する。
pub fn from_bytes(bytes: &[u8]) -> Document {
    let text = String::from_utf8_lossy(bytes).replace("\r\n", "\n");
    Document {
        pages: vec![Page {
            title: None,
            blocks: vec![Block::Paragraph(text)],
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crlf_is_normalized() {
        let doc = from_bytes("あ\r\nい\r\n".as_bytes());
        assert_eq!(doc.to_lines(), vec!["あ", "い"]);
    }
}
