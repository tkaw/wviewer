//! PDF loader. Extracts the text page by page.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use crate::document::{Block, Document, Page};

use super::{LoadError, Progress};

pub fn load(path: &Path, progress: Progress) -> Result<Document, LoadError> {
    let bytes = std::fs::read(path)?;
    // Keep the whole viewer from going down if the library panics on a broken PDF.
    // ratatui's panic hook restores the terminal, so the hook is taken off only while loading.
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let result = catch_unwind(AssertUnwindSafe(|| extract(bytes, progress)));
    std::panic::set_hook(hook);
    result.unwrap_or_else(|_| {
        Err(LoadError::Broken(tr!(
            "An error occurred while parsing the PDF",
            "PDF の解析中にエラーが起きました"
        )))
    })
}

fn extract(bytes: Vec<u8>, progress: Progress) -> Result<Document, LoadError> {
    let broken = |e: pdf_oxide::Error| LoadError::Broken(e.to_string());
    let doc = pdf_oxide::PdfDocument::from_bytes(bytes).map_err(broken)?;
    let count = doc.page_count().map_err(broken)?;
    // The first time pdf_oxide extracts page text, it reads every page once to tell headers and footers apart
    // (about 0.2 s for 500 pages). So as not to wait for that,
    // a quickly extracted draft of page 1 is handed over first. It is replaced by the fully read page.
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
            Err(e) => tr!(
                "(this page could not be read: {e})",
                "（このページは読めませんでした: {e}）"
            ),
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
        math: Vec::new(),
    })
}

fn page(text: String, index: usize, count: usize) -> Page {
    let blocks = if text.is_empty() {
        // Pages without text (scanned images and so on)
        vec![Block::Paragraph(
            crate::lang::pick("(page without text)", "（文字のないページ）").into(),
        )]
    } else {
        vec![Block::Paragraph(text)]
    };
    Page {
        title: Some(tr!("Page {}/{count}", "ページ {}/{count}", index + 1)),
        blocks,
    }
}

/// Extract page text quickly, without header/footer detection or column analysis.
/// Text fragments are only sorted top to bottom and those at the same height joined into a line. None if there is no text.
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
            // Same line if the vertical position is within half the text height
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
            // A large gap between lines is a paragraph break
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

/// Tidy extracted text for reading.
fn clean(text: &str) -> String {
    let mut out = Vec::new();
    let mut blank = 0;
    for line in text.lines() {
        let line = line
            .trim_end()
            // Replace Symbol-font bullets (private use area)
            .replace(['\u{f0b7}', '\u{f0a7}', '\u{f0d8}'], crate::lang::bullet());
        if line.trim().is_empty() {
            blank += 1;
            // No more than one blank line in a row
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
        // Japanese PDF without ToUnicode, made with tests/fixtures/make_pdf.py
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
        // Draft of page 1, fully read page 1, then page 2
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
