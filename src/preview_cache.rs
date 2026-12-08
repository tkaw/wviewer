//! 読み終えたプレビューを取っておき、同じファイルに戻った時に読み直さずに出す。
//!
//! 横断検索の結果を上下に動かすと、ファイルをまたぐたびに PDF や Excel を
//! 最初から展開し直すことになる。最近見たいくつかのファイルは、表示用に展開した
//! 状態のまま覚えておく。ファイルが書き換えられていたら使わない。

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::document::ImageSlot;
use crate::loader::Format;

/// 覚えておくファイルの数。
const MAX_ENTRIES: usize = 16;
/// 覚えておく量の目安（バイト）。大きな文書1つでこれを超えるなら覚えない。
const MAX_BYTES: usize = 128 * 1024 * 1024;

/// 表示用に展開したプレビュー1つ分。
pub struct Preview {
    pub lines: Vec<String>,
    pub page_starts: Vec<usize>,
    pub image_slots: Vec<ImageSlot>,
    pub images: Vec<Vec<u8>>,
    pub format: Format,
    pub encoding: Option<&'static str>,
    /// `matches` を求めた時の検索語と、一致した行
    pub query: String,
    pub matches: Vec<usize>,
}

impl Preview {
    fn bytes(&self) -> usize {
        let lines: usize = self
            .lines
            .iter()
            .map(|l| l.capacity() + std::mem::size_of::<String>())
            .sum();
        let images: usize = self.images.iter().map(Vec::len).sum();
        lines + images + self.matches.len() * std::mem::size_of::<usize>()
    }
}

struct Entry {
    path: PathBuf,
    stamp: Stamp,
    bytes: usize,
    preview: Preview,
}

/// ファイルが変わっていないかを見るための、更新時刻と大きさ。
type Stamp = (Option<SystemTime>, u64);

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok(), meta.len()))
}

#[derive(Default)]
pub struct PreviewCache {
    /// 新しいものが後ろ
    entries: VecDeque<Entry>,
    bytes: usize,
}

impl PreviewCache {
    /// `path` のプレビューを覚える。古いものから捨てて量を抑える。
    pub fn put(&mut self, path: PathBuf, preview: Preview) {
        self.remove(&path);
        let Some(stamp) = stamp(&path) else {
            return;
        };
        let bytes = preview.bytes();
        if bytes > MAX_BYTES {
            return;
        }
        while self.entries.len() >= MAX_ENTRIES || self.bytes + bytes > MAX_BYTES {
            let Some(old) = self.entries.pop_front() else {
                break;
            };
            self.bytes -= old.bytes;
        }
        self.bytes += bytes;
        self.entries.push_back(Entry {
            path,
            stamp,
            bytes,
            preview,
        });
    }

    /// `path` のプレビューを取り出す。ファイルが変わっていれば None。
    pub fn take(&mut self, path: &Path) -> Option<Preview> {
        let entry = self.remove(path)?;
        (stamp(path) == Some(entry.stamp)).then_some(entry.preview)
    }

    fn remove(&mut self, path: &Path) -> Option<Entry> {
        let i = self.entries.iter().position(|e| e.path == path)?;
        let entry = self.entries.remove(i)?;
        self.bytes -= entry.bytes;
        Some(entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(text: &str) -> Preview {
        Preview {
            lines: vec![text.to_string()],
            page_starts: Vec::new(),
            image_slots: Vec::new(),
            images: Vec::new(),
            format: Format::Text,
            encoding: None,
            query: String::new(),
            matches: Vec::new(),
        }
    }

    #[test]
    fn returns_a_preview_until_the_file_changes() {
        let dir = std::env::temp_dir().join(format!("wviewer-cache-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        std::fs::write(&path, "one").unwrap();

        let mut cache = PreviewCache::default();
        cache.put(path.clone(), preview("one"));
        assert_eq!(cache.take(&path).unwrap().lines, vec!["one"]);
        // 取り出したら残らない（表示中のものは App が持つ）
        assert!(cache.take(&path).is_none());

        cache.put(path.clone(), preview("one"));
        std::fs::write(&path, "changed!").unwrap();
        assert!(cache.take(&path).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn forgets_the_oldest_entries() {
        let dir = std::env::temp_dir().join(format!("wviewer-cache2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut cache = PreviewCache::default();
        let paths: Vec<PathBuf> = (0..MAX_ENTRIES + 2)
            .map(|i| {
                let p = dir.join(format!("{i}.txt"));
                std::fs::write(&p, "x").unwrap();
                cache.put(p.clone(), preview("x"));
                p
            })
            .collect();
        assert!(cache.take(&paths[0]).is_none());
        assert!(cache.take(&paths[1]).is_none());
        assert!(cache.take(&paths[2]).is_some());
        assert!(cache.take(paths.last().unwrap()).is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
