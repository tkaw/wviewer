//! Limits so that crafted files cannot hang the viewer or use up memory or disk.
//!
//! File contents are not trusted. ZIPs are checked first against the sizes written inside (zip bombs),
//! and reading stops at that size too (so it stops even if the written size is a lie).

use std::io::{Read, Seek};
use std::path::Path;

use super::LoadError;
use crate::lang::pick;

/// Maximum size read as an image file.
pub const MAX_IMAGE_FILE: u64 = 256 << 20;
/// Maximum total size of ZIP contents (Office documents, EPUB) when unpacked.
pub const MAX_ZIP_TOTAL: u64 = 1 << 30;
/// Maximum number of files in a ZIP.
pub const MAX_ZIP_ENTRIES: usize = 50_000;
/// Maximum size read for one file (XML, image) in a ZIP.
pub const MAX_ZIP_PART: u64 = 256 << 20;

/// Check the number of files in a ZIP and their total unpacked size.
pub fn check_zip(path: &Path) -> Result<(), LoadError> {
    let file = std::io::BufReader::new(std::fs::File::open(path)?);
    check_zip_reader(file, MAX_ZIP_TOTAL)
}

fn check_zip_reader<R: Read + Seek>(reader: R, max_total: u64) -> Result<(), LoadError> {
    let zip = zip::ZipArchive::new(reader).map_err(|e| LoadError::Broken(e.to_string()))?;
    if zip.len() > MAX_ZIP_ENTRIES {
        return Err(LoadError::Broken(tr!(
            "Too many files inside ({}; the limit is {MAX_ZIP_ENTRIES})",
            "中のファイルが多すぎます（{} 個。上限は {MAX_ZIP_ENTRIES} 個）",
            zip.len()
        )));
    }
    let total = zip.decompressed_size().unwrap_or(u128::MAX);
    if total > u128::from(max_total) {
        return Err(too_large(
            pick("Unpacked size", "展開した大きさ"),
            max_total,
        ));
    }
    Ok(())
}

/// Read `r` up to `limit` bytes. Error if it is longer.
pub fn read_to_end_limited(r: impl Read, limit: u64, what: &str) -> Result<Vec<u8>, LoadError> {
    let mut buf = Vec::new();
    r.take(limit + 1)
        .read_to_end(&mut buf)
        .map_err(|e| LoadError::Broken(format!("{what}: {e}")))?;
    if buf.len() as u64 > limit {
        return Err(too_large(what, limit));
    }
    Ok(buf)
}

pub fn too_large(what: &str, limit: u64) -> LoadError {
    LoadError::Broken(tr!(
        "{what} is too large (the limit is {} MiB; the file may be crafted)",
        "{what}が大きすぎます（上限は {} MiB。細工したファイルかもしれません）",
        limit >> 20
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn zip_with(files: &[(&str, usize)]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opt = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, len) in files {
            w.start_file(*name, opt).unwrap();
            let chunk = vec![0u8; 1 << 20];
            let mut left = *len;
            while left > 0 {
                let n = left.min(chunk.len());
                w.write_all(&chunk[..n]).unwrap();
                left -= n;
            }
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn zip_bombs_are_refused() {
        let limit = 8 << 20;
        assert!(check_zip_reader(Cursor::new(zip_with(&[("a.xml", 10)])), limit).is_ok());
        // All zeros, so it compresses small but goes over the limit when unpacked
        let bomb = zip_with(&[("a", 6 << 20), ("b", 6 << 20)]);
        assert!(bomb.len() < 1 << 20);
        assert!(check_zip_reader(Cursor::new(bomb), limit).is_err());
    }

    #[test]
    fn reads_stop_at_the_limit() {
        assert_eq!(read_to_end_limited(&b"abc"[..], 3, "x").unwrap(), b"abc");
        assert!(read_to_end_limited(&b"abcd"[..], 3, "x").is_err());
    }
}
