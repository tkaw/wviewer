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
    let mut pages = Vec::with_capacity(count);
    for i in 0..count {
        let text = match doc.extract_text(i) {
            Ok(t) => clean(&t),
            Err(e) => format!("（このページは読めませんでした: {e}）"),
        };
        let blocks = if text.is_empty() {
            // 文字のないページ（スキャン画像など）
            vec![Block::Paragraph("（文字のないページ）".into())]
        } else {
            vec![Block::Paragraph(text)]
        };
        pages.push(Page {
            title: Some(format!("ページ {}/{count}", i + 1)),
            blocks,
        });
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
        assert_eq!(seen, vec![(1, Some((1, 2))), (2, Some((2, 2)))]);

        let stopped = load(&fixture("sample.pdf"), &mut |_, _| false);
        assert!(matches!(stopped, Err(LoadError::Cancelled)));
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
