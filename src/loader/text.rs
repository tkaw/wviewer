//! Plain text loader. The text encoding is detected automatically.

use std::borrow::Cow;
use std::path::Path;

use encoding_rs::{EUC_JP, Encoding, SHIFT_JIS, UTF_8};

use crate::document::{Block, Document, Page};

use super::LoadError;

pub fn load(path: &Path) -> Result<Document, LoadError> {
    let bytes = std::fs::read(path)?;
    // For UTF-8 without a BOM, the bytes read become the string as they are (no copy)
    if Encoding::for_bom(&bytes).is_none() {
        match String::from_utf8(bytes) {
            Ok(text) => return Ok(document(Cow::Owned(text), UTF_8)),
            Err(e) => return Ok(from_bytes(e.as_bytes())),
        }
    }
    Ok(from_bytes(&bytes))
}

pub fn from_bytes(bytes: &[u8]) -> Document {
    let (text, encoding) = decode(bytes);
    document(text, encoding)
}

fn document(text: Cow<'_, str>, encoding: &'static Encoding) -> Document {
    // Line endings are converted only when there is a CR (no needless copy of large files)
    let text = if text.contains("\r\n") {
        crlf_to_lf(text.into_owned())
    } else {
        text.into_owned()
    };
    Document {
        pages: vec![Page {
            title: None,
            blocks: vec![Block::Paragraph(text)],
        }],
        encoding: Some(encoding.name()),
        images: Vec::new(),
        math: Vec::new(),
    }
}

/// Turn CRLF into LF, compacting in place without a copy.
fn crlf_to_lf(text: String) -> String {
    let mut bytes = text.into_bytes();
    let mut w = 0;
    for r in 0..bytes.len() {
        if !(bytes[r] == b'\r' && bytes.get(r + 1) == Some(&b'\n')) {
            bytes[w] = bytes[r];
            w += 1;
        }
    }
    bytes.truncate(w);
    // Only ASCII CRs were removed, so it is still UTF-8
    String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// Detect the text encoding and decode.
///
/// 1. If there is a BOM, follow it (UTF-8 / UTF-16LE / UTF-16BE)
/// 2. If it is valid UTF-8, UTF-8
/// 3. Of Shift_JIS and EUC-JP, the one that reads without errors and looks most like Japanese
/// 4. Otherwise read as UTF-8, with broken parts replaced by the replacement character
pub fn decode(bytes: &[u8]) -> (Cow<'_, str>, &'static Encoding) {
    if let Some((encoding, bom_len)) = Encoding::for_bom(bytes) {
        let (text, _) = encoding.decode_without_bom_handling(&bytes[bom_len..]);
        return (text, encoding);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return (Cow::Borrowed(text), UTF_8);
    }
    let candidates = [SHIFT_JIS, EUC_JP].map(|enc| {
        (
            enc.decode_without_bom_handling_and_without_replacement(bytes),
            enc,
        )
    });
    // On a tie, pick Shift_JIS, listed first
    let best = candidates
        .into_iter()
        .filter_map(|(text, enc)| text.map(|t| (japanese_score(&t), t, enc)))
        .reduce(|best, cur| if cur.0 > best.0 { cur } else { best });
    if let Some((_, text, enc)) = best {
        return (Cow::Owned(text.into_owned()), enc);
    }
    (String::from_utf8_lossy(bytes), UTF_8)
}

/// How much it looks like Japanese text. Hiragana, katakana and kanji add points;
/// half-width katakana, common in misdetection, subtract points.
fn japanese_score(text: &str) -> i64 {
    text.chars()
        .map(|c| match c {
            '\u{3040}'..='\u{30FF}' | '\u{4E00}'..='\u{9FFF}' | '\u{3000}'..='\u{303F}' => 1,
            '\u{FF61}'..='\u{FF9F}' => -2,
            _ => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "日本語のテキストです。\r\n二行目：ｶﾀｶﾅ混じり、ABC123\r\n";

    fn decoded(bytes: &[u8]) -> (String, &'static str) {
        let (text, enc) = decode(bytes);
        (text.into_owned(), enc.name())
    }

    #[test]
    fn crlf_is_normalized() {
        let doc = from_bytes("あ\r\nい\r\n".as_bytes());
        assert_eq!(doc.to_lines(), vec!["あ", "い"]);
        assert_eq!(crlf_to_lf("a\r\n\rb\r\r\nc\r".into()), "a\n\rb\r\nc\r");
        assert_eq!(doc.encoding, Some("UTF-8"));
    }

    #[test]
    fn detects_shift_jis() {
        let (bytes, _, _) = SHIFT_JIS.encode(SAMPLE);
        assert!(std::str::from_utf8(&bytes).is_err());
        assert_eq!(decoded(&bytes), (SAMPLE.to_owned(), "Shift_JIS"));
    }

    #[test]
    fn detects_euc_jp() {
        // Most EUC-JP can also be read as Shift_JIS, so check that the Japanese score can choose between them
        let (bytes, _, _) = EUC_JP.encode(SAMPLE);
        assert_eq!(decoded(&bytes), (SAMPLE.to_owned(), "EUC-JP"));
    }

    #[test]
    fn utf8_and_bom() {
        assert_eq!(decoded(SAMPLE.as_bytes()), (SAMPLE.to_owned(), "UTF-8"));

        let mut with_bom = b"\xEF\xBB\xBF".to_vec();
        with_bom.extend_from_slice(SAMPLE.as_bytes());
        assert_eq!(decoded(&with_bom), (SAMPLE.to_owned(), "UTF-8"));

        let mut utf16: Vec<u8> = vec![0xFF, 0xFE];
        utf16.extend(SAMPLE.encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(decoded(&utf16), (SAMPLE.to_owned(), "UTF-16LE"));
    }

    #[test]
    fn garbage_falls_back_to_lossy_utf8() {
        let (text, enc) = decoded(b"ok \x80\x80\xFF");
        assert_eq!(enc, "UTF-8");
        assert!(text.starts_with("ok "));
    }
}
