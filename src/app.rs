//! Application state and key handling.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::bookmarks::Bookmarks;
use crate::document::{ImageSlot, Lines};
use crate::grep::Grep;
use crate::images::{Images, Turn};
use crate::lang::pick;
use crate::loader::Format;
use crate::loading::{Loaded, Loader, Update};
use crate::positions::{Position, Positions};
use crate::preview_cache::{Preview, PreviewCache};
use crate::recent::{Recent, RecentList};
use crate::syntax::Highlighter;

/// How long to wait for loading to finish after a file is selected. Files that load faster
/// than this are shown without a "loading" step in between. Tests wait until loading ends.
#[cfg(not(test))]
const LOAD_WAIT: Duration = Duration::from_millis(50);
#[cfg(test)]
const LOAD_WAIT: Duration = Duration::from_secs(30);

/// While files are being switched one after another, do not start loading until the selection has rested this long,
/// so that holding a key down through the result list does not load every file passed on the way.
#[cfg(not(test))]
const SETTLE: Duration = Duration::from_millis(150);
#[cfg(test)]
const SETTLE: Duration = Duration::ZERO;

/// Which pane is being operated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Files,
    Preview,
    /// List of cross-file search results
    Results,
}

/// One entry in the file list.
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
    /// true for two panes, false for preview only
    pub dual: bool,
    pub preview_lines: Lines,
    /// Line number where each page (sheet, slide) starts
    pub page_starts: Vec<usize>,
    pub preview_scroll: usize,
    /// Horizontal scroll amount (in display columns)
    pub preview_hscroll: usize,
    pub format: Option<Format>,
    pub encoding: Option<&'static str>,
    pub search: Search,
    /// Search across many files
    pub grep: Grep,
    /// File shown in the preview
    pub preview_path: Option<PathBuf>,
    /// Line to show once loading has got that far (the matching line from a cross-file search)
    jump_line: Option<usize>,
    /// Last known height of the preview
    height: usize,
    /// Images of the document being shown
    pub images: Images,
    pub image_slots: Vec<ImageSlot>,
    /// Source code coloring (text only, and only when the language is known)
    pub syntax: Option<Highlighter>,
    /// Temporary message (errors and so on)
    pub message: String,
    pub quit: bool,
    loader: Loader,
    /// Some while loading. PDFs and the like carry the pages read so far and the total
    pub loading: Option<Option<(usize, usize)>>,
    /// Whether the preview being shown has been read to the end (only fully read ones are kept)
    complete: bool,
    /// Previews of recently viewed files
    cache: PreviewCache,
    /// Whether key input is still waiting to be handled. If so, go on to the next key without waiting for loading
    pub input_pending: bool,
    /// When the previewed file was last switched
    last_switch: Option<Instant>,
    /// Loading waiting for the selection to rest (the file, and when to start loading)
    deferred: Option<(PathBuf, Instant)>,
    /// Last read position of each file
    positions: Positions,
    /// Earlier reading position to return to once loading gets that far
    resume: Option<Position>,
    /// Top visible line of the key help, if it is open
    pub help: Option<usize>,
    /// Folder bookmarks
    pub bookmarks: Bookmarks,
    /// Open list of bookmarks (shown in place of the file list)
    pub bookmark_list: Option<BookmarkList>,
    /// Bookmark name being typed
    pub bookmark_name: Option<BookmarkName>,
    /// Recently viewed files
    pub recent: Recent,
    /// Open list of recent files (shown in place of the file list)
    pub recent_list: Option<RecentList>,
}

/// State of the bookmark list.
#[derive(Debug, Clone, Default)]
pub struct BookmarkList {
    /// Filter text
    pub filter: String,
    /// Selected position within the filtered list
    pub selected: usize,
}

/// Typing a bookmark name.
#[derive(Debug, Clone)]
pub struct BookmarkName {
    pub dir: PathBuf,
    pub text: String,
    /// true to rename, false to add
    pub rename: bool,
}

/// Keys while the bookmark list or the list of recent files is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookmarkInput {
    /// Filter text
    Char(char),
    Backspace,
    Up,
    Down,
    PageUp,
    PageDown,
    Top,
    Bottom,
    /// Move the selected bookmark up one (its number changes)
    MoveUp,
    /// Move the selected bookmark down one
    MoveDown,
    /// Go there
    Go,
    /// Remove from the list (the folder itself is not touched)
    Remove,
    /// Add the current folder
    Add,
    /// Rename
    Rename,
    Close,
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
            preview_lines: Lines::default(),
            page_starts: Vec::new(),
            preview_scroll: 0,
            preview_hscroll: 0,
            format: None,
            encoding: None,
            search: Search::default(),
            grep: Grep::default(),
            preview_path: None,
            jump_line: None,
            height: 0,
            images: Images::new(None),
            image_slots: Vec::new(),
            syntax: None,
            message: String::new(),
            quit: false,
            loader: Loader::new(),
            loading: None,
            complete: false,
            cache: PreviewCache::default(),
            input_pending: false,
            last_switch: None,
            deferred: None,
            positions: Positions::load(),
            resume: None,
            help: None,
            bookmarks: Bookmarks::load_default(),
            bookmark_list: None,
            bookmark_name: None,
            recent: Recent::load_default(),
            recent_list: None,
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
        // Directories first, each group by name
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

    /// Load the selected file into the preview.
    pub fn update_preview(&mut self) {
        match self.selected_entry().cloned() {
            Some(entry) if !entry.is_dir => self.open_preview(Some(entry.path)),
            Some(entry) => {
                self.open_preview(None);
                self.preview_lines =
                    vec![tr!("[directory] {}", "[ディレクトリ] {}", entry.name)].into();
            }
            None => self.open_preview(None),
        }
    }

    /// Load `path` into the preview. None clears the preview.
    fn open_preview(&mut self, path: Option<PathBuf>) {
        self.remember_position();
        self.note_recent();
        self.recent.watch(path.as_deref());
        self.stash_preview();
        self.jump_line = None;
        self.resume = path
            .as_deref()
            .and_then(|p| self.positions.get(p))
            .filter(|p| p.line > 0 || p.page.is_some_and(|(page, _)| page > 0));
        self.preview_scroll = 0;
        self.preview_hscroll = 0;
        self.page_starts.clear();
        self.format = None;
        self.encoding = None;
        self.message.clear();
        self.image_slots.clear();
        self.syntax = None;
        self.images.set(Vec::new());
        self.loading = None;
        self.loader.cancel();
        self.deferred = None;
        self.preview_path = path.clone();
        let now = Instant::now();
        let rapid = self
            .last_switch
            .is_some_and(|t| now.duration_since(t) < SETTLE);
        self.last_switch = Some(now);
        match path {
            None => self.preview_lines.clear(),
            Some(path) => {
                if let Some(preview) = self.cache.take(&path) {
                    self.restore_preview(preview);
                    self.apply_resume();
                    return;
                }
                // Loading happens in the background; if it does not finish at once, show "loading" and keep taking keys.
                // While files are switched one after another, read once the selection rests
                self.loading = Some(None);
                self.preview_lines = vec![pick("Loading…", "読み込み中…")].into();
                if self.input_pending || rapid {
                    self.deferred = Some((path, now + SETTLE));
                } else {
                    self.loader.request(path);
                    self.wait_loading(LOAD_WAIT);
                }
            }
        }
        // Keep the search term and look for matches again in the new file
        self.search.find_all(&self.preview_lines);
    }

    /// Keep the fully read preview being shown for later use.
    fn stash_preview(&mut self) {
        if !std::mem::take(&mut self.complete) {
            return;
        }
        let (Some(path), Some(format)) = (self.preview_path.clone(), self.format) else {
            return;
        };
        let preview = Preview {
            lines: std::mem::take(&mut self.preview_lines),
            page_starts: std::mem::take(&mut self.page_starts),
            image_slots: std::mem::take(&mut self.image_slots),
            images: self.images.take(),
            format,
            encoding: self.encoding,
            query: self.search.query.clone(),
            matches: std::mem::take(&mut self.search.matches),
        };
        self.cache.put(path, preview);
    }

    /// Show a kept preview.
    fn restore_preview(&mut self, p: Preview) {
        self.preview_lines = p.lines;
        self.page_starts = p.page_starts;
        self.image_slots = p.image_slots;
        self.images.set(p.images);
        self.format = Some(p.format);
        self.encoding = p.encoding;
        self.complete = true;
        self.start_syntax();
        self.search.current = None;
        if p.query == self.search.query {
            self.search.matches = p.matches;
        } else {
            self.search.find_all(&self.preview_lines);
        }
    }

    /// Take in finished loading results and cross-file search results. true if the display changed.
    pub fn poll_loading(&mut self) -> bool {
        if let Some((_, at)) = &self.deferred
            && Instant::now() >= *at
            && !self.input_pending
        {
            let (path, _) = self.deferred.take().unwrap();
            self.loader.request(path);
        }
        let mut changed = self.wait_loading(Duration::ZERO);
        self.note_recent();
        // What was shown uncolored can now be colored
        if let Some(h) = &mut self.syntax
            && h.ready()
        {
            h.clear_waiting();
            changed = true;
        }
        let had_hits = !self.grep.hits.is_empty();
        if self.grep.poll(Duration::ZERO) {
            changed = true;
            // Show the first match in the preview as soon as it arrives
            if !had_hits && self.grep.active {
                self.show_hit();
            }
        }
        changed
    }

    /// Whether anything is going on in the background (loading, cross-file search, or reading ahead for coloring).
    pub fn busy(&self) -> bool {
        self.loading.is_some()
            || self.grep.searching()
            || self.syntax.as_ref().is_some_and(Highlighter::waiting)
    }

    /// Start coloring fully read text if its language is known (can be turned off in the config).
    fn start_syntax(&mut self) {
        self.syntax = None;
        if !crate::config::get().syntax_highlight || self.format != Some(Format::Text) {
            return;
        }
        if let Some(path) = &self.preview_path {
            self.syntax = Highlighter::new(path, self.preview_lines.iter());
        }
    }

    /// Wait up to `timeout` for loading to finish, taking in progress on the way. true if the display changed.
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
                        Ok(loaded) => {
                            self.show(loaded);
                            self.complete = true;
                            self.start_syntax();
                        }
                        Err(e) => {
                            self.recent.watch(None);
                            self.syntax = None;
                            self.preview_lines = vec![e].into();
                        }
                    }
                }
            }
            self.search.find_all(&self.preview_lines);
            self.apply_jump();
            self.apply_resume();
        }
        changed
    }

    /// Scroll to the line chosen in the cross-file search once it has been read. Done when the whole file is read.
    fn apply_jump(&mut self) {
        let Some(line) = self.jump_line else {
            return;
        };
        if line < self.preview_lines.len() {
            self.scroll_to(line as isize, self.height);
            self.search.current = self.search.matches.iter().position(|&m| m == line);
        }
        if self.loading.is_none() {
            self.jump_line = None;
        }
    }

    /// Move to the earlier reading position once that line is read. Not when moving there from a cross-file search.
    fn apply_resume(&mut self) {
        let Some(r) = self.resume else {
            return;
        };
        if self.jump_line.is_some() {
            self.resume = None;
            return;
        }
        // For a position remembered in the GUI page view (PDF) or an EPUB chapter, the top of that page
        let line = if r.line > 0 {
            Some(r.line)
        } else {
            r.page.and_then(|(p, _)| self.page_starts.get(p).copied())
        };
        match line {
            Some(line)
                if line + self.height <= self.preview_lines.len() || self.loading.is_none() =>
            {
                self.scroll_to(line as isize, self.height);
                self.resume = None;
            }
            None if self.loading.is_none() => self.resume = None,
            _ => {}
        }
    }

    /// Remember the current preview position (if not yet back at the earlier position, keep the earlier one).
    fn remember_position(&mut self) {
        let Some(path) = self.preview_path.clone() else {
            return;
        };
        if self.resume.is_some() || self.format.is_none() {
            return;
        }
        let line = self.preview_scroll;
        let old = self.positions.get(&path);
        if old.map_or(0, |o| o.line) == line {
            return;
        }
        self.positions.set(
            &path,
            Position {
                line,
                ..Default::default()
            },
        );
        self.positions.save();
    }

    /// Write out the current position on exit.
    pub fn on_exit(&mut self) {
        self.remember_position();
        self.positions.save();
        self.note_recent();
    }

    /// Add the file shown to the recent files if it has been shown long enough (not before anything of it was read).
    fn note_recent(&mut self) {
        if self.format.is_some() {
            self.recent.note();
        }
    }

    /// How long until the file shown is due for the recent files. None if there is nothing to wait for.
    pub fn recent_wait(&self) -> Option<Duration> {
        self.format.and_then(|_| self.recent.wait())
    }

    /// Open the list of recent files.
    fn open_recent_list(&mut self) {
        if !self.recent.enabled() {
            self.message = pick(
                "Recent files are off (recent_seconds in the config file)",
                "最近見たファイルは記録しない設定です（設定ファイルの recent_seconds）",
            )
            .to_owned();
            return;
        }
        let (list, problem) = self.recent.list(self.preview_path.as_deref());
        if let Some(p) = problem {
            self.message = p;
        }
        self.recent_list = Some(list);
    }

    /// Handle a key that arrived while the list of recent files is open. `height` is the number of rows in the list.
    pub fn on_recent_input(&mut self, input: BookmarkInput, height: usize) {
        let Some(list) = self.recent_list.as_mut() else {
            return;
        };
        let page = height.max(1) as isize;
        match input {
            BookmarkInput::Char(c) => {
                list.filter.push(c);
                list.selected = 0;
            }
            BookmarkInput::Backspace => {
                list.filter.pop();
                list.selected = 0;
            }
            BookmarkInput::Up => list.step(-1),
            BookmarkInput::Down => list.step(1),
            BookmarkInput::PageUp => list.step(-page),
            BookmarkInput::PageDown => list.step(page),
            BookmarkInput::Top => list.step(isize::MIN),
            BookmarkInput::Bottom => list.step(isize::MAX),
            BookmarkInput::Close => self.recent_list = None,
            BookmarkInput::Go => {
                if let Some(path) = list.chosen() {
                    self.recent_list = None;
                    self.open_recent(&path);
                }
            }
            BookmarkInput::Remove => {
                if let Some(path) = list.chosen() {
                    self.message = match self.recent.remove(&path) {
                        Ok(()) => {
                            list.items.retain(|f| f.path != path);
                            tr!(
                                "Removed from the recent files: {}",
                                "最近見たファイルから外しました: {}",
                                path.display()
                            )
                        }
                        Err(e) => tr!(
                            "Cannot save the recent files: {e}",
                            "最近見たファイルを保存できません: {e}"
                        ),
                    };
                }
            }
            // For bookmarks only
            BookmarkInput::MoveUp
            | BookmarkInput::MoveDown
            | BookmarkInput::Add
            | BookmarkInput::Rename => {}
        }
    }

    /// Open a file from the list: show its folder with the file selected, and move to the preview.
    fn open_recent(&mut self, path: &Path) {
        let Some(dir) = path.parent().filter(|_| path.is_file()) else {
            self.message = tr!("Not found: {}", "見つかりません: {}", path.display());
            return;
        };
        let old = std::mem::replace(&mut self.dir, dir.to_path_buf());
        if let Err(e) = self.read_dir() {
            self.message = tr!("Cannot open: {e}", "開けません: {e}");
            self.dir = old;
            return;
        }
        self.selected = match self.entries.iter().position(|e| e.path == path) {
            Some(i) => i,
            // A hidden file is not listed, but was viewed and can be opened again
            None => {
                self.entries.push(Entry {
                    name: path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    path: path.to_path_buf(),
                    is_dir: false,
                });
                self.entries.len() - 1
            }
        };
        self.grep.active = false;
        self.focus = Focus::Preview;
        self.update_preview();
    }

    /// Show the match selected in the cross-file search results in the preview.
    fn show_hit(&mut self) {
        let Some(hit) = self.grep.selected_hit() else {
            return;
        };
        let (path, line) = (self.grep.files[hit.file].clone(), hit.line);
        // Use the same term for highlighting in the preview and for n / N
        if self.search.query != self.grep.query {
            self.search.query = self.grep.query.clone();
            self.search.find_all(&self.preview_lines);
        }
        if self.preview_path.as_ref() != Some(&path) {
            self.open_preview(Some(path));
        }
        self.jump_line = Some(line);
        self.apply_jump();
    }

    /// Close the cross-file search results and go back to the file list.
    fn close_results(&mut self) {
        self.grep.active = false;
        self.focus = Focus::Files;
        self.update_preview();
    }

    /// Open the bookmark list. Reread the file if it was changed outside.
    fn open_bookmarks(&mut self) {
        self.bookmarks.reload_if_changed();
        if let Some(p) = self.bookmarks.problem() {
            self.message = p.to_owned();
        }
        // Select the current folder if it is there
        let selected = self.bookmarks.number_of(&self.dir).map_or(0, |n| n - 1);
        self.bookmark_list = Some(BookmarkList {
            filter: String::new(),
            selected,
        });
    }

    fn start_bookmark_name(&mut self, dir: PathBuf, rename: bool) {
        let text = if rename {
            self.bookmarks
                .number_of(&dir)
                .and_then(|n| self.bookmarks.nth(n))
                .and_then(|b| b.name.clone())
                .unwrap_or_default()
        } else {
            if let Some(n) = self.bookmarks.number_of(&dir) {
                self.message = tr!(
                    "This folder is bookmark {n}",
                    "このフォルダはブックマーク {n} です"
                );
                return;
            }
            String::new()
        };
        self.bookmark_name = Some(BookmarkName { dir, text, rename });
    }

    /// Handle a key that arrived while a bookmark name is being typed.
    pub fn on_bookmark_name_input(&mut self, input: SearchInput) {
        let Some(n) = self.bookmark_name.as_mut() else {
            return;
        };
        match input {
            SearchInput::Char(c) => {
                if n.text.chars().count() < crate::bookmarks::MAX_NAME_CHARS {
                    n.text.push(c);
                }
            }
            SearchInput::Backspace => {
                n.text.pop();
            }
            SearchInput::Cancel => self.bookmark_name = None,
            SearchInput::Commit => {
                let Some(n) = self.bookmark_name.take() else {
                    return;
                };
                let name = Some(n.text.as_str());
                let result = if n.rename {
                    self.bookmarks
                        .rename(&n.dir, name)
                        .map(|_| pick("Renamed", "名前を変えました").to_owned())
                } else {
                    self.bookmarks.add(&n.dir, name).map(|_| {
                        let num = self.bookmarks.number_of(&n.dir).unwrap_or(0);
                        if num <= 9 {
                            tr!(
                                "Added as bookmark {num} (key {num} goes there)",
                                "ブックマーク {num} に加えました（{num} キーで移れます）"
                            )
                        } else {
                            tr!("Added as bookmark {num}", "ブックマーク {num} に加えました")
                        }
                    })
                };
                self.message = match result {
                    Ok(m) => m,
                    Err(e) => tr!(
                        "Cannot save the bookmarks: {e}",
                        "ブックマークを保存できません: {e}"
                    ),
                };
            }
        }
    }

    /// Position in the list (from 0) of a filtered bookmark.
    pub fn bookmark_matches(&self) -> Vec<usize> {
        let filter = self
            .bookmark_list
            .as_ref()
            .map(|l| l.filter.to_lowercase())
            .unwrap_or_default();
        self.bookmarks
            .items()
            .iter()
            .enumerate()
            .filter(|(_, b)| {
                filter.is_empty()
                    || b.label().to_lowercase().contains(&filter)
                    || b.path.to_string_lossy().to_lowercase().contains(&filter)
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Handle a key that arrived while the bookmark list is open. `height` is the number of rows in the list.
    pub fn on_bookmark_input(&mut self, input: BookmarkInput, height: usize) {
        if self.bookmark_list.is_none() {
            return;
        }
        let matches = self.bookmark_matches();
        let Some(list) = self.bookmark_list.as_mut() else {
            return;
        };
        let last = matches.len().saturating_sub(1);
        list.selected = list.selected.min(last);
        let chosen = matches
            .get(list.selected)
            .and_then(|&i| self.bookmarks.items().get(i))
            .map(|b| b.path.clone());
        let page = height.max(1);
        match input {
            BookmarkInput::Char(c) => {
                list.filter.push(c);
                list.selected = 0;
            }
            BookmarkInput::Backspace => {
                list.filter.pop();
                list.selected = 0;
            }
            BookmarkInput::Up => list.selected = list.selected.saturating_sub(1),
            BookmarkInput::Down => list.selected = (list.selected + 1).min(last),
            BookmarkInput::PageUp => list.selected = list.selected.saturating_sub(page),
            BookmarkInput::PageDown => list.selected = (list.selected + page).min(last),
            BookmarkInput::Top => list.selected = 0,
            BookmarkInput::Bottom => list.selected = last,
            BookmarkInput::Close => self.bookmark_list = None,
            BookmarkInput::Go => {
                if let Some(dir) = chosen {
                    self.bookmark_list = None;
                    self.go_bookmark(dir);
                }
            }
            BookmarkInput::Add => {
                let dir = self.dir.clone();
                self.start_bookmark_name(dir, false);
            }
            BookmarkInput::Rename => {
                if let Some(dir) = chosen {
                    self.start_bookmark_name(dir, true);
                }
            }
            BookmarkInput::Remove => {
                if let Some(dir) = chosen {
                    match self.bookmarks.remove(&dir) {
                        Ok(_) => {
                            self.message = tr!(
                                "Removed from the bookmarks: {}",
                                "ブックマークから外しました: {}",
                                dir.display()
                            )
                        }
                        Err(e) => {
                            self.message = tr!(
                                "Cannot save the bookmarks: {e}",
                                "ブックマークを保存できません: {e}"
                            )
                        }
                    }
                }
            }
            BookmarkInput::MoveUp | BookmarkInput::MoveDown => {
                if let Some(dir) = chosen {
                    // Neighbors are hidden while filtering, so clear the filter before moving
                    let up = input == BookmarkInput::MoveUp;
                    match self.bookmarks.move_one(&dir, up) {
                        Ok(Some(n)) => {
                            if let Some(list) = self.bookmark_list.as_mut() {
                                list.filter.clear();
                                list.selected = n - 1;
                            }
                        }
                        Ok(None) => {}
                        Err(e) => {
                            self.message = tr!(
                                "Cannot save the bookmarks: {e}",
                                "ブックマークを保存できません: {e}"
                            )
                        }
                    }
                }
            }
        }
    }

    /// Go to a bookmarked folder. In the single-pane layout, show the file list.
    fn go_bookmark(&mut self, dir: PathBuf) {
        if !dir.is_dir() {
            self.message = tr!("Not found: {}", "見つかりません: {}", dir.display());
            return;
        }
        if self.grep.active {
            self.grep.active = false;
        }
        self.dual = true;
        self.focus = Focus::Files;
        self.change_dir(dir);
    }

    /// List shown in the left pane (in place of the preview in the single-pane layout).
    fn list_focus(&self) -> Focus {
        if self.grep.active {
            Focus::Results
        } else {
            Focus::Files
        }
    }

    /// Name shown on the preview frame.
    pub fn preview_title(&self) -> String {
        match &self.preview_path {
            Some(path) if self.grep.active => path
                .strip_prefix(&self.grep.root)
                .unwrap_or(path)
                .display()
                .to_string(),
            _ => self
                .selected_entry()
                .map(|e| e.name.clone())
                .unwrap_or_default(),
        }
    }

    /// Show a loaded document. Called after partial results too, the scroll position stays as it is.
    fn show(&mut self, loaded: Loaded) {
        self.syntax = None;
        self.preview_lines = loaded.rendered.lines;
        self.page_starts = loaded.rendered.page_starts;
        self.image_slots = loaded.rendered.images;
        self.images.set(loaded.images);
        self.format = Some(loaded.format);
        self.encoding = loaded.encoding;
    }

    /// Current page number (from 1) and page count. None if there is only one page.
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

    /// Information for the status line.
    pub fn status_text(&self) -> String {
        if let Some(input) = &self.search.input {
            return format!("/{input}");
        }
        if let Some(input) = &self.grep.input {
            return tr!("Search all: {input}", "全体検索: {input}");
        }
        if let Some(n) = &self.bookmark_name {
            let what = if n.rename {
                pick("Bookmark name", "ブックマークの名前")
            } else {
                pick(
                    "Add bookmark (the name may be empty)",
                    "ブックマークに加える（名前は空でもよい）",
                )
            };
            return format!("{what}: {}", n.text);
        }
        let mut parts = Vec::new();
        if self.grep.active {
            parts.push(self.grep_status());
        }
        if !self.message.is_empty() {
            parts.push(self.message.clone());
        }
        let has_images = self.format == Some(Format::Image) || !self.image_slots.is_empty();
        let image_mode = match self.images.protocol_name() {
            Some(name) if has_images => {
                let keys = &crate::config::get().keys;
                let mut items = vec![tr!("image: {name}", "画像: {name}")];
                if let Some(k) = keys.label(Key::CycleImageProtocol) {
                    items.push(tr!("{k} to switch", "{k} で切替"));
                }
                if let Some(k) = keys.label(Key::RotateRight) {
                    items.push(tr!("{k} to rotate", "{k} で回転"));
                }
                match self.images.rotation_degrees() {
                    0 => {}
                    deg => items.push(format!("{deg}°")),
                }
                let (open, sep, close) = pick((" (", ", ", ")"), ("（", "、", "）"));
                format!("{open}{}{close}", items.join(sep))
            }
            _ => String::new(),
        };
        if self.format == Some(Format::Image) {
            parts.push(format!("{}{image_mode}", Format::Image.label()));
        } else if let Some(format) = self.format {
            let encoding = match self.encoding {
                // UTF-8 is the norm, so show the encoding only when it is something else
                Some(enc) if enc != "UTF-8" => format!(" {enc}"),
                _ => String::new(),
            };
            // The line count while loading is only partial, so do not show it
            let lines = match self.loading {
                Some(_) => String::new(),
                None => tr!(" {} lines", " {}行", self.preview_lines.len()),
            };
            // When coloring, show the language name in place of "text"
            let label = self
                .syntax
                .as_ref()
                .and_then(Highlighter::name)
                .unwrap_or(format.label());
            parts.push(format!("{label}{encoding}{lines}{image_mode}"));
        }
        match self.loading {
            Some(Some((done, total))) => parts.push(tr!(
                "Loading {done}/{total} pages",
                "読み込み中 {done}/{total}ページ"
            )),
            Some(None) => parts.push(pick("Loading…", "読み込み中…").into()),
            None => {}
        }
        if let Some((cur, total)) = self.page_position() {
            parts.push(tr!("Page {cur}/{total}", "ページ {cur}/{total}"));
        }
        if !self.search.query.is_empty() {
            match (self.search.current, self.search.matches.len()) {
                (_, 0) => parts.push(tr!("\"{}\" not found", "「{}」なし", self.search.query)),
                (Some(i), n) => parts.push(tr!(
                    "\"{}\" {}/{n}",
                    "「{}」{}/{n}",
                    self.search.query,
                    i + 1
                )),
                (None, n) => {
                    parts.push(tr!("\"{}\" {n} matches", "「{}」{n}件", self.search.query))
                }
            }
        }
        parts.join(&format!(" {} ", crate::config::get().glyphs().vbar))
    }

    /// Cross-file search status.
    fn grep_status(&self) -> String {
        let g = &self.grep;
        let mut s = match g.hits.len() {
            0 if g.searching() => tr!("All \"{}\" searching", "全体「{}」検索中", g.query),
            0 => tr!("All \"{}\" not found", "全体「{}」なし", g.query),
            n => tr!(
                "All \"{}\" {}/{n} ({} files)",
                "全体「{}」{}/{n}件（{}ファイル）",
                g.query,
                g.selected + 1,
                g.files.len()
            ),
        };
        match g.progress {
            Some((done, total)) if total > 0 => {
                s.push_str(&tr!(" searching {done}/{total}", " 検索中 {done}/{total}"))
            }
            _ => {}
        }
        if g.truncated {
            s.push_str(&tr!(
                " stopped at {}",
                " {}件で打ち切り",
                crate::grep::MAX_HITS
            ));
        }
        s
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
            self.message = tr!("Cannot open: {e}", "開けません: {e}");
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

    /// Handle a key that arrived while a search term is being typed.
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
                // Go to the first match at or below the view position
                self.search.current = None;
                if let Some(line) = self.search.first_from(self.preview_scroll) {
                    self.focus = Focus::Preview;
                    self.scroll_to(line as isize, height);
                }
            }
        }
    }

    /// Handle a key that arrived while a cross-file search term is being typed.
    pub fn on_grep_input(&mut self, input: SearchInput, height: usize) {
        self.height = height;
        let Some(text) = self.grep.input.as_mut() else {
            return;
        };
        match input {
            SearchInput::Char(c) => text.push(c),
            SearchInput::Backspace => {
                if text.pop().is_none() {
                    self.grep.input = None;
                }
            }
            SearchInput::Cancel => self.grep.input = None,
            SearchInput::Commit => {
                let query = self.grep.input.take().unwrap_or_default();
                if !query.is_empty() {
                    self.grep.start(self.dir.clone(), query);
                } else if self.grep.query.is_empty() {
                    return;
                }
                // Confirming an empty term reopens the previous results
                self.grep.active = true;
                self.focus = Focus::Results;
                self.poll_loading();
                self.show_hit();
            }
        }
    }

    /// Keys while the help is open. Only scroll or close; no other actions.
    /// Positions past the end are pulled back when drawing.
    pub fn on_help_key(&mut self, key: Key, height: usize) {
        let Some(top) = self.help else { return };
        let page = height.saturating_sub(2).max(1);
        self.help = match key {
            Key::Help | Key::Quit => None,
            Key::Up => Some(top.saturating_sub(1)),
            Key::Down => Some(top + 1),
            Key::PageUp => Some(top.saturating_sub(page)),
            Key::PageDown => Some(top + page),
            Key::Top => Some(0),
            Key::Bottom => Some(usize::MAX / 2),
            _ => Some(top),
        };
    }

    /// Handle key input. `height` is the number of rows in the preview area.
    pub fn on_key(&mut self, key: Key, height: usize) {
        self.height = height;
        let page = height.max(1) as isize;
        match key {
            Key::Quit => self.quit = true,
            Key::Help => self.help = Some(0),
            Key::ToggleLayout => {
                self.dual = !self.dual;
                if !self.dual && self.focus == Focus::Files {
                    self.focus = Focus::Preview;
                }
            }
            Key::SwitchFocus if self.dual => {
                self.focus = match self.focus {
                    Focus::Files | Focus::Results => Focus::Preview,
                    Focus::Preview => self.list_focus(),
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
                    Focus::Results => {
                        if self.grep.move_selection(delta) {
                            self.show_hit();
                        }
                    }
                    Focus::Preview => self.scroll(delta, height),
                }
            }
            Key::SearchStart => self.search.input = Some(String::new()),
            Key::Grep => self.grep.input = Some(String::new()),
            Key::SearchNext => self.jump_match(true, height),
            Key::SearchPrev => self.jump_match(false, height),
            Key::ScrollRight => self.preview_hscroll += HSCROLL_STEP,
            Key::ScrollLeft => {
                self.preview_hscroll = self.preview_hscroll.saturating_sub(HSCROLL_STEP)
            }
            Key::CycleImageProtocol => self.images.cycle_protocol(),
            Key::RotateRight => self.images.rotate(Turn::Right),
            Key::RotateLeft => self.images.rotate(Turn::Left),
            Key::Recent => self.open_recent_list(),
            Key::Bookmarks => self.open_bookmarks(),
            Key::AddBookmark => self.start_bookmark_name(self.dir.clone(), false),
            Key::GoBookmark(n) => match self.bookmarks.nth(n as usize) {
                Some(b) => {
                    let dir = b.path.clone();
                    self.go_bookmark(dir);
                }
                None => {
                    self.message = tr!("There is no bookmark {n}", "ブックマーク {n} はありません")
                }
            },
            Key::NextPage => self.jump_page(true, height),
            Key::PrevPage => self.jump_page(false, height),
            Key::Enter if self.focus == Focus::Files => self.enter(),
            Key::Enter if self.focus == Focus::Results => self.focus = Focus::Preview,
            Key::Enter => {}
            Key::Back => match self.focus {
                // The result list can be reached in the single-pane layout too
                Focus::Preview if self.dual || self.grep.active => self.focus = self.list_focus(),
                Focus::Preview => {}
                Focus::Results => self.close_results(),
                Focus::Files => self.go_up(),
            },
        }
    }
}

/// Terminal-independent key actions.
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
    Grep,
    NextPage,
    PrevPage,
    ScrollLeft,
    ScrollRight,
    CycleImageProtocol,
    /// Rotate the image 90° clockwise
    RotateRight,
    /// Rotate the image 90° counterclockwise
    RotateLeft,
    /// Open the key help
    Help,
    /// List of recently viewed files
    Recent,
    /// List of bookmarks
    Bookmarks,
    /// Bookmark the current folder
    AddBookmark,
    /// Go to bookmark n (1-9)
    GoBookmark(u8),
}

/// Columns moved by one horizontal scroll.
const HSCROLL_STEP: usize = 8;

/// Keys while a search term is being typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchInput {
    Char(char),
    Backspace,
    Commit,
    Cancel,
}

/// Search state within the preview.
#[derive(Debug, Clone, Default)]
pub struct Search {
    /// Search term being typed (None if not typing)
    pub input: Option<String>,
    /// Confirmed search term
    pub query: String,
    /// Matching line numbers
    pub matches: Vec<usize>,
    /// Currently selected match (index into matches)
    pub current: Option<usize>,
}

impl Search {
    /// Collect lines that match, ignoring case.
    pub fn find_all(&mut self, lines: &Lines) {
        self.current = None;
        self.matches = crate::grep::matching_lines(lines, &self.query);
    }

    fn first_from(&mut self, line: usize) -> Option<usize> {
        if self.matches.is_empty() {
            return None;
        }
        let i = self.matches.iter().position(|&m| m >= line).unwrap_or(0);
        self.current = Some(i);
        Some(self.matches[i])
    }

    /// Go to the next (previous) match, wrapping around at the end.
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn recent_files_are_listed_and_opened_again() {
        let (dir, mut app) = setup("recent");
        let dir = dir.canonicalize().unwrap();
        std::fs::write(dir.join("sub").join(".note.txt"), "hidden\n").unwrap();
        app.recent = Recent::at(None, Some(Duration::ZERO));
        // a.txt is viewed; the unreadable b.pdf (a binary) is not recorded
        app.on_key(Key::Down, 5);
        app.on_key(Key::Down, 5);
        assert_eq!(app.preview_path, Some(dir.join("a.txt")));
        assert!(app.recent_wait().is_some());
        app.poll_loading();
        assert_eq!(app.recent_wait(), None);
        app.on_key(Key::Down, 5);
        assert_eq!(app.preview_path, Some(dir.join("b.pdf")));
        app.poll_loading();
        // A hidden file, viewed some other way
        app.open_preview(Some(dir.join("sub").join(".note.txt")));
        app.on_exit();

        app.on_key(Key::Recent, 5);
        let names: Vec<String> = (app.recent_list.as_ref().unwrap().items.iter())
            .map(|f| f.name())
            .collect();
        assert_eq!(names, [".note.txt", "a.txt"]);
        // Enter goes back to the file viewed before, in the preview
        app.on_recent_input(BookmarkInput::Go, 5);
        assert!(app.recent_list.is_none());
        assert_eq!(app.preview_path, Some(dir.join("a.txt")));
        assert_eq!(app.focus, Focus::Preview);
        assert_eq!(app.selected_entry().unwrap().name, "a.txt");

        // Filter, and open the hidden file in the other folder
        app.on_key(Key::Recent, 5);
        for c in "NOTE".chars() {
            app.on_recent_input(BookmarkInput::Char(c), 5);
        }
        app.on_recent_input(BookmarkInput::Go, 5);
        assert_eq!(app.dir, dir.join("sub"));
        assert_eq!(app.preview_title(), ".note.txt");
        assert_eq!(app.preview_lines.get(0), Some("hidden"));

        // A file that is gone says so; Delete takes it off the list
        std::fs::remove_file(dir.join("a.txt")).unwrap();
        app.on_key(Key::Recent, 5);
        let list = app.recent_list.as_ref().unwrap();
        assert_eq!(list.chosen(), Some(dir.join("a.txt")));
        assert!(list.matches()[list.selected].missing);
        app.on_recent_input(BookmarkInput::Go, 5);
        assert!(app.message.contains("見つかりません"), "{}", app.message);
        app.on_key(Key::Recent, 5);
        app.on_recent_input(BookmarkInput::Remove, 5);
        assert_eq!(app.recent_list.as_ref().unwrap().items.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bookmarks_add_go_rename_and_reorder() {
        let (dir, mut app) = setup("bookmark");
        let dir = dir.canonicalize().unwrap();
        let sub = dir.join("sub");
        // Add the current folder with a name
        app.on_key(Key::AddBookmark, 5);
        for c in "本".chars() {
            app.on_bookmark_name_input(SearchInput::Char(c));
        }
        app.on_bookmark_name_input(SearchInput::Commit);
        assert_eq!(app.bookmarks.nth(1).unwrap().path, dir);
        assert!(app.message.contains("1 キー"), "{}", app.message);
        // The same folder is not added twice
        app.on_key(Key::AddBookmark, 5);
        assert!(app.bookmark_name.is_none());

        // Go into a subfolder and add it without a name
        app.change_dir(sub.clone());
        app.on_key(Key::AddBookmark, 5);
        app.on_bookmark_name_input(SearchInput::Commit);
        assert_eq!(app.bookmarks.nth(2).unwrap().name, None);

        // Key 1 goes back. The file list is shown even in the single-pane layout
        app.dual = false;
        app.on_key(Key::GoBookmark(1), 5);
        assert_eq!(app.dir, dir);
        assert!(app.dual && app.focus == Focus::Files);
        app.on_key(Key::GoBookmark(9), 5);
        assert!(app.message.contains("ありません"));

        // List: filter, reorder, rename, go
        app.on_key(Key::Bookmarks, 5);
        assert_eq!(
            app.bookmark_list.as_ref().unwrap().selected,
            0,
            "いまのフォルダを選ぶ"
        );
        app.on_bookmark_input(BookmarkInput::Char('s'), 5);
        app.on_bookmark_input(BookmarkInput::Char('u'), 5);
        assert_eq!(app.bookmark_matches(), [1]);
        app.on_bookmark_input(BookmarkInput::MoveUp, 5);
        assert_eq!(app.bookmarks.nth(1).unwrap().path, sub);
        assert_eq!(app.bookmark_list.as_ref().unwrap().filter, "");
        app.on_bookmark_input(BookmarkInput::Rename, 5);
        for c in "下".chars() {
            app.on_bookmark_name_input(SearchInput::Char(c));
        }
        app.on_bookmark_name_input(SearchInput::Commit);
        assert_eq!(app.bookmarks.nth(1).unwrap().name.as_deref(), Some("下"));
        app.on_bookmark_input(BookmarkInput::Go, 5);
        assert!(app.bookmark_list.is_none());
        assert_eq!(app.dir, sub);

        // Remove (the folder itself stays)
        app.on_key(Key::Bookmarks, 5);
        app.on_bookmark_input(BookmarkInput::Remove, 5);
        assert_eq!(app.bookmarks.items().len(), 1);
        assert!(sub.is_dir());
        app.on_bookmark_input(BookmarkInput::Close, 5);
        assert!(app.bookmark_list.is_none());

        // Do not go to a folder that cannot be found
        app.bookmarks.add(&dir.join("gone"), None).unwrap();
        app.on_key(Key::GoBookmark(2), 5);
        assert!(app.message.contains("見つかりません"));
        assert_eq!(app.dir, sub);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reopening_a_file_resumes_where_reading_stopped() {
        let (dir, mut app) = setup("resume");
        let long: String = (0..100).map(|i| format!("{i}\n")).collect();
        std::fs::write(dir.join("long.txt"), long).unwrap();
        app.height = 10;
        let path = dir.join("long.txt");
        app.open_preview(Some(path.clone()));
        app.wait_loading(Duration::from_secs(5));
        app.scroll_to(42, 10);
        app.open_preview(Some(dir.join("a.txt")));
        assert_eq!(app.preview_scroll, 0);
        app.cache = PreviewCache::default();
        app.open_preview(Some(path.clone()));
        app.wait_loading(Duration::from_secs(5));
        assert_eq!(app.preview_scroll, 42);
        // After going back to the top and leaving, start from the top next time
        app.scroll_to(0, 10);
        app.open_preview(Some(dir.join("a.txt")));
        assert!(app.positions.get(&path).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn returning_to_a_file_reuses_the_loaded_preview() {
        let (dir, mut app) = setup("cache");
        std::fs::write(dir.join("c.txt"), "x\ny\n").unwrap();
        let a = dir.join("a.txt");
        app.open_preview(Some(a.clone()));
        assert!(app.complete);
        app.search.query = "3".into();
        app.search.find_all(&app.preview_lines);
        app.open_preview(Some(dir.join("c.txt")));
        assert_eq!(app.preview_lines, vec!["x", "y"]);
        app.search.query = "3".into();
        // Going back does not request loading; the kept preview is shown at once
        app.input_pending = true;
        app.open_preview(Some(a.clone()));
        assert!(app.loading.is_none());
        assert_eq!(app.preview_lines, vec!["1", "2", "3", "4", "5"]);
        assert_eq!(app.search.matches, vec![2]);

        // A changed file is read again
        app.input_pending = false;
        app.open_preview(Some(dir.join("c.txt")));
        std::fs::write(&a, "changed\n").unwrap();
        app.open_preview(Some(a));
        assert_eq!(app.preview_lines, vec!["changed"]);
        std::fs::remove_dir_all(dir).unwrap();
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

        // After entering a subdirectory and coming back, the original entry is selected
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
        assert_eq!(
            crate::lang::with(crate::lang::Lang::En, || app.status_text()),
            "Text 20 lines │ \"apple\" 1/3"
        );

        app.on_key(Key::SearchNext, 5);
        assert_eq!(app.preview_scroll, 10);
        app.on_key(Key::SearchNext, 5);
        // Line 17 is near the end, so the view stops at the last screen (20-5=15)
        assert_eq!(app.preview_scroll, 15);
        app.on_key(Key::SearchNext, 5);
        assert_eq!(app.preview_scroll, 3);
        app.on_key(Key::SearchPrev, 5);
        assert_eq!(app.search.current, Some(2));

        // Cancelling input keeps the confirmed search term
        app.on_key(Key::SearchStart, 5);
        app.on_search_input(SearchInput::Char('x'), 5);
        assert_eq!(app.status_text(), "/x");
        app.on_search_input(SearchInput::Cancel, 5);
        assert_eq!(app.search.query, "apple");

        type_search(&mut app, "zzz", 5);
        assert!(app.status_text().ends_with("「zzz」なし"));

        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Run the cross-file search to the end.
    fn finish_grep(app: &mut App) {
        while app.grep.searching() {
            std::thread::sleep(Duration::from_millis(5));
            app.poll_loading();
        }
    }

    #[test]
    fn grep_across_files_and_jump_into_preview() {
        let dir = std::env::temp_dir().join(format!("wviewer-grepui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        std::fs::copy(fixtures.join("sample.docx"), dir.join("docs/report.docx")).unwrap();
        let text: String = (0..40).map(|i| format!("行 {i}\n")).collect();
        std::fs::write(dir.join("memo.txt"), text + "最後の段落ではない\n").unwrap();
        let mut app = App::new(&dir).unwrap();

        app.on_key(Key::Grep, 5);
        assert_eq!(app.status_text(), "全体検索: ");
        for c in "段落".chars() {
            app.on_grep_input(SearchInput::Char(c), 5);
        }
        app.on_grep_input(SearchInput::Commit, 5);
        finish_grep(&mut app);
        assert_eq!(app.focus, Focus::Results);
        let names: Vec<_> = (0..app.grep.files.len())
            .map(|i| {
                app.grep
                    .display_path(i)
                    .replace(std::path::MAIN_SEPARATOR, "/")
            })
            .collect();
        assert_eq!(names, vec!["memo.txt", "docs/report.docx"]);
        assert_eq!(app.grep.hits.len(), 3);

        // The first match is in the preview, scrolled to its line
        assert_eq!(app.preview_title(), "memo.txt");
        assert_eq!(app.preview_scroll, 36); // end when viewing 41 lines at height 5
        assert_eq!(app.search.query, "段落");
        assert_eq!(app.search.matches, vec![40]);

        // The next match is in another file
        app.on_key(Key::Down, 5);
        assert_eq!(
            app.preview_title().replace(std::path::MAIN_SEPARATOR, "/"),
            "docs/report.docx"
        );
        let line = app.grep.hits[1].line;
        let visible =
            |app: &App, line| (app.preview_scroll..app.preview_scroll + 5).contains(&line);
        assert!(visible(&app, line));
        assert!(app.preview_lines[line].contains("段落"));
        assert_eq!(app.search.current, Some(0));
        assert!(
            app.status_text()
                .starts_with("全体「段落」2/3件（2ファイル）")
        );

        // Moving to the next match in the same file does not reload
        app.on_key(Key::Down, 5);
        assert!(visible(&app, app.grep.hits[2].line));
        assert_eq!(app.search.current, Some(1));

        // Enter goes to the preview, back goes to the result list, back again to the file list
        app.on_key(Key::Enter, 5);
        assert_eq!(app.focus, Focus::Preview);
        app.on_key(Key::Back, 5);
        assert_eq!(app.focus, Focus::Results);
        app.on_key(Key::Back, 5);
        assert_eq!(app.focus, Focus::Files);
        assert!(!app.grep.active);
        assert_eq!(app.preview_title(), "..");

        // Confirming an empty term goes back to the previous results
        app.on_key(Key::Grep, 5);
        app.on_grep_input(SearchInput::Commit, 5);
        assert_eq!(app.focus, Focus::Results);
        assert_eq!(app.grep.selected, 2);
        assert_eq!(
            app.preview_title().replace(std::path::MAIN_SEPARATOR, "/"),
            "docs/report.docx"
        );

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn page_jumps() {
        let dir = std::env::temp_dir().join(format!("wviewer-page-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("p.txt"), "").unwrap();
        let mut app = App::new(&dir.join("p.txt")).unwrap();
        // There is no multi-page loader yet, so give the page information directly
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
