//! アプリの状態とキー操作。

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::document::ImageSlot;
use crate::images::Images;
use crate::loader::Format;
use crate::loading::{Loaded, Loader, Update};

/// ファイルを選んだ後、読み込みが終わるのを待つ時間。これより速く読めるファイルは
/// 「読み込み中」を挟まずに表示する。テストでは読み終わるまで待つ。
#[cfg(not(test))]
const LOAD_WAIT: Duration = Duration::from_millis(50);
#[cfg(test)]
const LOAD_WAIT: Duration = Duration::from_secs(30);

/// どちらのペインを操作しているか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Files,
    Preview,
}

/// ファイル一覧の1項目。
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
}

pub struct App {
    pub dir: PathBuf,
    pub entries: Vec<Entry>,
    pub selected: usize,
    pub focus: Focus,
    /// true なら2画面、false ならプレビューのみ
    pub dual: bool,
    pub preview_lines: Vec<String>,
    /// 各ページ（シート、スライド）が始まる行番号
    pub page_starts: Vec<usize>,
    pub preview_scroll: usize,
    /// 横スクロール量（表示幅の桁数）
    pub preview_hscroll: usize,
    pub format: Option<Format>,
    pub encoding: Option<&'static str>,
    pub search: Search,
    /// 表示中の文書の画像
    pub images: Images,
    pub image_slots: Vec<ImageSlot>,
    /// 一時的なメッセージ（エラーなど）
    pub message: String,
    pub quit: bool,
    loader: Loader,
    /// 読み込み中なら Some。PDF などは読めたページ数と全ページ数を持つ
    pub loading: Option<Option<(usize, usize)>>,
}

impl App {
    pub fn new(start: &Path) -> std::io::Result<Self> {
        let (dir, file) = if start.is_dir() {
            (start.to_path_buf(), None)
        } else {
            let dir = start
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("."));
            (dir, Some(start.to_path_buf()))
        };
        let mut app = App {
            dir: dir.canonicalize()?,
            entries: Vec::new(),
            selected: 0,
            focus: Focus::Files,
            dual: crate::config::get().dual,
            preview_lines: Vec::new(),
            page_starts: Vec::new(),
            preview_scroll: 0,
            preview_hscroll: 0,
            format: None,
            encoding: None,
            search: Search::default(),
            images: Images::new(None),
            image_slots: Vec::new(),
            message: String::new(),
            quit: false,
            loader: Loader::new(),
            loading: None,
        };
        app.read_dir()?;
        if let Some(file) = file {
            let name = file.file_name().map(|n| n.to_string_lossy().into_owned());
            if let Some(i) = app
                .entries
                .iter()
                .position(|e| Some(&e.name) == name.as_ref())
            {
                app.selected = i;
            }
            app.dual = false;
            app.focus = Focus::Preview;
        }
        app.update_preview();
        Ok(app)
    }

    fn read_dir(&mut self) -> std::io::Result<()> {
        let mut entries: Vec<Entry> = std::fs::read_dir(&self.dir)?
            .filter_map(Result::ok)
            .map(|e| {
                let path = e.path();
                Entry {
                    name: e.file_name().to_string_lossy().into_owned(),
                    is_dir: path.is_dir(),
                    path,
                }
            })
            .filter(|e| crate::config::get().show_hidden || !e.name.starts_with('.'))
            .collect();
        // ディレクトリを先に、それぞれ名前順
        entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.cmp(&b.name)));
        if let Some(parent) = self.dir.parent() {
            entries.insert(
                0,
                Entry {
                    name: "..".into(),
                    path: parent.to_path_buf(),
                    is_dir: true,
                },
            );
        }
        self.entries = entries;
        self.selected = 0;
        Ok(())
    }

    pub fn selected_entry(&self) -> Option<&Entry> {
        self.entries.get(self.selected)
    }

    /// 選択中のファイルをプレビューに読み込む。
    pub fn update_preview(&mut self) {
        self.preview_scroll = 0;
        self.preview_hscroll = 0;
        self.page_starts.clear();
        self.format = None;
        self.encoding = None;
        self.message.clear();
        self.image_slots.clear();
        self.images.set(Vec::new());
        self.loading = None;
        self.loader.cancel();
        match self.selected_entry() {
            None => self.preview_lines.clear(),
            Some(entry) if entry.is_dir => {
                self.preview_lines = vec![format!("[ディレクトリ] {}", entry.name)];
            }
            Some(entry) => {
                // 読み込みは裏で行い、すぐ終わらなければ「読み込み中」を出して操作を受け付ける
                self.loader.request(entry.path.clone());
                self.loading = Some(None);
                self.preview_lines = vec!["読み込み中…".into()];
                self.wait_loading(LOAD_WAIT);
            }
        }
        // 検索語は残し、新しいファイルの中で一致箇所を探し直す
        self.search.find_all(&self.preview_lines);
    }

    /// 届いている読み込み結果を取り込む。表示が変わったら true。
    pub fn poll_loading(&mut self) -> bool {
        self.wait_loading(Duration::ZERO)
    }

    /// 読み込みが終わるまで、最大 `timeout` 待つ。途中経過も取り込む。表示が変わったら true。
    fn wait_loading(&mut self, timeout: Duration) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        let mut changed = false;
        while self.loading.is_some() {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let Some(update) = self.loader.recv(left) else {
                break;
            };
            changed = true;
            match update {
                Update::Partial(loaded, pages) => {
                    self.show(loaded);
                    self.loading = Some(pages);
                }
                Update::Done(result) => {
                    self.loading = None;
                    match result {
                        Ok(loaded) => self.show(loaded),
                        Err(e) => self.preview_lines = vec![e],
                    }
                }
            }
            self.search.find_all(&self.preview_lines);
        }
        changed
    }

    /// 読み込んだ文書を表示する。途中経過の後で呼ばれても、スクロール位置はそのまま。
    fn show(&mut self, loaded: Loaded) {
        self.preview_lines = loaded.rendered.lines;
        self.page_starts = loaded.rendered.page_starts;
        self.image_slots = loaded.rendered.images;
        self.images.set(loaded.images);
        self.format = Some(loaded.format);
        self.encoding = loaded.encoding;
    }

    /// 表示中のページ番号（1始まり）とページ数。ページが1つなら None。
    pub fn page_position(&self) -> Option<(usize, usize)> {
        if self.page_starts.len() < 2 {
            return None;
        }
        let current = self
            .page_starts
            .iter()
            .filter(|&&start| start <= self.preview_scroll)
            .count()
            .max(1);
        Some((current, self.page_starts.len()))
    }

    /// ステータス行に出す情報。
    pub fn status_text(&self) -> String {
        if let Some(input) = &self.search.input {
            return format!("/{input}");
        }
        let mut parts = Vec::new();
        if !self.message.is_empty() {
            parts.push(self.message.clone());
        }
        let has_images = self.format == Some(Format::Image) || !self.image_slots.is_empty();
        let image_mode = match self.images.protocol_name() {
            Some(name) if has_images => format!("（画像: {name}、i で切替）"),
            _ => String::new(),
        };
        if self.format == Some(Format::Image) {
            parts.push(format!("{}{image_mode}", Format::Image.label()));
        } else if let Some(format) = self.format {
            let encoding = match self.encoding {
                // UTF-8 は当たり前なので、それ以外の時だけ出す
                Some(enc) if enc != "UTF-8" => format!(" {enc}"),
                _ => String::new(),
            };
            // 読み込み中の行数は途中までのものなので出さない
            let lines = match self.loading {
                Some(_) => String::new(),
                None => format!(" {}行", self.preview_lines.len()),
            };
            parts.push(format!("{}{encoding}{lines}{image_mode}", format.label()));
        }
        match self.loading {
            Some(Some((done, total))) => parts.push(format!("読み込み中 {done}/{total}ページ")),
            Some(None) => parts.push("読み込み中…".into()),
            None => {}
        }
        if let Some((cur, total)) = self.page_position() {
            parts.push(format!("ページ {cur}/{total}"));
        }
        if !self.search.query.is_empty() {
            match (self.search.current, self.search.matches.len()) {
                (_, 0) => parts.push(format!("「{}」なし", self.search.query)),
                (Some(i), n) => parts.push(format!("「{}」{}/{n}", self.search.query, i + 1)),
                (None, n) => parts.push(format!("「{}」{n}件", self.search.query)),
            }
        }
        parts.join(&format!(" {} ", crate::config::get().glyphs().vbar))
    }

    fn enter(&mut self) {
        let Some(entry) = self.selected_entry().cloned() else {
            return;
        };
        if entry.is_dir {
            self.change_dir(entry.path);
        } else {
            self.focus = Focus::Preview;
        }
    }

    fn go_up(&mut self) {
        if let Some(parent) = self.dir.parent().map(Path::to_path_buf) {
            let from = self
                .dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned());
            self.change_dir(parent);
            if let Some(i) = self
                .entries
                .iter()
                .position(|e| Some(&e.name) == from.as_ref())
            {
                self.selected = i;
                self.update_preview();
            }
        }
    }

    fn change_dir(&mut self, dir: PathBuf) {
        let old = std::mem::replace(&mut self.dir, dir);
        if let Err(e) = self.read_dir() {
            self.message = format!("開けません: {e}");
            self.dir = old;
            return;
        }
        self.update_preview();
    }

    fn move_selection(&mut self, delta: isize) {
        if self.entries.is_empty() {
            return;
        }
        let max = self.entries.len() as isize - 1;
        let next = (self.selected as isize + delta).clamp(0, max) as usize;
        if next != self.selected {
            self.selected = next;
            self.update_preview();
        }
    }

    fn scroll(&mut self, delta: isize, height: usize) {
        self.scroll_to(self.preview_scroll as isize + delta, height);
    }

    fn scroll_to(&mut self, line: isize, height: usize) {
        let max = self.preview_lines.len().saturating_sub(height.max(1)) as isize;
        self.preview_scroll = line.clamp(0, max.max(0)) as usize;
    }

    fn jump_page(&mut self, forward: bool, height: usize) {
        let target = if forward {
            self.page_starts.iter().find(|&&s| s > self.preview_scroll)
        } else {
            self.page_starts
                .iter()
                .rev()
                .find(|&&s| s < self.preview_scroll)
        };
        if let Some(&line) = target {
            self.scroll_to(line as isize, height);
        }
    }

    fn jump_match(&mut self, forward: bool, height: usize) {
        if let Some(line) = self.search.step(forward, self.preview_scroll) {
            self.focus = Focus::Preview;
            self.scroll_to(line as isize, height);
        }
    }

    /// 検索語の入力中に届いたキーを処理する。
    pub fn on_search_input(&mut self, input: SearchInput, height: usize) {
        let Some(text) = self.search.input.as_mut() else {
            return;
        };
        match input {
            SearchInput::Char(c) => text.push(c),
            SearchInput::Backspace => {
                if text.pop().is_none() {
                    self.search.input = None;
                }
            }
            SearchInput::Cancel => self.search.input = None,
            SearchInput::Commit => {
                let query = self.search.input.take().unwrap_or_default();
                self.search.query = query;
                self.search.find_all(&self.preview_lines);
                // 表示位置から下で最初の一致へ
                self.search.current = None;
                if let Some(line) = self.search.first_from(self.preview_scroll) {
                    self.focus = Focus::Preview;
                    self.scroll_to(line as isize, height);
                }
            }
        }
    }

    /// キー入力を処理する。`height` はプレビュー領域の行数。
    pub fn on_key(&mut self, key: Key, height: usize) {
        let page = height.max(1) as isize;
        match key {
            Key::Quit => self.quit = true,
            Key::ToggleLayout => {
                self.dual = !self.dual;
                if !self.dual {
                    self.focus = Focus::Preview;
                }
            }
            Key::SwitchFocus if self.dual => {
                self.focus = match self.focus {
                    Focus::Files => Focus::Preview,
                    Focus::Preview => Focus::Files,
                };
            }
            Key::SwitchFocus => {}
            Key::Up | Key::Down | Key::PageUp | Key::PageDown | Key::Top | Key::Bottom => {
                let delta = match key {
                    Key::Up => -1,
                    Key::Down => 1,
                    Key::PageUp => -page,
                    Key::PageDown => page,
                    Key::Top => isize::MIN / 2,
                    _ => isize::MAX / 2,
                };
                match self.focus {
                    Focus::Files => self.move_selection(delta),
                    Focus::Preview => self.scroll(delta, height),
                }
            }
            Key::SearchStart => self.search.input = Some(String::new()),
            Key::SearchNext => self.jump_match(true, height),
            Key::SearchPrev => self.jump_match(false, height),
            Key::ScrollRight => self.preview_hscroll += HSCROLL_STEP,
            Key::ScrollLeft => {
                self.preview_hscroll = self.preview_hscroll.saturating_sub(HSCROLL_STEP)
            }
            Key::CycleImageProtocol => self.images.cycle_protocol(),
            Key::NextPage => self.jump_page(true, height),
            Key::PrevPage => self.jump_page(false, height),
            Key::Enter if self.focus == Focus::Files => self.enter(),
            Key::Enter => {}
            Key::Back => {
                if self.focus == Focus::Preview && self.dual {
                    self.focus = Focus::Files;
                } else if self.focus == Focus::Files {
                    self.go_up();
                }
            }
        }
    }
}

/// 端末に依存しないキー操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Quit,
    Up,
    Down,
    PageUp,
    PageDown,
    Top,
    Bottom,
    Enter,
    Back,
    SwitchFocus,
    ToggleLayout,
    SearchStart,
    SearchNext,
    SearchPrev,
    NextPage,
    PrevPage,
    ScrollLeft,
    ScrollRight,
    CycleImageProtocol,
}

/// 横スクロール1回で動かす桁数。
const HSCROLL_STEP: usize = 8;

/// 検索語の入力中のキー。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchInput {
    Char(char),
    Backspace,
    Commit,
    Cancel,
}

/// プレビュー内の検索状態。
#[derive(Debug, Clone, Default)]
pub struct Search {
    /// 入力中の検索語（入力していなければ None）
    pub input: Option<String>,
    /// 確定した検索語
    pub query: String,
    /// 一致した行番号
    pub matches: Vec<usize>,
    /// いま選んでいる一致（matches の添字）
    pub current: Option<usize>,
}

impl Search {
    /// 大文字小文字を区別せずに一致する行を集める。
    pub fn find_all(&mut self, lines: &[String]) {
        self.current = None;
        self.matches.clear();
        if self.query.is_empty() {
            return;
        }
        let q = self.query.to_lowercase();
        let hit: fn(&str, &str) -> bool = if q.is_ascii() {
            contains_ascii_ignore_case
        } else {
            |line, q| line.to_lowercase().contains(q)
        };
        self.matches = lines
            .iter()
            .enumerate()
            .filter(|(_, l)| hit(l, &q))
            .map(|(i, _)| i)
            .collect();
    }

    fn first_from(&mut self, line: usize) -> Option<usize> {
        if self.matches.is_empty() {
            return None;
        }
        let i = self.matches.iter().position(|&m| m >= line).unwrap_or(0);
        self.current = Some(i);
        Some(self.matches[i])
    }

    /// 次（前）の一致へ進む。端まで来たら反対側に回る。
    fn step(&mut self, forward: bool, line: usize) -> Option<usize> {
        let n = self.matches.len();
        if n == 0 {
            return None;
        }
        let i = match self.current {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None if forward => return self.first_from(line),
            None => self
                .matches
                .iter()
                .rposition(|&m| m < line)
                .unwrap_or(n - 1),
        };
        self.current = Some(i);
        Some(self.matches[i])
    }
}

/// 小文字の ASCII 検索語 `needle` が `line` に含まれるか、大文字小文字を区別せずに調べる。
/// 行ごとに小文字の複製を作らないので、大きなファイルでも速い。
fn contains_ascii_ignore_case(line: &str, needle: &str) -> bool {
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

    fn setup(name: &str) -> (PathBuf, App) {
        let dir = std::env::temp_dir().join(format!("wviewer-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.txt"), "1\n2\n3\n4\n5\n").unwrap();
        std::fs::write(dir.join("b.pdf"), b"\x7fELF\x00").unwrap();
        let app = App::new(&dir).unwrap();
        (dir, app)
    }

    #[test]
    fn navigation_and_preview() {
        let (dir, mut app) = setup("nav");
        let names: Vec<_> = app.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["..", "sub", "a.txt", "b.pdf"]);

        app.on_key(Key::Down, 10);
        app.on_key(Key::Down, 10);
        assert_eq!(app.preview_lines, vec!["1", "2", "3", "4", "5"]);

        app.on_key(Key::Down, 10);
        assert_eq!(app.preview_lines, vec!["バイナリ は表示できません"]);

        // サブディレクトリに入って戻ると、元の位置が選ばれている
        app.on_key(Key::Top, 10);
        app.on_key(Key::Down, 10);
        app.on_key(Key::Enter, 10);
        assert!(app.dir.ends_with("sub"));
        app.on_key(Key::Back, 10);
        assert_eq!(app.selected_entry().unwrap().name, "sub");

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn scroll_is_clamped_and_layout_toggles() {
        let (dir, mut app) = setup("scroll");
        app.on_key(Key::Bottom, 10);
        app.on_key(Key::Up, 10); // a.txt
        app.on_key(Key::SwitchFocus, 2);
        assert_eq!(app.focus, Focus::Preview);
        app.on_key(Key::PageDown, 2);
        app.on_key(Key::PageDown, 2);
        app.on_key(Key::PageDown, 2);
        assert_eq!(app.preview_scroll, 3);

        app.on_key(Key::ToggleLayout, 2);
        assert!(!app.dual);
        app.on_key(Key::SwitchFocus, 2);
        assert_eq!(app.focus, Focus::Preview);

        std::fs::remove_dir_all(dir).unwrap();
    }

    fn type_search(app: &mut App, q: &str, height: usize) {
        app.on_key(Key::SearchStart, height);
        for c in q.chars() {
            app.on_search_input(SearchInput::Char(c), height);
        }
        app.on_search_input(SearchInput::Commit, height);
    }

    #[test]
    fn search_jumps_and_wraps() {
        let dir = std::env::temp_dir().join(format!("wviewer-search-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let text: String = (0..20)
            .map(|i| {
                if i % 7 == 3 {
                    format!("Apple {i}\n")
                } else {
                    format!("line {i}\n")
                }
            })
            .collect();
        std::fs::write(dir.join("f.txt"), text).unwrap();
        let mut app = App::new(&dir.join("f.txt")).unwrap();

        type_search(&mut app, "apple", 5);
        assert_eq!(app.search.matches, vec![3, 10, 17]);
        assert_eq!(app.preview_scroll, 3);
        assert_eq!(app.status_text(), "テキスト 20行 │ 「apple」1/3");

        app.on_key(Key::SearchNext, 5);
        assert_eq!(app.preview_scroll, 10);
        app.on_key(Key::SearchNext, 5);
        // 17行目は末尾に近いので、最後の画面（20-5=15）で止まる
        assert_eq!(app.preview_scroll, 15);
        app.on_key(Key::SearchNext, 5);
        assert_eq!(app.preview_scroll, 3);
        app.on_key(Key::SearchPrev, 5);
        assert_eq!(app.search.current, Some(2));

        // 入力の取り消しでは確定済みの検索語が残る
        app.on_key(Key::SearchStart, 5);
        app.on_search_input(SearchInput::Char('x'), 5);
        assert_eq!(app.status_text(), "/x");
        app.on_search_input(SearchInput::Cancel, 5);
        assert_eq!(app.search.query, "apple");

        type_search(&mut app, "zzz", 5);
        assert!(app.status_text().ends_with("「zzz」なし"));

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn page_jumps() {
        let dir = std::env::temp_dir().join(format!("wviewer-page-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("p.txt"), "").unwrap();
        let mut app = App::new(&dir.join("p.txt")).unwrap();
        // 複数ページのローダーはまだないので、ページ情報を直接与える
        app.preview_lines = (0..30).map(|i| i.to_string()).collect();
        app.page_starts = vec![0, 10, 20];
        assert_eq!(app.page_position(), Some((1, 3)));
        app.on_key(Key::NextPage, 5);
        assert_eq!(
            (app.preview_scroll, app.page_position()),
            (10, Some((2, 3)))
        );
        app.on_key(Key::NextPage, 5);
        app.on_key(Key::NextPage, 5);
        assert_eq!(app.preview_scroll, 20);
        app.on_key(Key::Down, 5);
        app.on_key(Key::PrevPage, 5);
        assert_eq!(app.preview_scroll, 20);
        app.on_key(Key::PrevPage, 5);
        assert_eq!(app.preview_scroll, 10);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn shift_jis_file_is_readable() {
        let dir = std::env::temp_dir().join(format!("wviewer-sjis-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let (bytes, _, _) = encoding_rs::SHIFT_JIS.encode("見積書\r\n合計：１２０円\r\n");
        std::fs::write(dir.join("old.txt"), &bytes).unwrap();
        let app = App::new(&dir.join("old.txt")).unwrap();
        assert_eq!(app.preview_lines, vec!["見積書", "合計：１２０円"]);
        assert_eq!(app.status_text(), "テキスト Shift_JIS 2行");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
