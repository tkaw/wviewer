//! PDF のローダー。ページごとに文字を取り出す。

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use crate::document::{Block, Document, Page};

use super::{LoadError, Progress};

pub fn load(path: &Path, progress: Progress) -> Result<Document, LoadError> {
    let bytes = std::fs::read(path)?;
    // 壊れた PDF でライブラリが panic しても、ビューアごと落ちないようにする。
    // ratatui の panic フックが端末を元に戻してしまうので、読み込みの間だけフックを外す。
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let result = catch_unwind(AssertUnwindSafe(|| extract(bytes, progress)));
    std::panic::set_hook(hook);
    result.unwrap_or_else(|_| Err(LoadError::Broken("PDF の解析中にエラーが起きました".into())))
}

fn extract(bytes: Vec<u8>, progress: Progress) -> Result<Document, LoadError> {
    let broken = |e: pdf_oxide::Error| LoadError::Broken(e.to_string());
    let doc = pdf_oxide::PdfDocument::from_bytes(bytes).map_err(broken)?;
    let count = doc.page_count().map_err(broken)?;
    // pdf_oxide は最初にページの文字を取り出す時、ヘッダー・フッターを見分けるために
    // 全ページを一度読む（500ページで 0.2 秒ほど）。それを待たずに見せられるよう、
    // 1ページ目だけは手早く取り出した下書きを先に渡す。読み終えたページで差し替わる。
    if count >= 2
        && let Some(text) = quick_text(&doc, 0)
        && !progress(&[page(text, 0, count)], Some((0, count)))
    {
        return Err(LoadError::Cancelled);
    }
    let mut pages = Vec::with_capacity(count);
    for i in 0..count {
        let text = match doc.extract_text(i) {
            Ok(t) => clean(&t),
            Err(e) => format!("（このページは読めませんでした: {e}）"),
        };
        pages.push(page(text, i, count));
        if !progress(&pages, Some((i + 1, count))) {
            return Err(LoadError::Cancelled);
        }
    }
    Ok(Document {
        pages,
        encoding: None,
        images: Vec::new(),
    })
}

fn page(text: String, index: usize, count: usize) -> Page {
    let blocks = if text.is_empty() {
        // 文字のないページ（スキャン画像など）
        vec![Block::Paragraph("（文字のないページ）".into())]
    } else {
        vec![Block::Paragraph(text)]
    };
    Page {
        title: Some(format!("ページ {}/{count}", index + 1)),
        blocks,
    }
}

/// ページの文字を、ヘッダー・フッターの判定や段組みの解析をせずに手早く取り出す。
/// 文字の断片を上から順に並べ、同じ高さのものを1行にまとめるだけ。文字がなければ None。
fn quick_text(doc: &pdf_oxide::PdfDocument, index: usize) -> Option<String> {
    let spans = doc
        .extract_spans_filtered_with_reading_order(
            index,
            pdf_oxide::ReadingOrder::TopToBottom,
            Default::default(),
            Default::default(),
        )
        .ok()?;
    let mut lines: Vec<(f32, f32, Vec<&pdf_oxide::layout::TextSpan>)> = Vec::new();
    for span in spans.iter().filter(|s| !s.text.trim().is_empty()) {
        let (y, h) = (span.bbox.y, span.bbox.height.abs().max(1.0));
        match lines.last_mut() {
            // 縦の位置が文字の高さの半分以内なら同じ行
            Some((ly, lh, line)) if (*ly - y).abs() < lh.min(h) / 2.0 => line.push(span),
            _ => lines.push((y, h, vec![span])),
        }
    }
    if lines.is_empty() {
        return None;
    }
    let mut out = String::new();
    let mut prev: Option<(f32, f32)> = None;
    for (y, h, mut line) in lines {
        if let Some((py, ph)) = prev {
            out.push('\n');
            // 行の間が大きく空いていれば段落の切れ目
            if (py - y).abs() > ph.max(h) * 2.0 {
                out.push('\n');
            }
        }
        prev = Some((y, h));
        line.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
        let mut end: Option<f32> = None;
        for span in line {
            if end.is_some_and(|e| span.bbox.x - e > h * 0.2) {
                out.push(' ');
            }
            out.push_str(&span.text);
            end = Some(span.bbox.x + span.bbox.width);
        }
    }
    let text = clean(&out);
    (!text.is_empty()).then_some(text)
}

/// 取り出した文字を見やすく整える。
fn clean(text: &str) -> String {
    let mut out = Vec::new();
    let mut blank = 0;
    for line in text.lines() {
        let line = line
            .trim_end()
            // Symbol フォントの箇条書き記号（私用領域）を置き換える
            .replace(['\u{f0b7}', '\u{f0a7}', '\u{f0d8}'], "・");
        if line.trim().is_empty() {
            blank += 1;
            // 空行は2行以上続けない
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push(line);
    }
    out.join("\n").trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    #[test]
    fn japanese_cid_font_pages() {
        // tests/fixtures/make_pdf.py で作った、ToUnicode のない日本語 PDF
        let doc = load(&fixture("sample.pdf"), &mut |_, _| true).unwrap();
        assert_eq!(doc.pages.len(), 2);
        assert_eq!(doc.pages[0].title.as_deref(), Some("ページ 1/2"));
        assert_eq!(
            doc.pages[0].blocks,
            vec![Block::Paragraph(
                "一ページ目の日本語テキスト\n\nHello PDF".into()
            )]
        );
        assert_eq!(
            doc.pages[1].blocks,
            vec![Block::Paragraph("二ページ目".into())]
        );
    }

    #[test]
    fn reports_progress_and_can_be_cancelled() {
        let mut seen = Vec::new();
        load(&fixture("sample.pdf"), &mut |pages, total| {
            seen.push((pages.len(), total));
            true
        })
        .unwrap();
        // 1ページ目の下書き、読み終えた1ページ目、2ページ目の順
        assert_eq!(
            seen,
            vec![(1, Some((0, 2))), (1, Some((1, 2))), (2, Some((2, 2)))]
        );

        let stopped = load(&fixture("sample.pdf"), &mut |_, _| false);
        assert!(matches!(stopped, Err(LoadError::Cancelled)));
    }

    #[test]
    fn quick_first_page_matches_full_text() {
        let path = fixture("sample.pdf");
        let doc = pdf_oxide::PdfDocument::from_bytes(std::fs::read(path).unwrap()).unwrap();
        assert_eq!(
            quick_text(&doc, 0).as_deref(),
            Some("一ページ目の日本語テキスト\n\nHello PDF")
        );
        assert_eq!(quick_text(&doc, 1).as_deref(), Some("二ページ目"));
    }

    #[test]
    fn libreoffice_pdf_with_bullets() {
        let doc = load(&fixture("sample_lo.pdf"), &mut |_, _| true).unwrap();
        let text = doc.to_lines().join("\n");
        assert!(text.contains("これは一段落目です。"));
        assert!(text.contains("・ 箇条書き一"));
        assert!(!text.contains("\n\n\n"));
    }

    #[test]
    fn broken_pdf_is_an_error_not_a_crash() {
        let dir = std::env::temp_dir().join(format!("wviewer-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("broken.pdf");
        std::fs::write(&path, b"%PDF-1.7\n1 0 obj << /Type /Catalog >>\ntrailer\n").unwrap();
        assert!(load(&path, &mut |_, _| true).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
