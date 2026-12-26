//! Loaders for each file format. Dispatched by extension.

mod detect;
mod epub;
mod limits;
pub(crate) mod markdown;
mod ooxml;
mod pdf;
mod table;
mod text;

use std::path::Path;

use crate::document::{Document, Page};

pub use detect::Format;
#[allow(unused_imports)]
pub use epub::{Book, TocEntry, chapter_path, extract as extract_epub};

/// Load failure.
#[derive(Debug)]
pub enum LoadError {
    /// Format that cannot be shown
    Unsupported(Format),
    /// Error while loading
    Io(std::io::Error),
    /// The file contents are broken or cannot be read
    Broken(String),
    /// Loading stopped partway (another file was selected and so on)
    Cancelled,
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Unsupported(
                fmt @ (Format::Pdf | Format::Docx | Format::Xlsx | Format::Pptx),
            ) => f.write_str(&tr!(
                "{} cannot be shown yet (planned)",
                "{} はまだ表示できません（対応予定）",
                fmt.label()
            )),
            LoadError::Unsupported(fmt) => f.write_str(&tr!(
                "{} cannot be shown",
                "{} は表示できません",
                fmt.label()
            )),
            LoadError::Io(e) => {
                f.write_str(&tr!("Failed to read: {e}", "読み込みに失敗しました: {e}"))
            }
            LoadError::Broken(e) => f.write_str(&tr!(
                "Could not read the file: {e}",
                "ファイルを読めませんでした: {e}"
            )),
            LoadError::Cancelled => f.write_str(crate::lang::pick(
                "Loading cancelled",
                "読み込みを中止しました",
            )),
        }
    }
}

impl From<std::io::Error> for LoadError {
    fn from(e: std::io::Error) -> Self {
        LoadError::Io(e)
    }
}

/// Function that receives loading progress. Returning false stops loading.
///
/// Arguments are the contents so far and, for formats read page by page, (pages read, total pages).
/// None when showing just the start of a large file first.
pub type Progress<'a> = &'a mut dyn FnMut(&[Page], Option<(usize, usize)>) -> bool;

/// Text-like files larger than this are shown from a first read of the start.
const HEAD_THRESHOLD: u64 = 1 << 20;
/// Leading bytes read first (a few thousand lines; enough for the first screen).
const HEAD_BYTES: u64 = 256 * 1024;

/// Detect the format from the contents and load it with the matching loader.
pub fn load(path: &Path) -> Result<(Format, Document), LoadError> {
    let format = detect(path)?;
    Ok((format, load_as(path, format, &mut |_, _| true)?))
}

/// Detect the format from the contents.
pub fn detect(path: &Path) -> Result<Format, LoadError> {
    Ok(detect::detect(path)?)
}

/// Load with an already detected format. Formats with many pages (PDF) pass progress to `progress`.
pub fn load_as(path: &Path, format: Format, progress: Progress) -> Result<Document, LoadError> {
    if matches!(
        format,
        Format::Text | Format::Markdown | Format::Csv | Format::Tsv
    ) && !show_head(path, format, progress)?
    {
        return Err(LoadError::Cancelled);
    }
    // ZIP formats get their unpacked size checked first (zip bombs)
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
        // Of the legacy formats, only Excel (.xls) can be read
        Format::LegacyOffice if has_extension(path, "xls") => {
            table::load_workbook(path, table::Workbook::Xls, progress)?
        }
        other => return Err(LoadError::Unsupported(other)),
    };
    Ok(doc)
}

/// For a large text-like file, read only the first few thousand lines and pass them to `progress`.
/// They are replaced once the whole file is read. Returns what `progress` returned (true to go on).
fn show_head(path: &Path, format: Format, progress: Progress) -> Result<bool, LoadError> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    if file.metadata()?.len() <= HEAD_THRESHOLD {
        return Ok(true);
    }
    let mut head = Vec::with_capacity(HEAD_BYTES as usize);
    file.take(HEAD_BYTES).read_to_end(&mut head)?;
    // UTF-16 cannot be cut at line breaks, so it is not read ahead
    if head.starts_with(b"\xFF\xFE") || head.starts_with(b"\xFE\xFF") {
        return Ok(true);
    }
    // Cut at the last line break so as not to cut through a character
    // (0x0A is never part of a double-byte character in Shift_JIS or EUC-JP either)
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

/// Turn an image file into a document with just that one image.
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
            crate::lang::pick("Image", "画像"),
        )?],
        math: Vec::new(),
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

        // Cancelling once the start is shown means the whole file is not read
        let stopped = load_as(&path, Format::Text, &mut |_, _| false);
        assert!(matches!(stopped, Err(LoadError::Cancelled)));

        // Small files are not read ahead
        std::fs::write(&path, line).unwrap();
        load_as(&path, Format::Text, &mut |_, _| panic!("先読みは要らない")).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
