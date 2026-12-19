//! Search across the files under a directory.
//!
//! The display text each loader extracts is searched, not the raw bytes, so the contents of
//! Word, Excel, PowerPoint and PDF files and Shift_JIS text can all be found the same way.
//! Line numbers are the preview's line numbers, so a match can be jumped to directly.
//!
//! The search runs in parallel on background threads, and results arrive in file-list order.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use crate::document::Lines;
use crate::loader::{self, Format};

/// Stop after this many matches.
pub const MAX_HITS: usize = 10_000;
/// Maximum number of files to look at (a brake for cases such as a root of `/`).
const MAX_FILES: usize = 100_000;
/// Maximum characters of a matching line shown in the list.
const SNIPPET_CHARS: usize = 200;
/// Lines whose match is further in than this are shown with the start cut off.
const SNIPPET_FAR: usize = 20;
/// Characters kept before the match when the start is cut off.
const SNIPPET_BEFORE: usize = 12;

/// One match.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    /// Index into `Grep::files`
    pub file: usize,
    /// Line number in the preview (from 0)
    pub line: usize,
    /// Page (sheet, slide) it is on (from 0)
    pub page: usize,
    /// Text around the match, shown in the list
    pub text: String,
}

/// Messages from the search threads.
enum Event {
    /// Number of files to look at
    Total(usize),
    /// One file has been searched (sent even with no match; arrives in file-list order)
    File(PathBuf, Vec<(usize, usize, String)>),
}

/// Cross-file search state.
#[derive(Default)]
pub struct Grep {
    /// Search term being typed (None if not typing)
    pub input: Option<String>,
    /// Term being searched or already searched
    pub query: String,
    /// Directory the search started from
    pub root: PathBuf,
    /// Files with matches
    pub files: Vec<PathBuf>,
    pub hits: Vec<Hit>,
    /// Selected match (index into hits)
    pub selected: usize,
    /// Whether results are shown in the left pane
    pub active: bool,
    /// While searching, (files searched, total files). The total is 0 until it is known
    pub progress: Option<(usize, usize)>,
    /// Stopped because there were too many matches
    pub truncated: bool,
    job: Option<Job>,
}

struct Job {
    events: Receiver<Event>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

impl Grep {
    /// Start looking for `query` under `root`. Cancels the previous search.
    pub fn start(&mut self, root: PathBuf, query: String) {
        self.job = None;
        self.files.clear();
        self.hits.clear();
        self.selected = 0;
        self.truncated = false;
        self.progress = Some((0, 0));
        self.active = true;
        self.job = Some(spawn(root.clone(), query.clone()));
        self.root = root;
        self.query = query;
    }

    pub fn searching(&self) -> bool {
        self.job.is_some()
    }

    pub fn selected_hit(&self) -> Option<&Hit> {
        self.hits.get(self.selected)
    }

    /// Path of a file with matches, relative to the directory the search started from.
    pub fn display_path(&self, file: usize) -> String {
        let path = &self.files[file];
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .display()
            .to_string()
    }

    /// Wait up to `timeout` for results and take them in. true if anything changed.
    pub fn poll(&mut self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut changed = false;
        while let Some(job) = &self.job {
            let left = deadline.saturating_duration_since(Instant::now());
            let event = match job.events.try_recv() {
                Ok(e) => e,
                Err(mpsc::TryRecvError::Empty) if !left.is_zero() => {
                    match job.events.recv_timeout(left) {
                        Ok(e) => e,
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => {
                            self.finish();
                            return true;
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.finish();
                    return true;
                }
            };
            changed = true;
            match event {
                Event::Total(n) => self.progress = Some((0, n)),
                Event::File(path, hits) => {
                    if let Some((done, _)) = &mut self.progress {
                        *done += 1;
                    }
                    if hits.is_empty() {
                        continue;
                    }
                    let file = self.files.len();
                    self.files.push(path);
                    for (line, page, text) in hits {
                        self.hits.push(Hit {
                            file,
                            line,
                            page,
                            text,
                        });
                    }
                    if self.hits.len() >= MAX_HITS {
                        self.hits.truncate(MAX_HITS);
                        self.truncated = true;
                        self.finish();
                    }
                }
            }
        }
        changed
    }

    fn finish(&mut self) {
        self.job = None;
        self.progress = None;
    }

    /// Move the selection. Stops at the ends.
    pub fn move_selection(&mut self, delta: isize) -> bool {
        if self.hits.is_empty() {
            return false;
        }
        let max = self.hits.len() as isize - 1;
        let next = (self.selected as isize + delta).clamp(0, max) as usize;
        let moved = next != self.selected;
        self.selected = next;
        moved
    }
}

/// Start the search thread.
fn spawn(root: PathBuf, query: String) -> Job {
    let (tx, events) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    std::thread::Builder::new()
        .name("grep".into())
        .spawn(move || run(&root, &query, &flag, &tx))
        .expect("cannot start the search thread");
    Job { events, cancel }
}

fn run(root: &Path, query: &str, cancel: &AtomicBool, tx: &Sender<Event>) {
    let files = collect_files(root, cancel);
    if tx.send(Event::Total(files.len())).is_err() {
        return;
    }
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism()
        .map_or(2, |n| n.get())
        .clamp(1, 8);
    let (done_tx, done_rx) = mpsc::channel();
    std::thread::scope(|s| {
        for _ in 0..workers {
            let done_tx = done_tx.clone();
            let (files, next) = (&files, &next);
            s.spawn(move || {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= files.len() || cancel.load(Ordering::SeqCst) {
                        break;
                    }
                    let hits = search_file(&files[i], query, cancel);
                    if done_tx.send((i, hits)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(done_tx);
        // Send in file-list order, not in the order they finish
        let mut pending = BTreeMap::new();
        let mut emit = 0;
        for (i, hits) in done_rx {
            pending.insert(i, hits);
            while let Some(hits) = pending.remove(&emit) {
                if tx.send(Event::File(files[emit].clone(), hits)).is_err() {
                    cancel.store(true, Ordering::SeqCst);
                }
                emit += 1;
            }
        }
    });
}

/// Collect the files under `root`. Within each directory, files are taken in name order before
/// going into subdirectories. Hidden files only when the config shows them. Symlinked directories are not entered.
/// Nothing outside the starting disk is entered (network drives, other disks, kernel file systems such as /proc).
fn collect_files(root: &Path, cancel: &AtomicBool) -> Vec<PathBuf> {
    let show_hidden = crate::config::get().show_hidden;
    let root_dev = device(root);
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::SeqCst) || files.len() >= MAX_FILES {
            break;
        }
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut here = Vec::new();
        let mut subdirs = Vec::new();
        for entry in read.filter_map(Result::ok) {
            let name = entry.file_name();
            if !show_hidden && name.to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                if root_dev.is_some() && device(&path) != root_dev {
                    continue;
                }
                subdirs.push(path);
            } else if path.is_file() {
                here.push(path);
            }
        }
        here.sort();
        files.extend(here);
        // Pushed in reverse, since the last pushed comes out first
        subdirs.sort();
        stack.extend(subdirs.into_iter().rev());
    }
    files.truncate(MAX_FILES);
    files
}

/// Disk the file is on (Unix device number). None if unknown (anything may be entered).
fn device(path: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::symlink_metadata(path).ok().map(|m| m.dev())
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

/// Read one file and return the line and page numbers of matching lines and the text for the list. Unreadable files are skipped.
pub fn search_file(path: &Path, query: &str, cancel: &AtomicBool) -> Vec<(usize, usize, String)> {
    let Ok(format) = loader::detect(path) else {
        return Vec::new();
    };
    if format == Format::Image {
        return Vec::new();
    }
    let Ok(doc) = loader::load_as(path, format, &mut |_, _| !cancel.load(Ordering::SeqCst)) else {
        return Vec::new();
    };
    let rendered = doc.into_rendered();
    let (lines, starts) = (&rendered.lines, &rendered.page_starts);
    let q = query.to_lowercase();
    matching_lines(lines, query)
        .into_iter()
        .map(|i| {
            let page = starts.partition_point(|&s| s <= i).saturating_sub(1);
            (i, page, snippet(&lines[i], &q))
        })
        .collect()
}

/// Collect the numbers of lines containing `query`, ignoring case.
pub fn matching_lines(lines: &Lines, query: &str) -> Vec<usize> {
    if query.is_empty() {
        return Vec::new();
    }
    let q = query.to_lowercase();
    let hit: fn(&str, &str) -> bool = if q.is_ascii() {
        contains_ascii_ignore_case
    } else {
        |line, q| line.to_lowercase().contains(q)
    };
    lines
        .iter()
        .enumerate()
        .filter(|(_, l)| hit(l, &q))
        .map(|(i, _)| i)
        .collect()
}

/// Whether the lower-case ASCII term `needle` is in `line`, ignoring case.
/// No lower-case copy is made per line, so it is fast on large files too.
pub fn contains_ascii_ignore_case(line: &str, needle: &str) -> bool {
    let (hay, n) = (line.as_bytes(), needle.as_bytes());
    let Some((&first, rest)) = n.split_first() else {
        return true;
    };
    let upper = first.to_ascii_uppercase();
    hay.iter().enumerate().any(|(i, &b)| {
        (b == first || b == upper)
            && hay
                .get(i + 1..i + n.len())
                .is_some_and(|h| h.eq_ignore_ascii_case(rest))
    })
}

/// Byte offset in `line` where the lower-case term `q` matches (ignoring case).
fn find_ignore_case(line: &str, q: &str) -> Option<usize> {
    let mut lower = String::with_capacity(line.len());
    // For each byte of the lower-cased string, where in the original line it came from
    let mut origin = Vec::with_capacity(line.len());
    for (i, c) in line.char_indices() {
        lower.extend(c.to_lowercase());
        origin.resize(lower.len(), i);
    }
    lower.find(q).map(|p| origin[p])
}

/// Text shown in the list. Surrounding spaces removed, and the start cut to "…" if the match is far in.
fn snippet(line: &str, q: &str) -> String {
    let line = line.trim();
    let start = find_ignore_case(line, q)
        .map(|pos| line[..pos].chars().count())
        .unwrap_or(0);
    let skip = if start > SNIPPET_FAR {
        start - SNIPPET_BEFORE
    } else {
        0
    };
    let mut text: String = if skip > 0 {
        "…".into()
    } else {
        String::new()
    };
    text.extend(line.chars().skip(skip).take(SNIPPET_CHARS));
    crate::width::sanitize(&text, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_search_ignores_case() {
        assert!(contains_ascii_ignore_case("Hello World", "world"));
        assert!(contains_ascii_ignore_case("日本語 APPLE です", "apple"));
        assert!(contains_ascii_ignore_case("abc", ""));
        assert!(!contains_ascii_ignore_case("wor", "world"));
        assert!(!contains_ascii_ignore_case("日本語", "a"));
    }

    #[test]
    fn snippet_keeps_the_match_visible() {
        assert_eq!(
            snippet("   short Apple line  ", "apple"),
            "short Apple line"
        );
        let long = format!("{}ここに一致{}", "あ".repeat(50), "い".repeat(300));
        let s = snippet(&long, "一致");
        assert!(s.starts_with("…あああ"), "{s}");
        assert!(s.contains("ここに一致"));
        assert_eq!(s.chars().count(), 1 + SNIPPET_CHARS);
        // Positions stay right even with characters whose length changes when lower-cased
        assert_eq!(find_ignore_case("İİİx", "x"), Some(6));
    }

    #[test]
    fn searches_extracted_text_across_files_in_order() {
        let dir = std::env::temp_dir().join(format!("wviewer-grep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::create_dir_all(dir.join(".hidden")).unwrap();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        std::fs::copy(fixtures.join("sample.xlsx"), dir.join("sub/sales.xlsx")).unwrap();
        std::fs::write(dir.join("b.txt"), "りんご\nみかん\nりんごジュース\n").unwrap();
        let (sjis, _, _) = encoding_rs::SHIFT_JIS.encode("見積\r\nりんご 3個\r\n");
        std::fs::write(dir.join("a.txt"), &sjis).unwrap();
        std::fs::write(dir.join(".hidden/c.txt"), "りんご\n").unwrap();
        std::fs::copy(fixtures.join("sample.png"), dir.join("pic.png")).unwrap();

        let mut grep = Grep::default();
        grep.start(dir.clone(), "りんご".into());
        while grep.searching() {
            grep.poll(Duration::from_secs(30));
        }
        let names: Vec<_> = (0..grep.files.len())
            .map(|i| grep.display_path(i).replace(std::path::MAIN_SEPARATOR, "/"))
            .collect();
        assert_eq!(names, vec!["a.txt", "b.txt", "sub/sales.xlsx"]);
        assert_eq!(
            grep.hits[0],
            Hit {
                file: 0,
                line: 1,
                page: 0,
                text: "りんご 3個".into()
            }
        );
        assert_eq!(grep.hits[1].line, 0);
        assert_eq!(grep.hits[2].text, "りんごジュース");
        assert!(grep.hits[3].text.contains("りんご"), "{:?}", grep.hits);
        assert_eq!(grep.progress, None);
        assert!(!grep.truncated);

        std::fs::remove_dir_all(dir).unwrap();
    }
}
