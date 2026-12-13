//! ディレクトリ以下のファイルを横断して検索する。
//!
//! 生のバイト列ではなく、各ローダーが取り出した表示用のテキストを検索するので、
//! Word・Excel・PowerPoint・PDF の中身も、Shift_JIS のテキストも同じように探せる。
//! 行番号はプレビューの行番号と同じなので、一致した所へそのまま飛べる。
//!
//! 検索は裏のスレッドで並列に行い、結果はファイル一覧の順に届く。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use crate::document::Lines;
use crate::loader::{self, Format};

/// これより多く一致したら打ち切る。
pub const MAX_HITS: usize = 10_000;
/// 調べるファイル数の上限（ルートを `/` にした時などの歯止め）。
const MAX_FILES: usize = 100_000;
/// 一覧に出す一致行の最大文字数。
const SNIPPET_CHARS: usize = 200;
/// 一致箇所がこれより後ろにある行は、前を省いて見せる。
const SNIPPET_FAR: usize = 20;
/// 前を省く時に、一致箇所の前に残す文字数。
const SNIPPET_BEFORE: usize = 12;

/// 1つの一致。
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    /// `Grep::files` の添字
    pub file: usize,
    /// プレビューでの行番号（0始まり）
    pub line: usize,
    /// 何ページ目（シート、スライド）にあるか（0始まり）
    pub page: usize,
    /// 一覧に出す、一致箇所のまわりの文字列
    pub text: String,
}

/// 検索スレッドから届く知らせ。
enum Event {
    /// 調べるファイルの数
    Total(usize),
    /// 1ファイル調べ終えた（一致がなくても届く。ファイル一覧の順に届く）
    File(PathBuf, Vec<(usize, usize, String)>),
}

/// 横断検索の状態。
#[derive(Default)]
pub struct Grep {
    /// 入力中の検索語（入力していなければ None）
    pub input: Option<String>,
    /// 検索中または検索済みの語
    pub query: String,
    /// 検索を始めたディレクトリ
    pub root: PathBuf,
    /// 一致のあったファイル
    pub files: Vec<PathBuf>,
    pub hits: Vec<Hit>,
    /// 選んでいる一致（hits の添字）
    pub selected: usize,
    /// 左ペインに結果を出しているか
    pub active: bool,
    /// 検索中なら（調べ終えたファイル数, 全ファイル数）。全体の数が分かるまでは 0
    pub progress: Option<(usize, usize)>,
    /// 一致が多すぎて打ち切った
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
    /// `root` 以下で `query` を探し始める。前の検索は取り消す。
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

    /// 一致のあったファイルの、検索を始めたディレクトリからの相対パス。
    pub fn display_path(&self, file: usize) -> String {
        let path = &self.files[file];
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .display()
            .to_string()
    }

    /// 届いている結果を `timeout` まで待って取り込む。何か変わったら true。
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

    /// 選択を動かす。端で止まる。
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

/// 検索スレッドを起動する。
fn spawn(root: PathBuf, query: String) -> Job {
    let (tx, events) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    std::thread::Builder::new()
        .name("grep".into())
        .spawn(move || run(&root, &query, &flag, &tx))
        .expect("検索スレッドを起動できません");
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
        // 終わった順ではなく、ファイル一覧の順に送る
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

/// `root` 以下のファイルを集める。各ディレクトリの中では、ファイルを名前順に並べてから
/// サブディレクトリに入る。隠しファイルは設定で表示する時だけ。シンボリックリンクのディレクトリには入らない。
/// 始めたディスクの外（ネットワークのドライブ、別のディスク、/proc などのカーネルのファイルシステム）には入らない。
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
        // 後に積んだものから取り出すので、逆順に積む
        subdirs.sort();
        stack.extend(subdirs.into_iter().rev());
    }
    files.truncate(MAX_FILES);
    files
}

/// ファイルのあるディスク（Unix のデバイス番号）。分からなければ None（どこでも入る）。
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

/// 1つのファイルを読み、一致した行の番号とページ番号、一覧に出す文字列を返す。読めないファイルは飛ばす。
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

/// 大文字小文字を区別せずに `query` を含む行の番号を集める。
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

/// 小文字の ASCII 検索語 `needle` が `line` に含まれるか、大文字小文字を区別せずに調べる。
/// 行ごとに小文字の複製を作らないので、大きなファイルでも速い。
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

/// 小文字の検索語 `q` が `line` の何バイト目から一致するか（大文字小文字は区別しない）。
fn find_ignore_case(line: &str, q: &str) -> Option<usize> {
    let mut lower = String::with_capacity(line.len());
    // 小文字にした文字列の各バイトが、元の行のどの位置から来たか
    let mut origin = Vec::with_capacity(line.len());
    for (i, c) in line.char_indices() {
        lower.extend(c.to_lowercase());
        origin.resize(lower.len(), i);
    }
    lower.find(q).map(|p| origin[p])
}

/// 一覧に出す文字列。前後の空白を除き、一致箇所が後ろの方なら前を「…」で省く。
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
        // 小文字にすると長さの変わる文字があっても位置がずれない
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
