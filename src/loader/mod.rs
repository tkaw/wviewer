//! ファイル形式ごとのローダー。拡張子で振り分ける。

mod detect;
mod epub;
mod limits;
mod markdown;
mod ooxml;
mod pdf;
mod table;
mod text;

use std::path::Path;

use crate::document::{Document, Page};

pub use detect::Format;
#[allow(unused_imports)]
pub use epub::{Book, TocEntry, chapter_path, extract as extract_epub};

/// 読み込みの失敗。
#[derive(Debug)]
pub enum LoadError {
    /// 表示できない形式
    Unsupported(Format),
    /// 読み込み中のエラー
    Io(std::io::Error),
    /// ファイルの中身が壊れている、または読めない
    Broken(String),
    /// 途中で読み込みをやめた（別のファイルが選ばれたなど）
    Cancelled,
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
            LoadError::Cancelled => write!(f, "読み込みを中止しました"),
        }
    }
}

impl From<std::io::Error> for LoadError {
    fn from(e: std::io::Error) -> Self {
        LoadError::Io(e)
    }
}

/// 読み込みの途中経過を受け取る関数。false を返すと読み込みをやめる。
///
/// 引数は途中までの内容と、ページ単位で読み進める形式なら（読み終えたページ数, 全ページ数）。
/// 大きなファイルの先頭だけを先に見せる時は None。
pub type Progress<'a> = &'a mut dyn FnMut(&[Page], Option<(usize, usize)>) -> bool;

/// これより大きなテキスト系のファイルは、先頭だけを先に読んで見せる。
const HEAD_THRESHOLD: u64 = 1 << 20;
/// 先に読む先頭のバイト数（数千行。最初の画面には十分）。
const HEAD_BYTES: u64 = 256 * 1024;

/// 中身から形式を判定し、対応するローダーで読み込む。
pub fn load(path: &Path) -> Result<(Format, Document), LoadError> {
    let format = detect(path)?;
    Ok((format, load_as(path, format, &mut |_, _| true)?))
}

/// 中身から形式を判定する。
pub fn detect(path: &Path) -> Result<Format, LoadError> {
    Ok(detect::detect(path)?)
}

/// 判定済みの形式で読み込む。ページの多い形式（PDF）は途中経過を `progress` に渡す。
pub fn load_as(path: &Path, format: Format, progress: Progress) -> Result<Document, LoadError> {
    if matches!(
        format,
        Format::Text | Format::Markdown | Format::Csv | Format::Tsv
    ) && !show_head(path, format, progress)?
    {
        return Err(LoadError::Cancelled);
    }
    // ZIP の形式は、展開した大きさを先に確かめる（zip 爆弾）
    if matches!(
        format,
        Format::Docx | Format::Xlsx | Format::Pptx | Format::Epub
    ) {
        limits::check_zip(path)?;
    }
    let doc = match format {
        Format::Text => text::load(path)?,
        Format::Markdown => markdown::load(path)?,
        Format::Csv => table::load_delimited(path, b',')?,
        Format::Tsv => table::load_delimited(path, b'\t')?,
        Format::Xlsx => table::load_workbook(path, table::Workbook::Xlsx, progress)?,
        Format::Pdf => pdf::load(path, progress)?,
        Format::Image => image_file(path)?,
        Format::Docx => ooxml::load_docx(path)?,
        Format::Pptx => ooxml::load_pptx(path)?,
        Format::Epub => epub::load(path)?,
        // 旧形式のうち、Excel（.xls）だけは読める
        Format::LegacyOffice if has_extension(path, "xls") => {
            table::load_workbook(path, table::Workbook::Xls, progress)?
        }
        other => return Err(LoadError::Unsupported(other)),
    };
    Ok(doc)
}

/// 大きなテキスト系のファイルなら、先頭の数千行だけを読んで `progress` に渡す。
/// 全体を読み終えたら差し替わる。戻り値は `progress` の返した値（続けるなら true）。
fn show_head(path: &Path, format: Format, progress: Progress) -> Result<bool, LoadError> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    if file.metadata()?.len() <= HEAD_THRESHOLD {
        return Ok(true);
    }
    let mut head = Vec::with_capacity(HEAD_BYTES as usize);
    file.take(HEAD_BYTES).read_to_end(&mut head)?;
    // UTF-16 は改行の位置で切れないので、先読みしない
    if head.starts_with(b"\xFF\xFE") || head.starts_with(b"\xFE\xFF") {
        return Ok(true);
    }
    // 文字の途中で切らないよう、最後の改行までにする
    // （Shift_JIS・EUC-JP でも 0x0A が2バイト文字の一部になることはない）
    let Some(end) = head.iter().rposition(|&b| b == b'\n') else {
        return Ok(true);
    };
    let head = &head[..=end];
    let doc = match format {
        Format::Markdown => markdown::from_bytes(head),
        Format::Csv => table::delimited_from_bytes(head, b','),
        Format::Tsv => table::delimited_from_bytes(head, b'\t'),
        _ => text::from_bytes(head),
    };
    Ok(progress(&doc.pages, None))
}

/// 画像ファイルを、画像1枚だけの文書にする。
fn image_file(path: &Path) -> Result<Document, LoadError> {
    Ok(Document {
        pages: vec![crate::document::Page {
            title: None,
            blocks: vec![crate::document::Block::Image(0)],
        }],
        encoding: None,
        images: vec![limits::read_to_end_limited(
            std::fs::File::open(path)?,
            limits::MAX_IMAGE_FILE,
            "画像",
        )?],
    })
}

fn has_extension(path: &Path, ext: &str) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_text_shows_head_first() {
        let dir = std::env::temp_dir().join(format!("wviewer-head-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("big.txt");
        let line = "あいうえお abc\n";
        std::fs::write(&path, line.repeat(200_000)).unwrap();

        let mut heads = Vec::new();
        let doc = load_as(&path, Format::Text, &mut |pages, progress| {
            heads.push((
                Document {
                    pages: pages.to_vec(),
                    ..Document::default()
                }
                .to_lines()
                .len(),
                progress,
            ));
            true
        })
        .unwrap();
        assert_eq!(heads.len(), 1);
        let (head_lines, progress) = heads[0];
        assert_eq!(progress, None);
        assert!(head_lines > 1000 && (head_lines as u64) < HEAD_BYTES);
        assert_eq!(doc.to_lines().len(), 200_000);

        // 先頭を見せた所で取り消すと、全体は読まない
        let stopped = load_as(&path, Format::Text, &mut |_, _| false);
        assert!(matches!(stopped, Err(LoadError::Cancelled)));

        // 小さなファイルは先読みしない
        std::fs::write(&path, line).unwrap();
        load_as(&path, Format::Text, &mut |_, _| panic!("先読みは要らない")).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
