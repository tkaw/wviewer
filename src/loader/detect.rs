//! Detect the format from the file contents. The extension is used as a hint.

use crate::lang::pick;
use std::fs::File;
use std::io::{self, Read, Seek};
use std::path::Path;

/// Detected format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Pdf,
    Docx,
    Xlsx,
    Pptx,
    /// E-book (EPUB)
    Epub,
    /// Legacy Office documents (.doc / .xls / .ppt)
    LegacyOffice,
    /// ZIP other than Office
    Zip,
    Csv,
    Tsv,
    Markdown,
    /// PNG, JPEG, GIF, BMP, WebP
    Image,
    Text,
    Binary,
}

impl Format {
    /// Format name shown on screen.
    pub fn label(self) -> &'static str {
        match self {
            Format::Pdf => "PDF",
            Format::Docx => "Word",
            Format::Xlsx => "Excel",
            Format::Pptx => "PowerPoint",
            Format::Epub => "EPUB",
            Format::LegacyOffice => pick("Legacy Office document", "旧形式のOffice文書"),
            Format::Zip => pick("ZIP archive", "ZIPアーカイブ"),
            Format::Csv => "CSV",
            Format::Tsv => "TSV",
            Format::Markdown => "Markdown",
            Format::Image => pick("Image", "画像"),
            Format::Text => pick("Text", "テキスト"),
            Format::Binary => pick("Binary", "バイナリ"),
        }
    }
}

/// Number of leading bytes read to decide whether a file is text.
const SNIFF_LEN: usize = 8192;

const PDF_MAGIC: &[u8] = b"%PDF-";
const ZIP_MAGIC: &[u8] = b"PK\x03\x04";
const OLE_MAGIC: &[u8] = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1";

pub fn detect(path: &Path) -> io::Result<Format> {
    // Pipes (FIFOs) and devices are not opened. Just opening them can hang, or reading may never end
    if !std::fs::metadata(path)?.is_file() {
        return Err(io::Error::other(crate::lang::pick(
            "Not a regular file, so not opened (a pipe, device or the like)",
            "ふつうのファイルではないので開きません（パイプやデバイスなど）",
        )));
    }
    let mut file = File::open(path)?;
    let mut head = Vec::with_capacity(SNIFF_LEN);
    (&mut file).take(SNIFF_LEN as u64).read_to_end(&mut head)?;

    if is_image(&head) {
        return Ok(Format::Image);
    }
    if head.starts_with(PDF_MAGIC) {
        return Ok(Format::Pdf);
    }
    if head.starts_with(OLE_MAGIC) {
        return Ok(Format::LegacyOffice);
    }
    if head.starts_with(ZIP_MAGIC) {
        file.rewind()?;
        return Ok(detect_zip(file));
    }
    // UTF-16 contains NULs, so check the BOM first
    if head.starts_with(b"\xFF\xFE") || head.starts_with(b"\xFE\xFF") {
        return Ok(text_format(path));
    }
    if head.contains(&0) {
        return Ok(Format::Binary);
    }
    Ok(text_format(path))
}

fn is_image(head: &[u8]) -> bool {
    head.starts_with(b"\x89PNG\r\n\x1a\n")
        || head.starts_with(b"\xFF\xD8\xFF")
        || head.starts_with(b"GIF87a")
        || head.starts_with(b"GIF89a")
        || head.starts_with(b"BM") && head.len() > 14
        || head.len() >= 12 && head.starts_with(b"RIFF") && &head[8..12] == b"WEBP"
}

/// Office Open XML is recognized by fixed file names inside the ZIP.
fn detect_zip<R: Read + Seek>(reader: R) -> Format {
    let Ok(archive) = zip::ZipArchive::new(reader) else {
        return Format::Binary;
    };
    for name in archive.file_names().flatten() {
        match name.as_ref() {
            "word/document.xml" => return Format::Docx,
            "xl/workbook.xml" => return Format::Xlsx,
            "ppt/presentation.xml" => return Format::Pptx,
            "META-INF/container.xml" => return Format::Epub,
            _ => {}
        }
    }
    Format::Zip
}

/// The kind of text is decided by extension.
fn text_format(path: &Path) -> Format {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "csv" => Format::Csv,
        "tsv" => Format::Tsv,
        "md" | "markdown" => Format::Markdown,
        _ => Format::Text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn zip_with(names: &[&str]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in names {
            w.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(b"<x/>").unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    fn detect_bytes(name: &str, bytes: &[u8]) -> Format {
        let dir = std::env::temp_dir().join(format!("wviewer-detect-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        let f = detect(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        f
    }

    #[test]
    fn detects_by_content_not_extension() {
        // Decide by content even if the extension is different
        assert_eq!(detect_bytes("a.txt", b"%PDF-1.7\n..."), Format::Pdf);
        assert_eq!(
            detect_bytes(
                "noext",
                &zip_with(&["[Content_Types].xml", "word/document.xml"])
            ),
            Format::Docx
        );
        assert_eq!(
            detect_bytes("b.zip", &zip_with(&["xl/workbook.xml"])),
            Format::Xlsx
        );
        assert_eq!(
            detect_bytes("c.bin", &zip_with(&["ppt/presentation.xml"])),
            Format::Pptx
        );
        assert_eq!(
            detect_bytes("d.docx", &zip_with(&["other.txt"])),
            Format::Zip
        );
        assert_eq!(detect_bytes("e.xls", OLE_MAGIC), Format::LegacyOffice);
        assert_eq!(
            detect_bytes("f.zip", &zip_with(&["mimetype", "META-INF/container.xml"])),
            Format::Epub
        );
    }

    #[test]
    fn text_and_binary() {
        assert_eq!(detect_bytes("data.json", b"{\"a\": 1}"), Format::Text);
        assert_eq!(detect_bytes("x.CSV", "名前,年齢\n".as_bytes()), Format::Csv);
        assert_eq!(detect_bytes("x.md", b"# hi"), Format::Markdown);
        assert_eq!(
            detect_bytes("prog", b"\x7fELF\x02\x01\x00\x00"),
            Format::Binary
        );
        assert_eq!(detect_bytes("empty", b""), Format::Text);
        assert_eq!(detect_bytes("pic", b"\x89PNG\r\n\x1a\n\0\0"), Format::Image);
        assert_eq!(
            detect_bytes("pic.dat", b"\xFF\xD8\xFF\xE0\0\x10JFIF"),
            Format::Image
        );
        assert_eq!(detect_bytes("u16.txt", b"\xFF\xFEa\x00b\x00"), Format::Text);
    }
}
