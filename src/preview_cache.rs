//! Keep fully read previews and show them without reloading when going back to the same file.
//!
//! Moving up and down the cross-file search results would otherwise unpack PDFs and Excel files
//! from scratch every time the selection crosses files. A few recently viewed files are remembered
//! as laid out for display. They are not used if the file has been changed.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::document::{ImageSlot, Lines};
use crate::loader::Format;

/// Number of files remembered.
const MAX_ENTRIES: usize = 16;
/// Rough amount to remember (bytes). A single large document over this is not remembered.
const MAX_BYTES: usize = 128 * 1024 * 1024;

/// One preview laid out for display.
pub struct Preview {
    pub lines: Lines,
    pub page_starts: Vec<usize>,
    pub image_slots: Vec<ImageSlot>,
    pub images: Vec<Vec<u8>>,
    pub format: Format,
    pub encoding: Option<&'static str>,
    /// Search term used to compute `matches`, and the matching lines
    pub query: String,
    pub matches: Vec<usize>,
}

impl Preview {
    fn bytes(&self) -> usize {
        let lines = self.lines.heap_bytes();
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

/// Modification time and size, to see whether the file has changed.
type Stamp = (Option<SystemTime>, u64);

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok(), meta.len()))
}

#[derive(Default)]
pub struct PreviewCache {
    /// Newest last
    entries: VecDeque<Entry>,
    bytes: usize,
}

impl PreviewCache {
    /// Remember the preview of `path`. The oldest are dropped to keep the amount down.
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

    /// Take out the preview of `path`. None if the file has changed.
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
            lines: vec![text].into(),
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
        // Once taken it is no longer kept (App holds the one being shown)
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
