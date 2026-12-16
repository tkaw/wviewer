//! ソースコードの色付け（syntect）。
//!
//! - 言語の定義は、よく使う言語だけを選んで `assets/syntaxes.packdump` に入れて埋め込む
//!   （syntect の既定の 75 言語では 370 KB、選んだもので 160 KB。作り方は scripts/gen-syntaxes）。
//! - 色を付けるのは画面に見えている行だけ。ただし行の色は前の行からの続き（複数行のコメントや文字列）で
//!   決まるので、裏のスレッドがファイルの頭から読み進め、`BLOCK` 行ごとの読み取りの状態を残していく。
//!   見えている行は、その手前の状態から読み直して色を決める。裏で読み終える前の所は色なしで見せる。
//! - 大きすぎるファイル（`MAX_BYTES` 超）や、1行が長すぎるファイル（圧縮された JS など）には色を付けない。
//!   正規表現の照合が遅い（1 秒に 0.5 MB ほど）ので、画面が固まらないようにするため。
//!
//! 色の種類（`Class`）だけを決め、実際の色は TUI（設定の [colors]）と GUI（明暗のテーマ）が決める。

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

/// 埋め込む言語の定義（scripts/gen-syntaxes で作る）。
static PACKDUMP: &[u8] = include_bytes!("../assets/syntaxes.packdump");

/// これより大きなファイルには色を付けない。
pub const MAX_BYTES: usize = 2 << 20;
/// 1行がこれより長い行のあるファイルには色を付けない。
pub const MAX_LINE: usize = 10_000;
/// 読み取りの状態を残す間隔（行）。見えている行の色は、手前の状態からこの行数以内を読み直して決める。
const BLOCK: usize = 64;
/// 色を決めた行を、ブロック単位でいくつまで取っておくか（画面数枚分）。
const CACHE_BLOCKS: usize = 16;
/// 裏で読むのにこれより時間のかかったブロックは、画面の側で読み直さずに色なしで見せる
/// （正規表現の後戻りが多くなるよう細工した行で、画面が固まらないように）。
const SLOW_BLOCK: std::time::Duration = std::time::Duration::from_millis(100);

/// 色の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Comment,
    String,
    /// 数・true/false・エスケープ文字など
    Constant,
    Keyword,
    Type,
    /// 関数名、属性名、設定のキー
    Function,
    /// HTML/XML のタグ、TOML の表の見出し
    Tag,
    /// 差分の追加行
    Inserted,
    /// 差分の削除行
    Deleted,
}

impl Class {
    pub const ALL: [Class; 9] = [
        Class::Comment,
        Class::String,
        Class::Constant,
        Class::Keyword,
        Class::Type,
        Class::Function,
        Class::Tag,
        Class::Inserted,
        Class::Deleted,
    ];
}

/// 行の中の、色を付ける範囲（バイト位置）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub class: Class,
}

/// スコープ名の頭と色の種類。内側のスコープから順に、最初に当てはまったもので決める。
/// None は「色を付けない」（`keyword.operator` の `=` や `+` まで色を付けると読みにくい）。
const RULES: &[(&str, Option<Class>)] = &[
    ("comment", Some(Class::Comment)),
    ("constant.character.escape", Some(Class::Constant)),
    ("string", Some(Class::String)),
    ("constant", Some(Class::Constant)),
    ("keyword.operator.word", Some(Class::Keyword)),
    ("keyword.operator", None),
    ("keyword", Some(Class::Keyword)),
    // storage.type は宣言の語（fn・def・class・let）と組み込みの型（int・i32）の両方に使われるので、
    // 予約語の色にそろえる。型の色は型の名前（entity.name.type・support.type）に付ける
    ("storage", Some(Class::Keyword)),
    ("entity.name.function", Some(Class::Function)),
    ("entity.name.tag", Some(Class::Tag)),
    ("entity.name.section", Some(Class::Tag)),
    ("entity.name", Some(Class::Type)),
    ("entity.other.attribute-name", Some(Class::Function)),
    ("entity.other.inherited-class", Some(Class::Type)),
    ("support.function", Some(Class::Function)),
    ("support.type", Some(Class::Type)),
    ("support.class", Some(Class::Type)),
    ("support.constant", Some(Class::Constant)),
    ("support.macro", Some(Class::Function)),
    ("variable.annotation", Some(Class::Function)),
    ("variable.function", Some(Class::Function)),
    ("variable.other.key", Some(Class::Function)),
    ("variable.language", Some(Class::Keyword)),
    ("markup.inserted", Some(Class::Inserted)),
    ("markup.deleted", Some(Class::Deleted)),
    ("markup.heading", Some(Class::Tag)),
    ("meta.diff.header", Some(Class::Tag)),
    ("meta.diff.range", Some(Class::Tag)),
    ("meta.mapping.key", Some(Class::Function)),
];

fn syntaxes() -> &'static SyntaxSet {
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(|| syntect::dumps::from_binary(PACKDUMP))
}

fn rules() -> &'static [(Scope, Option<Class>)] {
    static RULES_BUILT: OnceLock<Vec<(Scope, Option<Class>)>> = OnceLock::new();
    RULES_BUILT.get_or_init(|| {
        RULES
            .iter()
            .filter_map(|&(name, class)| Some((Scope::new(name).ok()?, class)))
            .collect()
    })
}

/// スコープの積み重なりから色を決める。
fn classify(stack: &[Scope]) -> Option<Class> {
    let rules = rules();
    for scope in stack.iter().rev() {
        if let Some(&(_, class)) = rules.iter().find(|(p, _)| p.is_prefix_of(*scope)) {
            return class;
        }
    }
    None
}

/// ファイル名（と先頭の行）から言語を選ぶ。色を付けない（知らない言語・ただの文章）なら None。
pub fn language(path: &Path, first_line: &str) -> Option<&'static SyntaxReference> {
    let set = syntaxes();
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let found = set
        .find_syntax_by_extension(name)
        .or_else(|| set.find_syntax_by_extension(ext))
        .or_else(|| {
            set.find_syntax_by_extension(&ext.to_ascii_lowercase())
                .filter(|_| !ext.is_empty())
        })
        .or_else(|| set.find_syntax_by_first_line(first_line));
    found.filter(|s| s.name != "Plain Text")
}

/// 読み取りの状態（その行を読む前）。
#[derive(Clone)]
struct Checkpoint {
    parse: ParseState,
    scopes: ScopeStack,
}

/// 裏のスレッドと分け合うもの。
struct Shared {
    /// 選んだ言語（裏のスレッドが決める）
    syntax: OnceLock<&'static SyntaxReference>,
    /// `BLOCK` 行ごとの状態。`checkpoints[b]` は `b * BLOCK` 行目を読む前
    checkpoints: Mutex<Vec<Checkpoint>>,
    /// 言語が分からなかった、または読み取りに失敗した（そこから先は色を付けない）
    failed: AtomicBool,
    /// 最後まで読んだ
    done: AtomicBool,
    /// 読むのに時間のかかったブロック
    slow: Mutex<Vec<usize>>,
    /// 表示を切り替えたので、読むのをやめる
    stop: AtomicBool,
}

/// 1つのファイルの色付け。
pub struct Highlighter {
    lines: usize,
    shared: Arc<Shared>,
    /// 色を決めたブロック（ブロック番号、各行の範囲）。新しいものほど後ろ
    cache: Vec<(usize, Vec<Vec<Span>>)>,
    /// 裏で読み終えておらず、色なしで見せたブロックのうち最初のもの
    waiting: Option<usize>,
}

impl Drop for Highlighter {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

impl Highlighter {
    /// `path` の言語で色付けを始める。`lines` は表示する行（改行なし）。
    /// 大きすぎる、長すぎる行がある時は None。言語は裏のスレッドで選ぶ（言語の定義を広げるのに
    /// 数 ms かかるので、画面を待たせない）。言語が分からなければ、色を付けないまま終わる。
    pub fn new<'a>(path: &Path, lines: impl ExactSizeIterator<Item = &'a str>) -> Option<Self> {
        let count = lines.len();
        let mut text = String::new();
        for (i, l) in lines.enumerate() {
            if l.len() > MAX_LINE || text.len() + l.len() > MAX_BYTES {
                return None;
            }
            if i > 0 {
                text.push('\n');
            }
            text.push_str(l);
        }
        let shared = Arc::new(Shared {
            syntax: OnceLock::new(),
            checkpoints: Mutex::new(Vec::new()),
            failed: AtomicBool::new(false),
            done: AtomicBool::new(false),
            slow: Mutex::new(Vec::new()),
            stop: AtomicBool::new(false),
        });
        let worker = Arc::clone(&shared);
        let path = path.to_path_buf();
        std::thread::Builder::new()
            .name("syntax".into())
            .spawn(move || {
                let first = text.lines().next().unwrap_or("");
                match language(&path, first) {
                    Some(syntax) => {
                        let _ = worker.syntax.set(syntax);
                        scan(syntax, &text, &worker);
                    }
                    None => worker.failed.store(true, Ordering::Relaxed),
                }
            })
            .ok()?;
        Some(Highlighter {
            lines: count,
            shared,
            cache: Vec::new(),
            waiting: None,
        })
    }

    /// 言語の名前。まだ選んでいない、または分からなければ None。
    pub fn name(&self) -> Option<&'static str> {
        self.shared.syntax.get().map(|s| s.name.as_str())
    }

    /// `i` 行目の色の範囲。`line` で表示中の行を受け取る（`new` に渡したものと同じ並び）。
    /// 裏でまだそこまで読めていなければ None（後で `ready` が true になる）。
    pub fn line<'s, 'l>(
        &'s mut self,
        i: usize,
        line: &dyn Fn(usize) -> Option<&'l str>,
    ) -> Option<&'s [Span]> {
        if i >= self.lines {
            return None;
        }
        let block = i / BLOCK;
        let pos = match self.cache.iter().position(|(b, _)| *b == block) {
            Some(p) => p,
            None => {
                let Some(spans) = self.compute(block, line) else {
                    if self.waiting.is_none_or(|w| block < w) {
                        self.waiting = Some(block);
                    }
                    return None;
                };
                if self.cache.len() >= CACHE_BLOCKS {
                    self.cache.remove(0);
                }
                self.cache.push((block, spans));
                self.cache.len() - 1
            }
        };
        self.cache[pos].1.get(i % BLOCK).map(Vec::as_slice)
    }

    /// 色なしで見せた所が、裏で読めて色を付けられるようになったか。
    pub fn ready(&self) -> bool {
        self.waiting.is_some_and(|w| {
            self.shared.failed.load(Ordering::Relaxed)
                || self.shared.done.load(Ordering::Relaxed)
                || self
                    .shared
                    .checkpoints
                    .lock()
                    .map_or(true, |c| c.len() > w + 1)
        })
    }

    /// 裏で読み進めるのを待っているか。
    pub fn waiting(&self) -> bool {
        self.waiting.is_some() && !self.shared.failed.load(Ordering::Relaxed)
    }

    /// 色なしで見せた所をもう一度描く時に呼ぶ（次の描画で改めて確かめる）。
    pub fn clear_waiting(&mut self) {
        self.waiting = None;
    }

    /// ブロック `block` の各行の色を決める。
    fn compute<'l>(
        &self,
        block: usize,
        line: &dyn Fn(usize) -> Option<&'l str>,
    ) -> Option<Vec<Vec<Span>>> {
        let mut cp = {
            let checkpoints = self.shared.checkpoints.lock().ok()?;
            // 裏のスレッドがこのブロックを読み終えてから使う。言語の正規表現は初めて使う時に
            // 組み立てられ（Rust で 0.1 秒ほど）、ここで組み立てると画面が待たされる。
            // 裏で読み終えた所なら、その行に要る正規表現はもう組み立ててある
            let scanned = checkpoints.len() > block + 1 || self.shared.done.load(Ordering::Relaxed);
            if !scanned {
                return None;
            }
            checkpoints.get(block)?.clone()
        };
        let end = (block * BLOCK + BLOCK).min(self.lines);
        if self.shared.slow.lock().ok()?.contains(&block) {
            return Some(vec![Vec::new(); end - block * BLOCK]);
        }
        let start = block * BLOCK;
        let mut out = Vec::with_capacity(end - start);
        let mut buf = String::new();
        for i in start..end {
            let text = line(i).unwrap_or("");
            match parse_line(&mut cp, text, &mut buf) {
                Some(spans) => out.push(spans),
                None => break,
            }
        }
        out.resize(end - start, Vec::new());
        Some(out)
    }
}

/// 1行を読み、色の範囲を返す。状態 `cp` は次の行の前まで進む。
fn parse_line(cp: &mut Checkpoint, text: &str, buf: &mut String) -> Option<Vec<Span>> {
    // 言語の定義は行末の改行込みで書かれている
    buf.clear();
    buf.push_str(text);
    buf.push('\n');
    let ops = cp.parse.parse_line(buf, syntaxes()).ok()?;
    let mut spans: Vec<Span> = Vec::new();
    let mut push = |start: usize, end: usize, class: Option<Class>| {
        let end = end.min(text.len());
        let Some(class) = class else { return };
        if start >= end {
            return;
        }
        match spans.last_mut() {
            Some(last) if last.end == start && last.class == class => last.end = end,
            _ => spans.push(Span { start, end, class }),
        }
    };
    let mut pos = 0;
    let mut class = classify(cp.scopes.as_slice());
    for (at, op) in ops {
        if at > pos {
            push(pos, at, class);
            pos = at;
        }
        cp.scopes.apply(&op).ok()?;
        class = classify(cp.scopes.as_slice());
    }
    push(pos, text.len(), class);
    Some(spans)
}

/// 裏のスレッド: 頭から読み、`BLOCK` 行ごとに状態を残す。
fn scan(syntax: &SyntaxReference, text: &str, shared: &Shared) {
    let mut cp = Checkpoint {
        parse: ParseState::new(syntax),
        scopes: ScopeStack::new(),
    };
    let mut buf = String::new();
    let mut started = std::time::Instant::now();
    // いまのブロックの始まりの状態と行（遅かった時に測り直すため）
    let mut block_start = cp.clone();
    let mut block_lines: Vec<&str> = Vec::with_capacity(BLOCK);
    for (i, line) in text.split('\n').enumerate() {
        if i % BLOCK == 0 {
            if shared.stop.load(Ordering::Relaxed) {
                return;
            }
            if i > 0 {
                check_slow(i / BLOCK - 1, started, &block_start, &block_lines, shared);
            }
            started = std::time::Instant::now();
            block_start = cp.clone();
            block_lines.clear();
            match shared.checkpoints.lock() {
                Ok(mut c) => c.push(cp.clone()),
                Err(_) => return,
            }
        }
        block_lines.push(line);
        if parse_line(&mut cp, line, &mut buf).is_none() {
            shared.failed.store(true, Ordering::Relaxed);
            return;
        }
    }
    let last = text.split('\n').count().saturating_sub(1) / BLOCK;
    check_slow(last, started, &block_start, &block_lines, shared);
    shared.done.store(true, Ordering::Relaxed);
}

/// 読むのに時間のかかったブロックを覚える。初めて出てきた書き方の正規表現を組み立てる時間
/// （言語によって 0.1 秒を超える）で遅かっただけのこともあるので、もう一度読んで測り直し、
/// それでも遅い時だけ覚える。
fn check_slow(
    block: usize,
    started: std::time::Instant,
    start: &Checkpoint,
    lines: &[&str],
    shared: &Shared,
) {
    if started.elapsed() <= SLOW_BLOCK {
        return;
    }
    let again = std::time::Instant::now();
    let mut cp = start.clone();
    let mut buf = String::new();
    for line in lines {
        if parse_line(&mut cp, line, &mut buf).is_none() || again.elapsed() > SLOW_BLOCK {
            break;
        }
    }
    if again.elapsed() > SLOW_BLOCK
        && let Ok(mut slow) = shared.slow.lock()
    {
        slow.push(block);
    }
}

/// 行を、色の範囲と検索の一致（バイト位置、重ならず昇順）で区切る。
/// 戻り値は（始まり, 終わり, 色, 一致の中か）の並びで、行全体を覆う。
pub fn segments(
    len: usize,
    spans: &[Span],
    marks: &[(usize, usize)],
) -> Vec<(usize, usize, Option<Class>, bool)> {
    let mut cuts: Vec<usize> = vec![0, len];
    for s in spans {
        cuts.extend([s.start.min(len), s.end.min(len)]);
    }
    for &(a, b) in marks {
        cuts.extend([a.min(len), b.min(len)]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut out: Vec<(usize, usize, Option<Class>, bool)> = Vec::with_capacity(cuts.len());
    let (mut si, mut mi) = (0, 0);
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        while si < spans.len() && spans[si].end <= a {
            si += 1;
        }
        while mi < marks.len() && marks[mi].1 <= a {
            mi += 1;
        }
        let class = spans
            .get(si)
            .filter(|s| s.start <= a && b <= s.end)
            .map(|s| s.class);
        let marked = marks.get(mi).is_some_and(|m| m.0 <= a && b <= m.1);
        match out.last_mut() {
            Some(last) if last.2 == class && last.3 == marked => last.1 = b,
            _ => out.push((a, b, class, marked)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// 裏の読み取りが終わるまで待って、各行の色を返す。
    fn highlight(name: &str, text: &str) -> Vec<Vec<(String, Class)>> {
        let lines: Vec<&str> = text.lines().collect();
        let mut h = Highlighter::new(Path::new(name), lines.iter().copied()).expect(name);
        let get = |i: usize| lines.get(i).copied();
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut out = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let spans = loop {
                if let Some(s) = h.line(i, &get) {
                    break s.to_vec();
                }
                assert!(Instant::now() < deadline, "読み取りが終わらない");
                std::thread::sleep(Duration::from_millis(5));
            };
            out.push(
                spans
                    .iter()
                    .map(|s| (line[s.start..s.end].to_owned(), s.class))
                    .collect(),
            );
        }
        out
    }

    fn has(line: &[(String, Class)], text: &str, class: Class) -> bool {
        line.iter().any(|(t, c)| t.contains(text) && *c == class)
    }

    #[test]
    fn rust_keywords_strings_and_comments() {
        let out = highlight(
            "main.rs",
            "// 説明\nfn main() {\n    let s = \"文字列\"; /* 複数行の\n  コメント */ let n = 42;\n}\n",
        );
        assert!(has(&out[0], "// 説明", Class::Comment));
        assert!(has(&out[1], "main", Class::Function));
        assert!(has(&out[2], "let", Class::Keyword));
        assert!(has(&out[2], "文字列", Class::String));
        // 前の行から続くコメント
        assert!(has(&out[3], "コメント */", Class::Comment));
        assert!(has(&out[3], "42", Class::Constant));
    }

    #[test]
    fn toml_keys_sections_and_values() {
        let out = highlight(
            "config.toml",
            "# 設定\n[display]\nlayout = \"dual\" # 2画面\ntab_width = 8\nshow = true\n",
        );
        assert!(has(&out[0], "# 設定", Class::Comment));
        assert!(has(&out[1], "display", Class::Tag));
        assert!(has(&out[2], "layout", Class::Function));
        assert!(has(&out[2], "dual", Class::String));
        assert!(has(&out[2], "# 2画面", Class::Comment));
        assert!(has(&out[3], "8", Class::Constant));
        assert!(has(&out[4], "true", Class::Constant));
    }

    #[test]
    fn picks_language_by_name_extension_and_first_line() {
        let name = |p: &str, first: &str| language(Path::new(p), first).map(|s| s.name.as_str());
        assert_eq!(name("a.py", ""), Some("Python"));
        assert_eq!(name("Makefile", ""), Some("Makefile"));
        assert_eq!(name("Cargo.lock", ""), Some("TOML"));
        assert_eq!(name("A.JSON", ""), Some("JSON"));
        assert_eq!(
            name("run", "#!/bin/bash"),
            Some("Bourne Again Shell (bash)")
        );
        assert_eq!(name("notes.txt", ""), None);
        assert_eq!(name("README", "hello"), None);
    }

    #[test]
    fn large_files_and_long_lines_are_left_plain() {
        let long = "x".repeat(MAX_LINE + 1);
        assert!(Highlighter::new(Path::new("a.js"), [long.as_str()].into_iter()).is_none());
        let line = "let a = 1;".repeat(100);
        let lines = vec![line.as_str(); MAX_BYTES / line.len() + 1];
        assert!(Highlighter::new(Path::new("a.js"), lines.into_iter()).is_none());
        assert!(Highlighter::new(Path::new("a.js"), ["let a = 1;"].into_iter()).is_some());
    }

    #[test]
    fn unknown_language_stays_plain() {
        let lines = ["ただの文章", "two"];
        let mut h = Highlighter::new(Path::new("notes.txt"), lines.into_iter()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        // 言語が分からないと分かるまでは待ち、分かったら待たない
        while !h.shared.failed.load(Ordering::Relaxed) {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(h.line(0, &|i| lines.get(i).copied()).is_none());
        assert!(!h.waiting());
        assert_eq!(h.name(), None);
    }

    #[test]
    fn far_lines_keep_state_from_earlier_blocks() {
        // 長い文字列リテラルの途中（ブロックをまたぐ）も文字列の色になる
        let mut text = String::from("s = \"\"\"\n");
        for i in 0..BLOCK * 3 {
            text.push_str(&format!("line {i}\n"));
        }
        text.push_str("\"\"\"\nx = 1\n");
        let out = highlight("a.py", &text);
        assert!(has(&out[BLOCK * 2 + 5], "line", Class::String));
        assert!(has(&out[BLOCK * 3 + 2], "1", Class::Constant));
    }

    #[test]
    fn segments_split_by_syntax_and_marks() {
        let spans = [
            Span {
                start: 0,
                end: 3,
                class: Class::Keyword,
            },
            Span {
                start: 6,
                end: 10,
                class: Class::String,
            },
        ];
        assert_eq!(
            segments(12, &spans, &[(2, 7)]),
            vec![
                (0, 2, Some(Class::Keyword), false),
                (2, 3, Some(Class::Keyword), true),
                (3, 6, None, true),
                (6, 7, Some(Class::String), true),
                (7, 10, Some(Class::String), false),
                (10, 12, None, false),
            ]
        );
        assert_eq!(segments(5, &[], &[]), vec![(0, 5, None, false)]);
        assert_eq!(segments(0, &[], &[]), Vec::new());
    }
}
