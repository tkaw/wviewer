//! プレーンテキストのローダー。文字コードは自動で判定する。

use std::borrow::Cow;
use std::path::Path;

use encoding_rs::{EUC_JP, Encoding, SHIFT_JIS, UTF_8};

use crate::document::{Block, Document, Page};

use super::LoadError;

pub fn load(path: &Path) -> Result<Document, LoadError> {
    let bytes = std::fs::read(path)?;
    // BOM のない UTF-8 なら、読んだバイト列をそのまま文字列にする（複製しない）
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
    // 改行コードの変換は CR がある時だけ（大きなファイルを無駄に複製しない）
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
    }
}

/// CRLF を LF にする。複製を作らずに、その場で詰める。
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
    // ASCII の CR を抜いただけなので UTF-8 のまま
    String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// 文字コードを判定してデコードする。
///
/// 1. BOM があればそれに従う（UTF-8 / UTF-16LE / UTF-16BE）
/// 2. UTF-8 として正しければ UTF-8
/// 3. Shift_JIS と EUC-JP のうち、エラーなく読めて日本語らしい方
/// 4. どれでもなければ UTF-8 として読み、壊れた部分は置換文字にする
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
    // 同点なら先に並べた Shift_JIS を選ぶ
    let best = candidates
        .into_iter()
        .filter_map(|(text, enc)| text.map(|t| (japanese_score(&t), t, enc)))
        .reduce(|best, cur| if cur.0 > best.0 { cur } else { best });
    if let Some((_, text, enc)) = best {
        return (Cow::Owned(text.into_owned()), enc);
    }
    (String::from_utf8_lossy(bytes), UTF_8)
}

/// 日本語の文章らしさ。ひらがな・カタカナ・漢字を加点し、
/// 誤判定で出やすい半角カタカナを減点する。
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
        // EUC-JP の多くは Shift_JIS としても読めてしまうので、日本語らしさで選べるか確かめる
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
