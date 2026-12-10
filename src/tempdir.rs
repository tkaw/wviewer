//! 自分だけが使う一時フォルダ。
//!
//! 一時フォルダ（/tmp など）はほかの利用者も書けるので、決まった名前のフォルダを使うと、
//! 先に同じ名前のフォルダやリンクを置かれて、別の場所に書かされたり中身をすり替えられたりする。
//! 名前は毎回ランダムにし、すでにあれば作り直す。Unix では自分だけが読み書きできる（0700）。

use std::io;
use std::path::PathBuf;

/// `prefix-<ランダム>` という名前の、新しい空のフォルダを一時フォルダの中に作る。
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn create(prefix: &str) -> io::Result<PathBuf> {
    let base = std::env::temp_dir();
    let mut last = None;
    for _ in 0..16 {
        let dir = base.join(format!("{prefix}-{:016x}", random()));
        #[cfg(unix)]
        let b = {
            let mut b = std::fs::DirBuilder::new();
            std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
            b
        };
        #[cfg(not(unix))]
        let b = std::fs::DirBuilder::new();
        // create_dir_all ではなく create にして、すでにあるもの（リンクを含む）は使わない
        match b.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| io::Error::other("一時フォルダを作れません")))
}

/// 推測されにくい数（標準ライブラリのハッシュの種は起動ごとにランダム）。
fn random() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    h.write_u32(std::process::id());
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirs_are_new_and_private() {
        let a = create("wviewer-test").unwrap();
        let b = create("wviewer-test").unwrap();
        assert_ne!(a, b);
        assert!(std::fs::read_dir(&a).unwrap().next().is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&a).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        std::fs::remove_dir(a).unwrap();
        std::fs::remove_dir(b).unwrap();
    }
}
