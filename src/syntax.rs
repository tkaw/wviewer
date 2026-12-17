//! Source code coloring (syntect).
//!
//! - Only commonly used languages are chosen and embedded, in `assets/syntaxes.packdump`
//!   (syntect's default 75 languages take 370 KB, the chosen ones 160 KB; see scripts/gen-syntaxes for how they are built).
//! - Only lines visible on screen are colored. But a line's colors depend on what carries over from earlier lines
//!   (multi-line comments and strings), so a background thread reads from the top of the file and keeps the parse state every `BLOCK` lines.
//!   Visible lines are parsed again from the state before them to get their colors. Parts not yet read in the background are shown uncolored.
//! - Files that are too large (over `MAX_BYTES`) or have overly long lines (minified JS and so on) are not colored.
//!   Regex matching is slow (about 0.5 MB a second), and this keeps the screen from freezing.
//!
//! Only the kind of color (`Class`) is decided here; the TUI ([colors] in the config) and the GUI (light/dark theme) pick the actual colors.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

/// Embedded language definitions (built with scripts/gen-syntaxes).
static PACKDUMP: &[u8] = include_bytes!("../assets/syntaxes.packdump");

/// Files larger than this are not colored.
pub const MAX_BYTES: usize = 2 << 20;
/// Files with a line longer than this are not colored.
pub const MAX_LINE: usize = 10_000;
/// Interval (lines) at which parse state is kept. Visible lines are colored by reparsing at most this many lines from the state before them.
const BLOCK: usize = 64;
/// How many colored blocks to keep (a few screens' worth).
const CACHE_BLOCKS: usize = 16;
/// Blocks that took longer than this to read in the background are shown uncolored instead of being reparsed for the screen
/// (so lines crafted to make regexes backtrack a lot cannot freeze the screen).
const SLOW_BLOCK: std::time::Duration = std::time::Duration::from_millis(100);

/// Kinds of color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Comment,
    String,
    /// Numbers, true/false, escape characters and so on
    Constant,
    Keyword,
    Type,
    /// Function names, attribute names, config keys
    Function,
    /// HTML/XML tags, TOML table headers
    Tag,
    /// Added lines of a diff
    Inserted,
    /// Deleted lines of a diff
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

/// Range within a line to color (byte positions).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub class: Class,
}

/// Scope name prefixes and color kinds. Decided by the first match, from the innermost scope out.
/// None means "no color" (coloring even the `=` and `+` of `keyword.operator` is hard to read).
const RULES: &[(&str, Option<Class>)] = &[
    ("comment", Some(Class::Comment)),
    ("constant.character.escape", Some(Class::Constant)),
    ("string", Some(Class::String)),
    ("constant", Some(Class::Constant)),
    ("keyword.operator.word", Some(Class::Keyword)),
    ("keyword.operator", None),
    ("keyword", Some(Class::Keyword)),
    // storage.type is used both for declaration words (fn, def, class, let) and built-in types (int, i32),
    // so it gets the keyword color. The type color goes on type names (entity.name.type, support.type)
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

/// Decide the color from the scope stack.
fn classify(stack: &[Scope]) -> Option<Class> {
    let rules = rules();
    for scope in stack.iter().rev() {
        if let Some(&(_, class)) = rules.iter().find(|(p, _)| p.is_prefix_of(*scope)) {
            return class;
        }
    }
    None
}

/// Pick a language from the file name (and first line). None for no coloring (unknown language, plain prose).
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

/// Parse state (before reading that line).
#[derive(Clone)]
struct Checkpoint {
    parse: ParseState,
    scopes: ScopeStack,
}

/// Shared with the background thread.
struct Shared {
    /// Chosen language (decided by the background thread)
    syntax: OnceLock<&'static SyntaxReference>,
    /// State every `BLOCK` lines. `checkpoints[b]` is before line `b * BLOCK`
    checkpoints: Mutex<Vec<Checkpoint>>,
    /// The language was unknown or parsing failed (nothing colored from there on)
    failed: AtomicBool,
    /// Read to the end
    done: AtomicBool,
    /// Blocks that took long to read
    slow: Mutex<Vec<usize>>,
    /// The display changed, so stop reading
    stop: AtomicBool,
}

/// Coloring of one file.
pub struct Highlighter {
    lines: usize,
    shared: Arc<Shared>,
    /// Colored blocks (block number, ranges per line). Newest last
    cache: Vec<(usize, Vec<Vec<Span>>)>,
    /// First of the blocks shown uncolored because the background had not read them yet
    waiting: Option<usize>,
}

impl Drop for Highlighter {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

impl Highlighter {
    /// Start coloring in the language of `path`. `lines` are the display lines (without line breaks).
    /// None if it is too large or has overly long lines. The language is chosen on the background thread (expanding
    /// the language definitions takes a few ms, so the screen is not kept waiting). If the language is unknown, it ends without coloring.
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

    /// Name of the language. None if not chosen yet or unknown.
    pub fn name(&self) -> Option<&'static str> {
        self.shared.syntax.get().map(|s| s.name.as_str())
    }

    /// Color ranges of line `i`. `line` provides the display lines (same order as passed to `new`).
    /// None if the background has not read that far yet (`ready` turns true later).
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

    /// Whether parts shown uncolored have been read in the background and can now be colored.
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

    /// Whether we are waiting for the background to read further.
    pub fn waiting(&self) -> bool {
        self.waiting.is_some() && !self.shared.failed.load(Ordering::Relaxed)
    }

    /// Called when drawing parts shown uncolored again (checked afresh on the next draw).
    pub fn clear_waiting(&mut self) {
        self.waiting = None;
    }

    /// Decide the colors of each line of block `block`.
    fn compute<'l>(
        &self,
        block: usize,
        line: &dyn Fn(usize) -> Option<&'l str>,
    ) -> Option<Vec<Vec<Span>>> {
        let mut cp = {
            let checkpoints = self.shared.checkpoints.lock().ok()?;
            // Used only after the background thread has read this block. A language's regexes are compiled
            // the first time they are used (about 0.1 s in Rust), and compiling here would keep the screen waiting.
            // Where the background has read, the regexes those lines need are already compiled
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

/// Read one line and return its color ranges. State `cp` advances to before the next line.
fn parse_line(cp: &mut Checkpoint, text: &str, buf: &mut String) -> Option<Vec<Span>> {
    // Language definitions are written to include the trailing line break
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

/// Background thread: read from the top and keep the state every `BLOCK` lines.
fn scan(syntax: &SyntaxReference, text: &str, shared: &Shared) {
    let mut cp = Checkpoint {
        parse: ParseState::new(syntax),
        scopes: ScopeStack::new(),
    };
    let mut buf = String::new();
    let mut started = std::time::Instant::now();
    // State and line at the start of the current block (to measure again if it was slow)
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

/// Remember blocks that took long to read. It may only have been the time to compile regexes for a construct seen
/// for the first time (over 0.1 s for some languages), so read and measure again,
/// and remember it only if it is still slow.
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

/// Split a line by color ranges and search matches (byte positions, non-overlapping, ascending).
/// Returns a list of (start, end, color, inside a match) covering the whole line.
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

    /// Wait for the background parse to finish and return the colors of each line.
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
        // Comment continuing from an earlier line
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
        // Wait until we know the language is unknown, and do not wait once known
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
        // The middle of a long string literal (spanning blocks) also gets the string color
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
