//! 細工したファイルで固まったり、メモリやディスクを使い切ったりしないための上限。
//!
//! ファイルの中身は信用しない。ZIP は中に書かれた大きさで先に確かめ（zip 爆弾）、
//! 読む時もその大きさまでしか読まない（書かれた大きさが嘘でも止まる）。

use std::io::{Read, Seek};
use std::path::Path;

use super::LoadError;

/// 画像のファイルとして読む大きさの上限。
pub const MAX_IMAGE_FILE: u64 = 256 << 20;
/// ZIP（Office 文書・EPUB）の中身を展開した時の合計の上限。
pub const MAX_ZIP_TOTAL: u64 = 1 << 30;
/// ZIP の中のファイルの数の上限。
pub const MAX_ZIP_ENTRIES: usize = 50_000;
/// ZIP の中の 1 つのファイル（XML・画像）を読む大きさの上限。
pub const MAX_ZIP_PART: u64 = 256 << 20;

/// ZIP の中のファイルの数と、展開した時の合計の大きさを確かめる。
pub fn check_zip(path: &Path) -> Result<(), LoadError> {
    let file = std::io::BufReader::new(std::fs::File::open(path)?);
    check_zip_reader(file, MAX_ZIP_TOTAL)
}

fn check_zip_reader<R: Read + Seek>(reader: R, max_total: u64) -> Result<(), LoadError> {
    let zip = zip::ZipArchive::new(reader).map_err(|e| LoadError::Broken(e.to_string()))?;
    if zip.len() > MAX_ZIP_ENTRIES {
        return Err(LoadError::Broken(format!(
            "中のファイルが多すぎます（{} 個。上限は {MAX_ZIP_ENTRIES} 個）",
            zip.len()
        )));
    }
    let total = zip.decompressed_size().unwrap_or(u128::MAX);
    if total > u128::from(max_total) {
        return Err(too_large("展開した大きさ", max_total));
    }
    Ok(())
}

/// `r` を `limit` バイトまで読む。それより長ければエラー。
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
    LoadError::Broken(format!(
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
        // 0 ばかりなので小さく縮むが、展開すると上限を超える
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
