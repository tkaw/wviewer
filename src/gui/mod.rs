//! GUI (`wviewer --gui`).
//!
//! Loading and search are the same as in the TUI; only display is done with egui.
//! To stay light on large files, the document is split into one item per line and only visible items are drawn.

mod bookmarks_view;
mod epub_view;
mod html;
mod math;
mod pdf;
mod pdf_layout;
mod pdf_view;
mod recent_view;
mod view;
#[cfg(all(feature = "html", target_os = "linux"))]
mod webkit;
mod worker;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{
    self, Align, Color32, FontId, Key, Label, Pos2, Rect, RichText, ScrollArea, Sense, TextFormat,
    TextWrapMode, TextureHandle, TextureOptions, Ui, Vec2, pos2, text::LayoutJob, vec2,
};

use crate::grep::Grep;
use crate::lang::pick;
use crate::loader::Format;
use crate::positions::{Position, Positions};
use crate::syntax::{self, Highlighter};
use view::{Kind, View};
use worker::{Update, Worker};

/// Maximum number of body lines to wrap. Beyond this, measuring line heights takes too long, so nothing wraps.
const MAX_WRAP_LINES: usize = 20_000;
/// Number of fully read documents to keep.
const CACHE_SIZE: usize = 12;

/// If the WVIEWER_TRACE environment variable is set, write events to standard error for timing.
pub(crate) fn trace(what: impl FnOnce() -> String) {
    use std::sync::OnceLock;
    static START: OnceLock<Option<std::time::Instant>> = OnceLock::new();
    let start =
        START.get_or_init(|| std::env::var_os("WVIEWER_TRACE").map(|_| std::time::Instant::now()));
    if let Some(t) = start {
        eprintln!("[{:7.1}ms] {}", t.elapsed().as_secs_f64() * 1000.0, what());
    }
}

/// Window icon (an open book). The source picture is assets/icon.svg
fn app_icon() -> Arc<egui::IconData> {
    let rgba = image::load_from_memory_with_format(
        include_bytes!("../../assets/icon-256.png"),
        image::ImageFormat::Png,
    )
    .map(|img| img.into_rgba8())
    .unwrap_or_default();
    Arc::new(egui::IconData {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

/// Start the GUI. `start` is a directory or a file. `warnings` (problems with the config file) are shown in the status bar.
pub fn run(start: PathBuf, warnings: &[String]) -> Result<(), String> {
    // On Linux Wayland the HTML WebView cannot be embedded, so start under XWayland (X11).
    // If X11 cannot be reached, start again on Wayland (HTML is shown as text)
    if html::prefer_x11() {
        match run_with(start.clone(), warnings, true) {
            Err(e) => trace(|| {
                tr!(
                    "Cannot start on X11, starting on Wayland: {e}",
                    "X11 で起動できないので Wayland で起動します: {e}"
                )
            }),
            ok => return ok,
        }
    }
    run_with(start, warnings, false)
}

fn run_with(start: PathBuf, warnings: &[String], _x11: bool) -> Result<(), String> {
    let warnings = warnings.join(" / ");
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("wviewer")
            .with_icon(app_icon())
            // Name the Linux desktop uses to find the icon (Wayland app_id, X11 WM_CLASS).
            // Matches assets/wviewer.desktop. Needed because on Wayland a window cannot hand over an icon
            .with_app_id("wviewer")
            .with_inner_size([1200.0, 800.0])
            .with_drag_and_drop(true),
        // System fonts are loaded below with a locale, to prefer Japanese glyph shapes
        system_font_fallback: false,
        ..Default::default()
    };
    #[cfg(all(feature = "html", target_os = "linux"))]
    if _x11 {
        options.event_loop_builder = Some(Box::new(|builder| {
            use winit::platform::x11::EventLoopBuilderExtX11;
            builder.with_x11();
        }));
    }
    eframe::run_native(
        "wviewer",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.add_font_provider(Arc::new(
                egui_system_font_provider::SystemFontProvider::new().with_locale(Some("ja")),
            ));
            Ok(Box::new(Gui::new(&cc.egui_ctx, &start, warnings)))
        }),
    )
    .map_err(|e| {
        tr!(
            "Could not start the GUI: {e}",
            "GUI を起動できませんでした: {e}"
        )
    })
}

struct Entry {
    name: String,
    path: PathBuf,
    is_dir: bool,
}

/// What receives key input (same idea as Focus in the terminal version).
#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum Pane {
    /// The list on the left (files, search results, bookmarks, recent files)
    List,
    /// The body on the right
    Body,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum LeftTab {
    Files,
    Grep,
    Bookmarks,
    Recent,
}

/// Vertical positions of the items. Measured again only when the width or the document changes.
#[derive(Default)]
struct Layout {
    /// Width (when wrapping), wrapping, document, height (when there are images), text size
    key: Option<(u32, bool, u64, u32, u32, u8)>,
    tops: Vec<f32>,
    total: f32,
    content_width: f32,
    /// Width of the widest table or formula. Even when wrapping, horizontal scrolling reaches this width
    table_width: f32,
    /// Visible width when it was laid out
    pane_width: f32,
}

struct Gui {
    dir: PathBuf,
    entries: Vec<Entry>,
    selected: Option<usize>,
    scroll_files: bool,

    worker: Worker,
    path: Option<PathBuf>,
    format: Option<Format>,
    view: Arc<View>,
    /// Source code coloring (text only, and only when the language is known)
    syntax: Option<Highlighter>,
    /// Increased whenever the document is replaced (marks item positions and images for rebuilding)
    generation: u64,
    /// Some while loading (with progress for paged formats)
    loading: Option<Option<(usize, usize)>>,
    error: Option<String>,
    cache: Vec<(PathBuf, Format, Arc<View>)>,
    textures: HashMap<usize, TextureHandle>,
    /// Parts of formulas drawn as pictures
    outlines: math::Outlines,
    /// The document shown, for copying formulas as their source
    copy_view: Arc<std::sync::Mutex<Arc<View>>>,
    /// How many 90° clockwise turns to show the images of the current document with (reset to 0 when another file opens)
    image_rotation: u8,
    layout: Layout,
    wrap: bool,

    search: String,
    searched: String,
    matches: Vec<usize>,
    match_set: HashSet<usize>,
    current_match: Option<usize>,
    focus_search: bool,

    grep: Grep,
    grep_query: String,
    focus_grep: bool,
    tab: LeftTab,
    /// Line to go to when opened from cross-file search results (line number in the TUI display)
    jump_line: Option<usize>,

    /// Item to show on the next draw
    scroll_to_item: Option<usize>,
    /// Vertical position to move to on the next draw
    scroll_to_y: Option<f32>,
    /// Horizontal position to move to on the next draw
    scroll_to_x: Option<f32>,
    /// Top and height, left and width of the currently visible area
    view_top: f32,
    view_left: f32,
    view_width: f32,
    view_height: f32,
    message: String,
    /// Web link whose opening in the browser is being confirmed
    confirm_url: Option<String>,
    /// Whether the key help is open
    show_help: bool,
    /// Whether keys such as ↑↓ act on the list or the body
    pane: Pane,
    /// Whether the list on the left is shown (toggled with toggle_layout in [keys])
    show_left: bool,
    /// Height of one body line step (line height of the last drawn document)
    line_height: f32,
    /// Tab key taken before egui uses it to move between input fields
    held_tabs: Vec<Key>,

    /// Thread that draws PDF pages as images
    renderer: pdf::Renderer,
    /// Whether pdfium could be loaded (None if not known yet)
    pdfium: Option<Result<(), String>>,
    pdf: Option<pdf_view::PdfState>,
    /// Whether to show PDFs as page images (false: text only)
    page_mode: bool,
    /// One page per row or two side by side, and in which order. Kept while other files are opened; starts from the config file
    pdf_pages: pdf_layout::Arrangement,
    /// PDF zoom (None: fit to the window)
    pdf_zoom: Option<f32>,
    /// Zoom when fitted to the window
    pdf_fit_zoom: f32,
    /// Size of text and rendered HTML / EPUB pages (1.0: normal). Kept while other files are opened
    zoom: f32,
    /// Item to keep at the top after the text size changed
    zoom_anchor: Option<usize>,
    /// Brightness of the whole window (1.0: normal, smaller: darker). Starts from the config file
    brightness: f32,
    pdf_scroll_to_hit: bool,
    /// Kept PDFs (the last viewed at the end)
    pdf_cache: Vec<pdf_view::PdfState>,
    /// Page to go to when opened from cross-file search results, and which match on that page
    pdf_jump: Option<(usize, usize)>,
    /// Page width (pixels) when drawn at the current width, used for reading ahead
    pdf_render_width: u32,
    /// When a cross-file search result was selected (for timing the read-ahead)
    hit_selected_at: Option<std::time::Instant>,

    /// WebView that shows HTML as it looks
    html: html::HtmlView,
    /// Last read position of each file
    positions: Positions,
    /// Earlier position in the opened file not yet returned to
    resume: Option<Position>,
    /// EPUB being shown rendered
    epub: Option<epub_view::EpubState>,
    /// Temporary folder the EPUB was unpacked to (removed on exit)
    epub_dirs: Vec<PathBuf>,
    /// Chapter to go to in an EPUB opened from cross-file search results
    epub_jump: Option<(usize, Option<String>)>,
    /// Scroll position within the chapter to return to when the EPUB opens
    epub_resume_y: Option<f32>,
    /// Where the WebView goes in this draw (None if HTML is not being shown rendered)
    html_rect: Option<Rect>,
    /// Folder bookmarks
    bookmarks: crate::bookmarks::Bookmarks,
    bm_tab: bookmarks_view::BookmarkTab,
    /// Bookmark name being typed
    bm_name: Option<bookmarks_view::NameEdit>,
    /// Recently viewed files
    recent: crate::recent::Recent,
    recent_tab: recent_view::RecentTab,
}

impl Gui {
    fn new(ctx: &egui::Context, start: &Path, warnings: String) -> Self {
        let ctx2 = ctx.clone();
        let ctx3 = ctx.clone();
        let mut gui = Gui {
            dir: PathBuf::new(),
            entries: Vec::new(),
            selected: None,
            scroll_files: true,
            worker: Worker::new(move || ctx2.request_repaint()),
            path: None,
            format: None,
            view: Arc::new(View::default()),
            syntax: None,
            generation: 0,
            loading: None,
            error: None,
            cache: Vec::new(),
            textures: HashMap::new(),
            outlines: math::Outlines::default(),
            copy_view: math::CopySource::register(ctx),
            image_rotation: 0,
            layout: Layout::default(),
            wrap: true,
            search: String::new(),
            searched: String::new(),
            matches: Vec::new(),
            match_set: HashSet::new(),
            current_match: None,
            focus_search: false,
            grep: Grep::default(),
            grep_query: String::new(),
            focus_grep: false,
            tab: LeftTab::Files,
            jump_line: None,
            scroll_to_item: None,
            scroll_to_y: None,
            scroll_to_x: None,
            view_top: 0.0,
            view_left: 0.0,
            view_width: 0.0,
            view_height: 0.0,
            message: String::new(),
            confirm_url: None,
            show_help: false,
            pane: Pane::List,
            show_left: true,
            line_height: 20.0,
            held_tabs: Vec::new(),
            renderer: pdf::Renderer::new(move || ctx3.request_repaint()),
            pdfium: None,
            pdf: None,
            page_mode: true,
            pdf_pages: pdf_view::configured_pages(),
            pdf_zoom: None,
            pdf_fit_zoom: 1.0,
            zoom: 1.0,
            zoom_anchor: None,
            brightness: crate::config::get().brightness,
            pdf_scroll_to_hit: false,
            pdf_cache: Vec::new(),
            pdf_jump: None,
            pdf_render_width: 0,
            hit_selected_at: None,
            html: html::HtmlView::new(),
            positions: Positions::load(),
            resume: None,
            epub: None,
            epub_dirs: Vec::new(),
            epub_jump: None,
            epub_resume_y: None,
            html_rect: None,
            bookmarks: crate::bookmarks::Bookmarks::load_default(),
            bm_tab: Default::default(),
            bm_name: None,
            recent: crate::recent::Recent::load_default(),
            recent_tab: Default::default(),
        };
        gui.open_path(start);
        // After opening, because opening a folder clears the message
        if !warnings.is_empty() {
            gui.message = warnings;
        }
        gui
    }

    /// For a directory, list its contents; for a file, list its directory and open it.
    fn open_path(&mut self, start: &Path) {
        if start.is_dir() {
            self.change_dir(start.to_path_buf());
            return;
        }
        let dir = start
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        self.change_dir(dir);
        let name = start.file_name();
        if let Some(i) = self
            .entries
            .iter()
            .position(|e| Some(e.path.file_name()) == Some(name))
        {
            self.select(i);
        } else {
            self.open_file(start.to_path_buf());
        }
    }

    /// Open the destination of a link in HTML. Local files open in wviewer, the web in the OS browser.
    fn follow_link(&mut self, url: &str) {
        match html::parse_link(url) {
            Some(html::Link::File { path, fragment }) => {
                // To another chapter in the EPUB
                if self.epub_follow(&path, fragment.clone()) {
                    return;
                }
                if !path.exists() {
                    self.message = tr!(
                        "Link target not found: {}",
                        "リンク先が見つかりません: {}",
                        path.display()
                    );
                    return;
                }
                if let Some(f) = fragment
                    && html::is_html(&path)
                {
                    self.html.open_fragment(&path, f);
                }
                self.tab = LeftTab::Files;
                self.open_path(&path);
            }
            // Links out are opened only after showing the destination and asking (the default is "do not open")
            Some(html::Link::External(url)) => self.confirm_url = Some(url),
            None => {
                self.message = tr!(
                    "This link cannot be opened: {url}",
                    "このリンクは開けません: {url}"
                )
            }
        }
    }

    fn change_dir(&mut self, dir: PathBuf) {
        let dir = dir.canonicalize().unwrap_or(dir);
        match list_dir(&dir) {
            Ok(entries) => {
                // When going back to the parent, select the directory we came out of
                let came_from = self.dir.clone();
                self.dir = dir;
                self.entries = entries;
                self.selected = self.entries.iter().position(|e| e.path == came_from);
                self.scroll_files = true;
                self.message.clear();
            }
            Err(e) => {
                self.message = tr!("Cannot open {}: {e}", "{} を開けません: {e}", dir.display())
            }
        }
    }

    fn select(&mut self, i: usize) {
        let Some(entry) = self.entries.get(i) else {
            return;
        };
        self.selected = Some(i);
        self.scroll_files = true;
        if !entry.is_dir {
            let path = entry.path.clone();
            self.jump_line = None;
            self.pdf_jump = None;
            self.open_file(path);
        }
    }

    fn activate(&mut self, i: usize) {
        match self.entries.get(i) {
            Some(e) if e.is_dir => {
                let path = e.path.clone();
                self.change_dir(path);
            }
            Some(_) => self.select(i),
            None => {}
        }
    }

    fn open_file(&mut self, path: PathBuf) {
        if self.path.as_ref() == Some(&path) && self.loading.is_none() && self.error.is_none() {
            self.apply_jump();
            return;
        }
        self.remember_position();
        self.note_recent();
        self.watch_recent(&path);
        self.stash_pdf(&path);
        if self.path.as_ref() != Some(&path) {
            self.image_rotation = 0;
        }
        self.path = Some(path.clone());
        self.error = None;
        // When opened from cross-file search results, go to that match (not back to the earlier position)
        self.resume = if self.jump_line.is_none() {
            self.positions.get(&path)
        } else {
            None
        };
        if let Some(y) = self.resume.and_then(|r| r.html_y)
            && html::is_html(&path)
        {
            self.html.restore_scroll(&path, y);
        }
        if let Some(pos) = self.cache.iter().position(|(p, ..)| *p == path) {
            let (p, format, view) = self.cache.remove(pos);
            self.cache.push((p, format, Arc::clone(&view)));
            self.worker.cancel();
            self.loading = None;
            self.set_view(format, view, true);
            return;
        }
        self.loading = Some(None);
        self.format = None;
        self.set_view_empty();
        // For a PDF, open and draw the pages without waiting for the text to be read
        if matches!(self.pdfium, Some(Ok(())))
            && crate::loader::detect(&path).ok() == Some(Format::Pdf)
        {
            self.format = Some(Format::Pdf);
            self.open_pdf_if_needed();
        }
        self.worker.request(path);
    }

    fn reload(&mut self) {
        if let Some(path) = self.path.take() {
            self.cache.retain(|(p, ..)| *p != path);
            self.forget_pdf(&path);
            self.open_file(path);
        }
    }

    fn set_view_empty(&mut self) {
        self.view = Arc::new(View::default());
        self.syntax = None;
        self.generation += 1;
        self.textures.clear();
        self.scroll_to_y = Some(0.0);
        self.rematch();
    }

    /// Replace the document shown. If `fresh`, show it from the top (or the jump target).
    fn set_view(&mut self, format: Format, view: Arc<View>, fresh: bool) {
        self.format = Some(format);
        self.view = view;
        self.start_syntax();
        self.generation += 1;
        self.textures.clear();
        self.outlines.clear();
        if let Ok(mut shown) = self.copy_view.lock() {
            *shown = Arc::clone(&self.view);
        }
        // A PDF in page view does not move when its text finishes loading
        if fresh && !self.pdf_active() {
            self.scroll_to_y = Some(0.0);
        }
        self.rematch();
        self.open_pdf_if_needed();
        self.apply_jump();
    }

    /// Start coloring text whose language is known (can be turned off in the config). Only when every item is a body line
    /// (so item numbers are line numbers).
    fn start_syntax(&mut self) {
        self.syntax = None;
        if !crate::config::get().syntax_highlight || self.format != Some(Format::Text) {
            return;
        }
        let Some(path) = &self.path else {
            return;
        };
        let view = &self.view;
        if view.items.iter().all(|i| matches!(i.kind, Kind::Text(_))) {
            let lines = view.items.iter().map(|i| match &i.kind {
                Kind::Text(s) => s.as_str(),
                _ => "",
            });
            self.syntax = Highlighter::new(path, lines);
        }
    }

    /// In text display, go to the earlier reading line once it has been read.
    fn apply_resume_text(&mut self) {
        let Some(r) = self.resume else {
            return;
        };
        // For a position remembered in page view (PDF) or an EPUB chapter, the top of that page
        let item = if r.line > 0 {
            let reached = self.view.items.last().is_some_and(|i| i.line >= r.line);
            if !reached && self.loading.is_some() {
                return;
            }
            Some(self.view.item_at_line(r.line))
        } else if let Some((p, _)) = r.page.filter(|&(p, _)| p > 0) {
            match self.view.page_items.get(p) {
                Some(&i) => Some(i),
                None if self.loading.is_some() => return,
                None => None,
            }
        } else {
            None
        };
        let Some(item) = item else {
            self.resume = None;
            return;
        };
        if let Some(&top) = self.layout.tops.get(item) {
            self.scroll_to_y = Some(top);
            self.scroll_to_item = None;
        }
        self.resume = None;
    }

    /// Remember the reading position in the file open now.
    fn remember_position(&mut self) {
        let Some(path) = self.path.clone() else {
            return;
        };
        // If not yet back at the earlier position (moved on to another file at once), keep the earlier one
        if self.resume.is_some() || self.error.is_some() {
            return;
        }
        let old = self.positions.get(&path).unwrap_or_default();
        let pos = if self.epub_active() {
            let Some(e) = &self.epub else {
                return;
            };
            let Some(target) = e.chapter_path() else {
                return;
            };
            // In text display (and the TUI), the first line of that chapter
            let line = self
                .view
                .page_items
                .get(e.chapter)
                .and_then(|&i| self.view.items.get(i))
                .map_or(0, |i| i.line);
            Position {
                line,
                page: Some((e.chapter, 0.0)),
                html_y: Some(self.html.scroll_y(&target).unwrap_or(0.0)),
            }
        } else if self.html_active() {
            let Some(y) = self.html.scroll_y(&path) else {
                return;
            };
            Position {
                html_y: Some(y),
                ..old
            }
        } else if self.pdf_active() {
            let Some(p) = &self.pdf else {
                return;
            };
            let Some(l) = p.layout.as_ref().filter(|l| !l.rows.is_empty()) else {
                return;
            };
            let (page, frac) = l.position(self.view_top);
            let line = self
                .view
                .page_items
                .get(page)
                .and_then(|&i| self.view.items.get(i))
                .map_or(old.line, |i| i.line);
            Position {
                line,
                page: Some((page, frac)),
                ..old
            }
        } else {
            if self.view.items.is_empty() || self.layout.tops.is_empty() {
                return;
            }
            let item = self
                .layout
                .tops
                .partition_point(|&t| t <= self.view_top + 0.5)
                .saturating_sub(1)
                .min(self.view.items.len() - 1);
            let line = self.view.items[item].line;
            let paged = matches!(self.format, Some(Format::Pdf | Format::Epub));
            let page = paged.then(|| (self.view.page_of(item), 0.0));
            let page = page.or(old.page.filter(|_| line == old.line));
            Position {
                line,
                page,
                // When the chapter changes, the scroll position within the chapter no longer applies
                html_y: old
                    .html_y
                    .filter(|_| page.map(|p| p.0) == old.page.map(|p| p.0)),
            }
        };
        self.positions.set(&path, pos);
        self.positions.save();
    }

    /// When opened from cross-file search results, go to that line.
    fn apply_jump(&mut self) {
        let Some(line) = self.jump_line else {
            return;
        };
        let reached = self.view.items.last().is_some_and(|i| i.line >= line);
        if reached || self.loading.is_none() {
            let item = self.view.item_at_line(line);
            self.scroll_to_item = Some(item);
            self.current_match = self.matches.iter().position(|&m| m == item);
            self.jump_line = None;
        }
    }

    fn poll(&mut self) {
        while let Some(update) = self.worker.try_recv() {
            match update {
                Update::Partial(format, view, progress) => {
                    trace(|| format!("text partial {progress:?}"));
                    let fresh = self.view.items.is_empty();
                    self.loading = Some(progress);
                    self.set_view(format, view, fresh);
                }
                Update::Done(Ok((format, view))) => {
                    trace(|| "text done".into());
                    let fresh = self.view.items.is_empty();
                    self.loading = None;
                    if let Some(path) = &self.path {
                        self.cache.retain(|(p, ..)| p != path);
                        self.cache.push((path.clone(), format, Arc::clone(&view)));
                        if self.cache.len() > CACHE_SIZE {
                            self.cache.remove(0);
                        }
                    }
                    self.set_view(format, view, fresh);
                }
                Update::Done(Err(e)) => {
                    self.loading = None;
                    self.error = Some(e);
                    self.recent.watch(None);
                    self.jump_line = None;
                    self.set_view_empty();
                }
            }
        }
        let had_hits = !self.grep.hits.is_empty();
        if self.grep.poll(Duration::ZERO) && !had_hits && !self.grep.hits.is_empty() {
            self.open_hit(0);
        }
    }

    // ---- In-page search ----

    fn rematch(&mut self) {
        let changed = self.searched != self.search;
        self.searched = self.search.clone();
        if changed {
            self.pdf_search();
        }
        self.matches = self.view.find(&self.search);
        self.match_set = self.matches.iter().copied().collect();
        self.current_match = None;
    }

    fn step_match(&mut self, forward: bool) {
        if self.searched != self.search {
            self.rematch();
        }
        if self.pdf_active() {
            self.pdf_step(forward);
            return;
        }
        if self.html_active() {
            self.html.find(&self.search, forward);
            return;
        }
        let n = self.matches.len();
        if n == 0 {
            if !self.search.is_empty() {
                self.message = tr!("\"{}\" not found", "「{}」は見つかりません", self.search);
            }
            return;
        }
        let top = self.top_item();
        let i = match self.current_match {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None if forward => self.matches.iter().position(|&m| m >= top).unwrap_or(0),
            None => self.matches.iter().rposition(|&m| m < top).unwrap_or(n - 1),
        };
        self.current_match = Some(i);
        self.scroll_to_item = Some(self.matches[i]);
        self.message.clear();
    }

    // ---- Cross-file search ----

    fn start_grep(&mut self) {
        let q = self.grep_query.trim().to_owned();
        if q.is_empty() {
            return;
        }
        self.grep.start(self.dir.clone(), q.clone());
        self.tab = LeftTab::Grep;
        self.show_left = true;
        self.pane = Pane::List;
        // Put the same term in the in-page search too, so the match stands out where it opens
        self.search = q;
        self.rematch();
    }

    fn open_hit(&mut self, i: usize) {
        let Some(hit) = self.grep.hits.get(i) else {
            return;
        };
        self.grep.selected = i;
        let path = self.grep.files[hit.file].clone();
        trace(|| format!("open_hit {i} {} line {}", path.display(), hit.line));
        self.jump_line = Some(hit.line);
        // Which match on the same page it is (to go to it in PDF page view)
        let rank = self.grep.hits[..i]
            .iter()
            .filter(|h| h.file == hit.file && h.page == hit.page)
            .count();
        self.pdf_jump = Some((hit.page, rank));
        if epub_view::is_epub(&path) {
            // Open that chapter and find which match within the chapter it is
            self.epub_jump = Some((hit.page, None));
            self.html.find_after_load(&self.grep.query, rank);
        } else if html::is_html(&path) {
            let nth = self.grep.hits[..i]
                .iter()
                .filter(|h| h.file == hit.file)
                .count();
            self.html.find_after_load(&self.grep.query, nth);
        }
        self.hit_selected_at = Some(std::time::Instant::now());
        if self.search != self.grep.query {
            self.search = self.grep.query.clone();
            self.rematch();
        }
        self.open_file(path);
    }

    // ---- Position ----

    fn top_item(&self) -> usize {
        let tops = &self.layout.tops;
        tops.partition_point(|&t| t <= self.view_top + 1.0)
            .saturating_sub(1)
            .min(self.view.items.len().saturating_sub(1))
    }

    fn jump_page(&mut self, forward: bool) {
        if self.epub_active() {
            self.epub_step(forward);
            return;
        }
        if self.pdf_active() {
            self.pdf_jump_page(forward);
            return;
        }
        let pages = &self.view.page_items;
        if pages.len() < 2 {
            return;
        }
        let cur = self.view.page_of(self.top_item());
        let target = if forward {
            (cur + 1).min(pages.len() - 1)
        } else {
            // If partway down a page, to the top of that page
            let at_start = pages[cur] == self.top_item();
            if at_start { cur.saturating_sub(1) } else { cur }
        };
        self.scroll_to_item = Some(pages[target]);
    }

    // ---- Key handling ----

    fn handle_keys(&mut self, ctx: &egui::Context) {
        let typing = ctx.egui_wants_keyboard_input();
        let (mut pressed, ctrl, alt, shift) = ctx.input(|i| {
            let keys: Vec<Key> = i
                .events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Key {
                        key, pressed: true, ..
                    } => Some(*key),
                    _ => None,
                })
                .collect();
            (
                keys,
                i.modifiers.command,
                i.modifiers.alt,
                i.modifiers.shift,
            )
        });
        pressed.append(&mut self.held_tabs);
        for key in pressed {
            // Keys that work regardless of input fields
            match key {
                Key::F if ctrl && shift => {
                    self.focus_grep = true;
                    continue;
                }
                Key::F if ctrl => {
                    self.focus_search = true;
                    continue;
                }
                Key::F3 => {
                    self.step_match(!shift);
                    continue;
                }
                Key::F5 => {
                    self.reload();
                    continue;
                }
                Key::Q if ctrl => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    continue;
                }
                _ => {}
            }
            // The help key follows the config file (help in [keys]). In input fields, character keys type characters
            if (!typing || key.symbol_or_name().chars().count() > 1)
                && config_action(key, ctrl, alt, shift) == Some(crate::app::Key::Help)
            {
                self.show_help = true;
                continue;
            }
            if self.bookmark_key(key, ctrl, alt, typing) || self.recent_key(key, typing) {
                continue;
            }
            if typing {
                continue;
            }
            // Other actions also follow the config file ([keys]), as in the terminal version.
            // Esc is used for "cancel / close" in the GUI, so it does not quit even if it is in quit
            if key != Key::Escape
                && let Some(action) = config_action(key, ctrl, alt, shift)
                && self.run_action(ctx, action)
            {
                continue;
            }
            // GUI-only actions (fixed, cannot be changed)
            let page = self.page_height();
            match key {
                Key::Space if shift && self.pdf_whole_spread() => self.pdf_jump_page(false),
                Key::Space if shift => self.scroll_body(-page),
                Key::W => self.wrap = !self.wrap,
                Key::P => self.page_mode = !self.page_mode,
                Key::D if !ctrl && self.pdf_active() => self.pdf_toggle_spread(),
                Key::X if !ctrl && self.pdf_active() => self.pdf_swap_sides(),
                Key::C if !ctrl && self.pdf_active() => self.pdf_toggle_cover(),
                // Ctrl with these keys is egui's zoom of the whole window
                Key::Plus | Key::Equals if !ctrl => self.zoom_step(true),
                Key::Minus if !ctrl => self.zoom_step(false),
                Key::Num0 if !ctrl => self.zoom_reset(),
                Key::OpenCurlyBracket => self.brightness_step(false),
                Key::CloseCurlyBracket => self.brightness_step(true),
                // In documents without images, r / R also reload (Ctrl+R always does)
                Key::R => self.reload(),
                Key::Escape => {
                    if self.tab == LeftTab::Grep {
                        self.tab = LeftTab::Files;
                    } else {
                        self.search.clear();
                        self.rematch();
                    }
                }
                _ => {}
            }
        }
    }

    /// Perform an action named in the config file. false when it means nothing in the GUI (treated as another key).
    fn run_action(&mut self, ctx: &egui::Context, action: crate::app::Key) -> bool {
        use crate::app::Key as A;
        let page = self.page_height();
        let line = self.line_height.max(8.0);
        match action {
            A::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            A::Help => self.show_help = true,
            A::Up | A::Down if self.pane == Pane::Body => {
                self.scroll_body(if action == A::Up { -line } else { line })
            }
            A::Up => self.move_cursor(-1),
            A::Down => self.move_cursor(1),
            A::PageUp | A::PageDown if self.pdf_whole_spread() => {
                self.pdf_jump_page(action == A::PageDown)
            }
            A::PageUp => self.scroll_body(-page),
            A::PageDown => self.scroll_body(page),
            A::Top => self.scroll_body(f32::NEG_INFINITY),
            A::Bottom => self.scroll_body(f32::INFINITY),
            A::Enter if self.pane == Pane::Body => {}
            A::Enter => self.enter(),
            A::Back => self.back(),
            A::SwitchFocus => {
                if self.show_left {
                    self.pane = match self.pane {
                        Pane::List => Pane::Body,
                        Pane::Body => Pane::List,
                    };
                }
            }
            A::ToggleLayout => {
                self.show_left = !self.show_left;
                self.pane = if self.show_left {
                    Pane::List
                } else {
                    Pane::Body
                };
            }
            A::SearchStart => self.focus_search = true,
            A::SearchNext => self.step_match(true),
            A::SearchPrev => self.step_match(false),
            A::Grep => self.focus_grep = true,
            A::NextPage => self.jump_page(true),
            A::PrevPage => self.jump_page(false),
            A::ScrollRight => self.scroll_to_x = Some(self.view_left + self.hscroll_step()),
            A::ScrollLeft => self.scroll_to_x = Some(self.view_left - self.hscroll_step()),
            // Do not rotate in documents without images (r reloads instead)
            A::RotateRight | A::RotateLeft if self.has_images() => {
                let turn = if action == A::RotateRight {
                    crate::images::Turn::Right
                } else {
                    crate::images::Turn::Left
                };
                self.image_rotation = crate::images::turned(self.image_rotation, turn);
            }
            A::RotateRight | A::RotateLeft => return false,
            // The GUI has no terminal image protocol
            A::CycleImageProtocol => return false,
            A::Recent => self.open_recent_list(),
            A::Bookmarks => self.open_bookmarks(),
            A::AddBookmark => self.add_bookmark(),
            A::GoBookmark(n) => self.go_bookmark_number(n),
        }
        true
    }

    /// + / -: zoom the PDF page, or make text and rendered pages larger or smaller.
    fn zoom_step(&mut self, larger: bool) {
        if self.pdf_active() {
            self.pdf_zoom_step(larger);
            return;
        }
        if let Some(z) = next_zoom(&TEXT_ZOOM_STEPS, self.zoom, larger) {
            self.set_zoom(z);
        }
    }

    /// 0: PDF pages fit the window; text and rendered pages go back to the normal size.
    fn zoom_reset(&mut self) {
        if self.pdf_active() {
            self.pdf_zoom = None;
        } else {
            self.set_zoom(1.0);
        }
    }

    fn set_zoom(&mut self, zoom: f32) {
        if zoom != self.zoom {
            if !self.html_active() && self.path.is_some() {
                self.zoom_anchor = Some(self.top_item());
            }
            self.zoom = zoom;
        }
    }

    /// { / }: make the whole window darker or brighter, for reading for a long time.
    fn brightness_step(&mut self, brighter: bool) {
        if let Some(b) = next_zoom(&BRIGHTNESS_STEPS, self.brightness, brighter) {
            self.brightness = b;
        }
    }

    /// Brightness buttons (right to left: brighter, level, darker).
    fn brightness_buttons(&mut self, ui: &mut Ui) {
        if ui
            .small_button("＋")
            .on_hover_text(pick("Brighter (})", "明るく (})"))
            .clicked()
        {
            self.brightness_step(true);
        }
        if ui
            .selectable_label(false, format!("☀ {:.0}%", self.brightness * 100.0))
            .on_hover_text(pick(
                "Brightness of the window. Click to go back to 100%",
                "ウィンドウの明るさ。押すと 100% に戻る",
            ))
            .clicked()
        {
            self.brightness = 1.0;
        }
        if ui
            .small_button("－")
            .on_hover_text(pick("Darker ({)", "暗く ({)"))
            .clicked()
        {
            self.brightness_step(false);
        }
    }

    /// Zoom buttons for text and rendered pages (right to left: larger, size, smaller).
    fn zoom_buttons(&mut self, ui: &mut Ui) {
        if ui
            .small_button("＋")
            .on_hover_text(pick("Larger (+)", "大きく (+)"))
            .clicked()
        {
            self.zoom_step(true);
        }
        if ui
            .selectable_label(false, format!("{:.0}%", self.zoom * 100.0))
            .on_hover_text(pick("Back to the normal size (0)", "元の大きさに戻す (0)"))
            .clicked()
        {
            self.zoom_reset();
        }
        if ui
            .small_button("－")
            .on_hover_text(pick("Smaller (-)", "小さく (-)"))
            .clicked()
        {
            self.zoom_step(false);
        }
    }

    /// Height of one screen (moved with a little overlap).
    fn page_height(&self) -> f32 {
        (self.view_height * 0.9).max(40.0)
    }

    /// Move the body vertically by `dy`. ± infinity goes to the top / end.
    fn scroll_body(&mut self, dy: f32) {
        if self.html_active() {
            let how = if dy == f32::NEG_INFINITY {
                html::Scroll::Top
            } else if dy == f32::INFINITY {
                html::Scroll::Bottom
            } else if dy.abs() >= self.page_height() {
                if dy < 0.0 {
                    html::Scroll::PageUp
                } else {
                    html::Scroll::PageDown
                }
            } else {
                html::Scroll::By(dy)
            };
            self.html.scroll(how);
            return;
        }
        self.scroll_to_y = Some(if dy == f32::NEG_INFINITY {
            0.0
        } else if dy == f32::INFINITY {
            f32::MAX
        } else {
            self.scroll_to_y.unwrap_or(self.view_top) + dy
        });
    }

    /// Enter in the list: enter a folder, or open a file and move to the body (as in the terminal version).
    fn enter(&mut self) {
        match self.tab {
            LeftTab::Files => {
                let Some(i) = self.selected else {
                    return;
                };
                let is_dir = self.entries.get(i).is_some_and(|e| e.is_dir);
                self.activate(i);
                if !is_dir {
                    self.pane = Pane::Body;
                }
            }
            LeftTab::Grep => self.pane = Pane::Body,
            LeftTab::Bookmarks => {
                self.bookmark_key(Key::Enter, false, false, false);
            }
            LeftTab::Recent => {
                self.recent_key(Key::Enter, false);
            }
        }
    }

    /// Back: from the body to the list, from search results, bookmarks or recent files to the file list, from the file list to the parent folder.
    fn back(&mut self) {
        if self.pane == Pane::Body && self.show_left {
            self.pane = Pane::List;
        } else if self.tab != LeftTab::Files {
            self.tab = LeftTab::Files;
        } else if let Some(parent) = self.dir.parent() {
            let parent = parent.to_path_buf();
            self.change_dir(parent);
        }
    }

    fn move_cursor(&mut self, delta: isize) {
        match self.tab {
            LeftTab::Files => {
                if self.entries.is_empty() {
                    return;
                }
                let cur = self.selected.map_or(-1, |s| s as isize);
                let next = (cur + delta).clamp(0, self.entries.len() as isize - 1) as usize;
                if Some(next) != self.selected {
                    self.select(next);
                }
            }
            LeftTab::Bookmarks => {
                let key = if delta < 0 {
                    Key::ArrowUp
                } else {
                    Key::ArrowDown
                };
                self.bookmark_key(key, false, false, false);
            }
            LeftTab::Recent => {
                self.recent_tab.list.step(delta);
                self.recent_tab.scroll = true;
            }
            LeftTab::Grep => {
                if self.grep.hits.is_empty() {
                    return;
                }
                let next = (self.grep.selected as isize + delta)
                    .clamp(0, self.grep.hits.len() as isize - 1)
                    as usize;
                self.open_hit(next);
                self.scroll_files = true;
            }
        }
    }

    // ---- Drawing ----

    fn top_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui
                .button("⬆")
                .on_hover_text(pick(
                    "Parent directory (Backspace)",
                    "上のディレクトリ (Backspace)",
                ))
                .clicked()
                && let Some(parent) = self.dir.parent()
            {
                let parent = parent.to_path_buf();
                self.change_dir(parent);
            }
            ui.label(
                RichText::new(crate::width::sanitize(&self.dir.display().to_string(), 1)).strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if self.pdf_active() {
                    if ui
                        .small_button("＋")
                        .on_hover_text(pick("Zoom in (+)", "拡大 (+)"))
                        .clicked()
                    {
                        self.pdf_zoom_step(true);
                    }
                    let (fit, hint) = if self.pdf_pages.two_pages {
                        (
                            pick("Fit", "全体"),
                            pick(
                                "Fit both pages in the window (0)",
                                "見開きの全体をウィンドウに収める (0)",
                            ),
                        )
                    } else {
                        (
                            pick("Fit width", "幅に合わせる"),
                            pick(
                                "Fit the page width to the window (0)",
                                "ページの幅をウィンドウに合わせる (0)",
                            ),
                        )
                    };
                    if ui
                        .selectable_label(self.pdf_zoom.is_none(), fit)
                        .on_hover_text(hint)
                        .clicked()
                    {
                        self.pdf_zoom = None;
                    }
                    if ui
                        .small_button("－")
                        .on_hover_text(pick("Zoom out (-)", "縮小 (-)"))
                        .clicked()
                    {
                        self.pdf_zoom_step(false);
                    }
                    self.pdf_spread_buttons(ui);
                } else {
                    if self.path.is_some() {
                        self.zoom_buttons(ui);
                    }
                    if !self.html_active() {
                        ui.toggle_value(&mut self.wrap, pick("Wrap", "折り返し"))
                            .on_hover_text(pick("Wrap long lines (W)", "長い行を折り返す (W)"));
                    }
                }
                if self.html_available() {
                    ui.toggle_value(&mut self.page_mode, pick("Rendered", "見た目で表示"))
                        .on_hover_text(pick(
                            "Show HTML as a browser does / show only the text (P)",
                            "HTML をブラウザのように表示する / 文字だけを表示する (P)",
                        ));
                }
                if self.format == Some(Format::Pdf) && matches!(self.pdfium, Some(Ok(()))) {
                    ui.toggle_value(&mut self.page_mode, pick("Page view", "ページ表示"))
                        .on_hover_text(pick(
                            "Show PDF pages as pages / show only the text (P)",
                            "PDF をページのまま表示する / 文字だけを表示する (P)",
                        ));
                }
                ui.separator();
                self.brightness_buttons(ui);
                ui.separator();
                let help_keys = crate::config::get()
                    .keys
                    .labels(crate::app::Key::Help)
                    .join(" / ");
                if ui
                    .button("?")
                    .on_hover_text(tr!(
                        "List of keys ({help_keys})",
                        "キー操作の一覧 ({help_keys})"
                    ))
                    .clicked()
                {
                    self.show_help = true;
                }
                if ui
                    .button("⟳")
                    .on_hover_text(pick("Reload (F5)", "読み直す (F5)"))
                    .clicked()
                {
                    self.reload();
                }
                ui.separator();
                // Cross-file search
                if ui.button(pick("Search all", "横断検索")).clicked() {
                    self.start_grep();
                }
                let grep_box = ui.add(
                    egui::TextEdit::singleline(&mut self.grep_query)
                        .id_salt("grep-query")
                        .hint_text(pick(
                            "Search in the folder (Ctrl+Shift+F)",
                            "フォルダ内を検索 (Ctrl+Shift+F)",
                        ))
                        .desired_width(200.0),
                );
                if std::mem::take(&mut self.focus_grep) {
                    grep_box.request_focus();
                }
                if grep_box.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    self.start_grep();
                }
                ui.separator();
                // In-page search
                if ui
                    .small_button("▼")
                    .on_hover_text(pick("Next (F3 / n)", "次 (F3 / n)"))
                    .clicked()
                {
                    self.step_match(true);
                }
                if ui
                    .small_button("▲")
                    .on_hover_text(pick("Previous (Shift+F3 / N)", "前 (Shift+F3 / N)"))
                    .clicked()
                {
                    self.step_match(false);
                }
                if !self.searched.is_empty() {
                    let (current, total) = match self.pdf.as_ref().filter(|_| self.pdf_active()) {
                        Some(p) if p.hits_query == self.searched => (p.current_hit, p.hits.len()),
                        Some(_) => (None, 0),
                        None => (self.current_match, self.matches.len()),
                    };
                    let label = match current {
                        Some(i) => format!("{}/{total}", i + 1),
                        None => tr!("{total} matches", "{total}件"),
                    };
                    ui.label(label);
                }
                let search_box = ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .id_salt("search-query")
                        .hint_text(pick(
                            "Search in the document (Ctrl+F)",
                            "文書内を検索 (Ctrl+F)",
                        ))
                        .desired_width(200.0),
                );
                if std::mem::take(&mut self.focus_search) {
                    search_box.request_focus();
                }
                // Small documents are searched again on every keystroke
                if search_box.changed() && self.view.items.len() < 200_000 {
                    self.rematch();
                }
                if search_box.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    let back = ui.input(|i| i.modifiers.shift);
                    self.step_match(!back);
                    search_box.request_focus();
                }
            });
        });
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if let Some(path) = &self.path {
                let name = path
                    .file_name()
                    .map(|n| crate::width::sanitize(&n.to_string_lossy(), 1))
                    .unwrap_or_default();
                ui.label(RichText::new(name).strong());
            }
            if self.epub_active() {
                ui.label("EPUB");
                if let Some(e) = &self.epub
                    && let Some(book) = e.book()
                {
                    ui.label(tr!("Chapter {}/{}", "{}/{} 章", e.chapter + 1, book.chapters.len()));
                }
            } else if self.html_active() {
                ui.label("HTML");
            } else if let Some(name) = self.syntax.as_ref().and_then(Highlighter::name) {
                // When coloring, show the language name in place of "text"
                ui.label(name);
            } else if let Some(f) = self.format {
                ui.label(f.label());
            }
            if let Some(enc) = self.view.encoding {
                ui.label(enc);
            }
            if self.pdf_active() {
                let pages = self.pdf.as_ref().map_or(0, |p| p.page_count());
                let shown = self.pdf.as_ref().map(|p| p.pages_at(self.view_top));
                if let Some(shown) = shown.filter(|_| pages > 0) {
                    // Two pages side by side as "2-3"
                    let first = shown.start + 1;
                    let cur = if shown.len() > 1 {
                        format!("{first}-{}", shown.end)
                    } else {
                        first.to_string()
                    };
                    ui.label(tr!("Page {cur}/{pages}", "{cur}/{pages} ページ"));
                }
                let zoom = self.pdf_zoom.unwrap_or(self.pdf_fit_zoom);
                ui.label(format!("{:.0}%", zoom * 100.0));
            } else {
                if !self.epub_active() {
                    let pages = self.view.page_items.len();
                    if pages > 1 {
                        let cur = self.view.page_of(self.top_item()) + 1;
                        ui.label(tr!("Page {cur}/{pages}", "{cur}/{pages} ページ"));
                    }
                }
                if self.zoom != 1.0 && self.path.is_some() {
                    ui.label(format!("{:.0}%", self.zoom * 100.0));
                }
            }
            if self.format == Some(Format::Pdf)
                && let Some(Err(e)) = &self.pdfium
            {
                ui.weak(tr!("({e}; showing text only)", "（{e}。文字だけを表示しています）"))
                    .on_hover_text(pick("Put the pdfium library in the same folder as wviewer to show PDF pages as pages", "pdfium のライブラリを wviewer と同じフォルダに置くと、PDF をページのまま表示します"));
            }
            if let Some(Some(e)) = self.pdf.as_ref().map(|p| p.failed.as_ref()) {
                ui.weak(tr!("({e}; showing text only)", "（{e}。文字だけを表示しています）"));
            }
            match self.loading {
                Some(Some((done, total))) => {
                    ui.spinner();
                    ui.label(tr!("Loading {done}/{total}", "読み込み中 {done}/{total}"));
                }
                Some(None) => {
                    ui.spinner();
                    ui.label(pick("Loading…", "読み込み中…"));
                }
                None => {}
            }
            if self.wrap && self.text_lines() > MAX_WRAP_LINES {
                ui.label(pick("(not wrapped: too many lines)", "（行が多いので折り返していません）"));
            }
            if !self.message.is_empty() {
                // Cut with "…" if it does not fit; the whole text is then shown on hover
                let text = RichText::new(crate::width::sanitize(&self.message, 1))
                    .color(ui.visuals().warn_fg_color);
                ui.add(egui::Label::new(text).truncate());
            }
            // Same hints as the terminal status line (keys from the config file).
            // Left out when there is no room, so they are not drawn over the message
            let hints = tr!("{} W:wrap", "{} W:折り返し", crate::config::get().keys.help());
            let font = egui::TextStyle::Body.resolve(ui.style());
            let width = ui
                .painter()
                .layout_no_wrap(hints.clone(), font, Color32::WHITE)
                .size()
                .x;
            if width <= ui.available_width() {
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| ui.weak(hints));
            }
        });
    }

    fn text_lines(&self) -> usize {
        self.view
            .items
            .iter()
            .filter(|i| matches!(i.kind, Kind::Text(_)))
            .count()
    }

    fn left_panel(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            // Close together, so the four tabs fit on one line at the default width
            ui.spacing_mut().item_spacing.x = 3.0;
            ui.selectable_value(&mut self.tab, LeftTab::Files, pick("Files", "ファイル"));
            let label = if self.grep.query.is_empty() {
                pick("Results", "検索結果").to_owned()
            } else {
                tr!("Results ({})", "検索結果 ({})", self.grep.hits.len())
            };
            ui.add_enabled_ui(!self.grep.query.is_empty(), |ui| {
                ui.selectable_value(&mut self.tab, LeftTab::Grep, label);
            });
            if ui
                .selectable_label(
                    self.tab == LeftTab::Bookmarks,
                    pick("Bookmarks", "ブックマーク"),
                )
                .on_hover_text({
                    let keys = &crate::config::get().keys;
                    let k = |a| {
                        keys.label(a)
                            .unwrap_or_else(|| pick("(none)", "（なし）").to_owned())
                    };
                    tr!(
                        "Folder bookmarks ({} lists, {} adds, {} goes)",
                        "フォルダのブックマーク ({} で一覧、{} で追加、{} で移動)",
                        k(crate::app::Key::Bookmarks),
                        k(crate::app::Key::AddBookmark),
                        crate::help::go_bookmark_keys(keys)
                    )
                })
                .clicked()
                && self.tab != LeftTab::Bookmarks
            {
                self.open_bookmarks();
            }
            if ui
                .selectable_label(self.tab == LeftTab::Recent, pick("Recent", "最近"))
                .on_hover_text(tr!(
                    "Recently viewed files ({})",
                    "最近見たファイル ({})",
                    crate::config::get()
                        .keys
                        .label(crate::app::Key::Recent)
                        .unwrap_or_else(|| pick("(none)", "（なし）").to_owned())
                ))
                .clicked()
                && self.tab != LeftTab::Recent
            {
                self.open_recent_list();
            }
        });
        ui.separator();
        match self.tab {
            LeftTab::Files => self.file_list(ui),
            LeftTab::Grep => self.grep_list(ui),
            LeftTab::Bookmarks => self.bookmark_list(ui),
            LeftTab::Recent => self.recent_list(ui),
        }
    }

    fn file_list(&mut self, ui: &mut Ui) {
        let scroll = std::mem::take(&mut self.scroll_files);
        let mut clicked = None;
        let mut double = None;
        ScrollArea::vertical()
            .id_salt("files")
            .auto_shrink(false)
            .show(ui, |ui| {
                for (i, e) in self.entries.iter().enumerate() {
                    // Invisible and direction-changing characters become visible symbols, marked with a red !
                    let name = crate::width::sanitize(&e.name, 1);
                    let mark = if crate::sanitize::is_suspicious(&e.name) {
                        "! "
                    } else {
                        ""
                    };
                    let text = if e.is_dir {
                        RichText::new(format!("{mark}📁 {name}"))
                            .color(ui.visuals().hyperlink_color)
                    } else if mark.is_empty() {
                        RichText::new(format!("📄 {name}"))
                    } else {
                        RichText::new(format!("{mark}📄 {name}")).color(ui.visuals().warn_fg_color)
                    };
                    let selected = self.selected == Some(i);
                    let r = ui.add(
                        egui::Button::selectable(selected, text)
                            .truncate()
                            .min_size(vec2(ui.available_width(), 0.0)),
                    );
                    if r.clicked() {
                        clicked = Some(i);
                    }
                    if r.double_clicked() {
                        double = Some(i);
                    }
                    if selected && scroll {
                        r.scroll_to_me(None);
                    }
                }
            });
        if let Some(i) = double {
            self.activate(i);
        } else if let Some(i) = clicked {
            if self.entries[i].is_dir {
                self.selected = Some(i);
            } else {
                self.select(i);
            }
        }
    }

    fn grep_list(&mut self, ui: &mut Ui) {
        match self.grep.progress {
            Some((done, total)) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr!("Searching {done}/{total}", "検索中 {done}/{total}"));
                });
            }
            None => {
                let mut s = tr!(
                    "\"{}\" {} matches",
                    "「{}」 {}件",
                    self.grep.query,
                    self.grep.hits.len()
                );
                if self.grep.truncated {
                    s.push_str(pick(
                        " (stopped: too many)",
                        "（多すぎるので打ち切りました）",
                    ));
                }
                ui.label(s);
            }
        }
        let scroll = std::mem::take(&mut self.scroll_files);
        let mut clicked = None;
        ScrollArea::vertical()
            .id_salt("grep")
            .auto_shrink(false)
            .show(ui, |ui| {
                let mut last_file = None;
                for (i, hit) in self.grep.hits.iter().enumerate() {
                    if last_file != Some(hit.file) {
                        last_file = Some(hit.file);
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(crate::width::sanitize(
                                &self.grep.display_path(hit.file),
                                1,
                            ))
                            .strong()
                            .color(ui.visuals().hyperlink_color),
                        );
                    }
                    let selected = self.grep.selected == i;
                    let text = format!("{:>5}: {}", hit.line + 1, hit.text);
                    let r = ui.add(
                        egui::Button::selectable(selected, text)
                            .truncate()
                            .min_size(vec2(ui.available_width(), 0.0)),
                    );
                    if r.clicked() {
                        clicked = Some(i);
                    }
                    if selected && scroll {
                        r.scroll_to_me(None);
                    }
                }
            });
        if let Some(i) = clicked {
            self.open_hit(i);
        }
    }

    fn preview(&mut self, ui: &mut Ui) {
        if let Some(e) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, e);
            return;
        }
        if self.pdf_active() {
            self.pdf_preview(ui);
            return;
        }
        if self.epub_active() {
            self.epub_preview(ui);
            return;
        }
        if self.html_active() {
            // The WebView goes back to the earlier position itself
            self.resume = None;
            // The WebView is laid over this place (at the end of drawing)
            // The WebView is not cut off by egui, so keep it inside the area that is seen
            let rect = ui.available_rect_before_wrap().intersect(ui.clip_rect());
            ui.allocate_rect(rect, Sense::hover());
            self.html_rect = Some(rect);
            return;
        }
        if self.path.is_none() {
            ui.centered_and_justified(|ui| {
                ui.weak(pick("Choose a file from the list on the left (or drop a file here to open it)", "左の一覧からファイルを選んでください（ファイルをここへドロップしても開けます）"));
            });
            return;
        }
        if !self.view.formulas.is_empty() && !math::add_fonts(ui.ctx()) {
            // The fonts come with the next frame
            ui.ctx().request_repaint();
            return;
        }
        let style = Styles::new(ui, self.format == Some(Format::Text), self.zoom);
        let width = (ui.available_width() - style.scrollbar).max(100.0);
        let height = ui.available_height();
        self.line_height = style.row;
        self.compute_layout(ui, &style, width, height);
        self.apply_resume_text();
        // After the text size changed, keep the item that was at the top
        if let Some(item) = self.zoom_anchor.take()
            && let Some(&top) = self.layout.tops.get(item)
        {
            self.scroll_to_y = Some(top);
        }

        let mut area = ScrollArea::both()
            .id_salt(("preview", self.path.clone()))
            .auto_shrink(false);
        if let Some(item) = self.scroll_to_item.take()
            && let Some(&top) = self.layout.tops.get(item)
        {
            // Leave a little room above
            area = area.vertical_scroll_offset((top - height * 0.25).max(0.0));
        } else if let Some(y) = self.scroll_to_y.take() {
            let max = (self.layout.total - height).max(0.0);
            area = area.vertical_scroll_offset(y.clamp(0.0, max));
        }
        if let Some(x) = self.scroll_to_x.take() {
            area = area.horizontal_scroll_offset(x.max(0.0));
        }
        let wrap = self.wrap_active();
        if let Some(h) = &mut self.syntax {
            h.clear_waiting();
        }
        let out = area.show_viewport(ui, |ui, viewport| {
            // Even when wrapping, tables wider than the screen are viewed by scrolling sideways
            let content_w = if wrap {
                self.layout.table_width.max(width)
            } else {
                self.layout.content_width.max(width)
            };
            // Wrapped text wraps at the screen width
            let text_w = if wrap { width } else { content_w };
            ui.set_min_size(vec2(content_w, self.layout.total));
            let origin = ui.min_rect().min;
            let tops = std::mem::take(&mut self.layout.tops);
            let first = tops
                .partition_point(|&t| t <= viewport.min.y)
                .saturating_sub(1);
            let view = Arc::clone(&self.view);
            let first = first.min(view.items.len());
            for i in first..view.items.len() {
                let top = tops[i];
                if top > viewport.max.y {
                    break;
                }
                let bottom = tops[i + 1];
                let w = match view.items[i].kind {
                    Kind::Row { .. } => content_w,
                    _ => text_w,
                };
                let rect = Rect::from_min_max(origin + vec2(0.0, top), origin + vec2(w, bottom));
                self.paint_item(ui, &style, &view, i, rect);
            }
            self.layout.tops = tops;
        });
        // If parts not yet read in the background were drawn uncolored, draw again a little later
        if self.syntax.as_ref().is_some_and(Highlighter::waiting) {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        self.view_top = out.state.clamped_offset().y;
        self.view_height = out.inner_rect.height();
        self.view_left = out.state.clamped_offset().x;
        self.view_width = out.inner_rect.width();
    }

    /// Whether the current file is HTML that can be shown rendered.
    fn html_available(&self) -> bool {
        self.html.failed.is_none()
            && self
                .path
                .as_deref()
                .is_some_and(|p| html::is_html(p) || epub_view::is_epub(p))
    }

    /// Whether HTML is being shown rendered.
    fn html_active(&self) -> bool {
        self.page_mode && self.html_available()
    }

    /// Width moved by one horizontal scroll (a third of the visible width).
    fn hscroll_step(&self) -> f32 {
        (self.view_width / 3.0).max(40.0)
    }

    fn wrap_active(&self) -> bool {
        self.wrap && self.text_lines() <= MAX_WRAP_LINES
    }

    /// Measure the height of each item and fix its vertical position.
    fn compute_layout(&mut self, ui: &Ui, style: &Styles, width: f32, height: f32) {
        let wrap = self.wrap_active();
        let key = (
            if wrap || !self.view.formulas.is_empty() {
                width.to_bits()
            } else {
                0
            },
            wrap,
            self.generation,
            style.row.to_bits(),
            if self.has_images() {
                height.to_bits()
            } else {
                0
            },
            self.image_rotation,
        );
        if self.layout.key == Some(key) {
            return;
        }
        let view = Arc::clone(&self.view);
        let mut tops = Vec::with_capacity(view.items.len());
        let mut y = 0.0;
        let table_width = view
            .tables
            .iter()
            .map(|t| t.widths.iter().map(|&w| style.col_width(w)).sum::<f32>())
            .fold(0.0, f32::max);
        let content_width = table_width.max(view.max_width as f32 * style.char_width + 16.0);
        // Formulas too wide even when shrunk are scrolled sideways, like tables
        let mut formula_width = 0.0f32;
        let mut height_of = |size: Vec2| {
            formula_width = formula_width.max(size.x);
            size.y
        };
        for (i, item) in view.items.iter().enumerate() {
            tops.push(y);
            let math = view.math.get(&i);
            y += match &item.kind {
                Kind::Text(s) if let Some(placed) = math => {
                    let width = if wrap { width } else { f32::INFINITY };
                    height_of(math_size(ui, &view, s, placed, &style.body, width))
                }
                Kind::Math(s) => {
                    let placed = math.map_or(&[][..], Vec::as_slice);
                    height_of(math_size(ui, &view, s, placed, &style.body, width)) + style.row * 0.4
                }
                Kind::Heading(level, s) if let Some(placed) = math => {
                    let font = style.heading(*level);
                    height_of(math_size(ui, &view, s, placed, &font, width)) + style.row * 0.4
                }
                Kind::Text(s) if wrap && !s.is_empty() => {
                    let job = text_job(
                        s,
                        &style.body,
                        ui.visuals().text_color(),
                        width,
                        None,
                        (&[], false),
                    );
                    ui.fonts_mut(|f| f.layout_job(job)).size().y
                }
                Kind::Text(_) => style.row,
                Kind::Gap => style.row * 0.6,
                Kind::Heading(level, s) => {
                    let font = style.heading(*level);
                    let job = text_job(s, &font, Color32::WHITE, width, None, (&[], false));
                    ui.fonts_mut(|f| f.layout_job(job)).size().y + style.row * 0.4
                }
                Kind::PageTitle(_) => style.row * 1.8,
                Kind::Row { table, row } => {
                    let t = &view.tables[*table];
                    let height = style.cell_height() + style.row * (t.lines_of(*row) - 1) as f32;
                    // A row is as tall as its tallest formula
                    let columns = if t.math.is_empty() { 0 } else { t.widths.len() };
                    let cells = t.rows.row(*row);
                    (0..columns)
                        .filter_map(|c| {
                            let placed = t.math.get(&(*row, c))?;
                            let s = cells.get(c)?;
                            let (font, width) = (&style.body, f32::INFINITY);
                            Some(math_size(ui, &view, s, placed, font, width).y + 8.0)
                        })
                        .fold(height, f32::max)
                }
                Kind::Image(i) => {
                    let size = view
                        .pictures
                        .get(*i)
                        .and_then(|p| p.as_ref())
                        .map(|p| rotated_size(p.size, self.image_rotation));
                    match size {
                        Some(s) => {
                            picture_size(s, ui.ctx().pixels_per_point(), width, height * 0.95).y
                                + 8.0
                        }
                        None => style.row,
                    }
                }
            };
        }
        // Bottom of the last item
        tops.push(y);
        self.layout = Layout {
            key: Some(key),
            tops,
            total: y + style.row,
            content_width: content_width.max(formula_width),
            table_width: table_width.max(formula_width),
            pane_width: width,
        };
    }

    fn has_images(&self) -> bool {
        !self.view.pictures.is_empty()
    }

    fn paint_item(&mut self, ui: &mut Ui, style: &Styles, view: &View, i: usize, rect: Rect) {
        let item = &view.items[i];
        let matched = self.match_set.contains(&i);
        let current = self.current_match.map(|c| self.matches[c]) == Some(i);
        let visuals = ui.visuals().clone();
        let mark_bg = if current {
            Color32::from_rgb(255, 150, 50)
        } else {
            Color32::from_rgb(255, 230, 120)
        };
        let query =
            (matched && !self.searched.is_empty()).then_some((self.searched.as_str(), mark_bg));
        if current {
            ui.painter().rect_filled(
                Rect::from_min_size(rect.min, vec2(3.0, rect.height())),
                0.0,
                visuals.selection.bg_fill,
            );
        }
        if let Some(placed) = view.math.get(&i)
            && let Some(s) = view.text_of(item)
        {
            let marks: Vec<_> = query
                .map(|(q, _)| match_ranges(&s, q))
                .unwrap_or_default()
                .into_iter()
                .map(|(from, to)| from..to)
                .collect();
            let (font, color, width, pad) = match &item.kind {
                Kind::Heading(level, _) => (
                    style.heading(*level),
                    visuals.strong_text_color(),
                    rect.width(),
                    style.row * 0.2,
                ),
                Kind::Math(_) => (
                    style.body.clone(),
                    visuals.text_color(),
                    self.layout.pane_width,
                    style.row * 0.2,
                ),
                _ if self.wrap_active() => {
                    (style.body.clone(), visuals.text_color(), rect.width(), 0.0)
                }
                _ => (style.body.clone(), visuals.text_color(), f32::INFINITY, 0.0),
            };
            let line = math::Line {
                text: &s,
                placed,
                font: &font,
                color,
                width,
                marks: (&marks, mark_bg),
            };
            let galley = line.layout(ui, &view.formulas);
            let mut place = rect.shrink2(vec2(0.0, pad));
            if matches!(item.kind, Kind::Math(_)) {
                // Display math is centered in the visible width
                place.min.x += ((width - galley.size().x) / 2.0).max(0.0);
            }
            put_left(ui, place, Label::new(Arc::clone(&galley)).selectable(true));
            let painter = ui.painter();
            line.paint(
                painter,
                ui,
                &galley,
                place.min,
                &view.formulas,
                &mut self.outlines,
            );
            return;
        }
        match &item.kind {
            // Always has a formula, drawn above
            Kind::Math(_) => {}
            Kind::Text(s) => {
                let wrap = self.wrap_active();
                let get = |k: usize| match &view.items.get(k)?.kind {
                    Kind::Text(s) => Some(s.as_str()),
                    _ => None,
                };
                let colors = self
                    .syntax
                    .as_mut()
                    .and_then(|h| h.line(i, &get))
                    .unwrap_or_default();
                let job = text_job(
                    s,
                    &style.body,
                    visuals.text_color(),
                    if wrap { rect.width() } else { f32::INFINITY },
                    query,
                    (colors, visuals.dark_mode),
                );
                let label = Label::new(job).selectable(true).wrap_mode(if wrap {
                    TextWrapMode::Wrap
                } else {
                    TextWrapMode::Extend
                });
                put_left(ui, rect, label);
            }
            Kind::Heading(level, s) => {
                let job = text_job(
                    s,
                    &style.heading(*level),
                    visuals.strong_text_color(),
                    rect.width(),
                    query,
                    (&[], false),
                );
                let r = rect.shrink2(vec2(0.0, style.row * 0.2));
                put_left(
                    ui,
                    r,
                    Label::new(job)
                        .selectable(true)
                        .wrap_mode(TextWrapMode::Wrap),
                );
            }
            Kind::PageTitle(s) => {
                let y = rect.center().y;
                let painter = ui.painter();
                painter.hline(
                    rect.x_range(),
                    y,
                    egui::Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color),
                );
                let galley = painter.layout_no_wrap(
                    s.clone(),
                    FontId::proportional(style.row * 0.95),
                    visuals.strong_text_color(),
                );
                let bg = Rect::from_min_size(
                    pos2(rect.left() + 16.0, y - galley.size().y / 2.0),
                    galley.size(),
                )
                .expand2(vec2(8.0, 2.0));
                painter.rect_filled(bg, 4.0, if matched { mark_bg } else { visuals.panel_fill });
                painter.galley(bg.min + vec2(8.0, 2.0), galley, visuals.strong_text_color());
            }
            Kind::Gap => {}
            Kind::Row { table, row } => {
                self.paint_row(ui, style, view, *table, *row, rect, query.map(|q| q.1))
            }
            Kind::Image(index) => {
                let Some(Some(pic)) = view.pictures.get(*index) else {
                    put_left(
                        ui,
                        rect,
                        Label::new(RichText::new(crate::document::image_placeholder()).weak()),
                    );
                    return;
                };
                let tex = self.textures.entry(*index).or_insert_with(|| {
                    ui.ctx().load_texture(
                        format!("wviewer-image-{index}"),
                        egui::ColorImage::from_rgba_unmultiplied(pic.size, &pic.rgba),
                        TextureOptions::LINEAR,
                    )
                });
                let size = picture_size(
                    rotated_size(pic.size, self.image_rotation),
                    ui.ctx().pixels_per_point(),
                    rect.width(),
                    rect.height() - 8.0,
                );
                let r = Rect::from_min_size(rect.min + vec2(0.0, 4.0), size);
                // Pixels are not rebuilt; the texture coordinates are rotated when pasting
                let mut mesh = egui::Mesh::with_texture(tex.id());
                let corners = [
                    r.left_top(),
                    r.right_top(),
                    r.right_bottom(),
                    r.left_bottom(),
                ];
                let uvs = rotated_uvs(self.image_rotation);
                for (pos, uv) in corners.into_iter().zip(uvs) {
                    mesh.vertices.push(egui::epaint::Vertex {
                        pos,
                        uv,
                        color: Color32::WHITE,
                    });
                }
                mesh.add_triangle(0, 1, 2);
                mesh.add_triangle(0, 2, 3);
                ui.painter().add(egui::Shape::mesh(mesh));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_row(
        &mut self,
        ui: &mut Ui,
        style: &Styles,
        view: &View,
        table: usize,
        row: usize,
        rect: Rect,
        mark: Option<Color32>,
    ) {
        let t = &view.tables[table];
        let visuals = ui.visuals();
        let header = row == 0 && t.rows.len() > 1;
        let total: f32 = t.widths.iter().map(|&w| style.col_width(w)).sum();
        let row_rect = Rect::from_min_size(rect.min, vec2(total, rect.height()));
        let painter = ui.painter();
        let bg = if let Some(m) = mark {
            Some(m.gamma_multiply(0.6))
        } else if header {
            Some(visuals.widgets.inactive.weak_bg_fill)
        } else if row.is_multiple_of(2) {
            Some(visuals.faint_bg_color)
        } else {
            None
        };
        if let Some(bg) = bg {
            painter.rect_filled(row_rect, 0.0, bg);
        }
        let stroke = egui::Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color);
        let text_color = if mark.is_some() {
            Color32::BLACK
        } else if header {
            visuals.strong_text_color()
        } else {
            visuals.text_color()
        };
        let mut x = rect.left();
        let cells = t.rows.row(row);
        for (c, &w) in t.widths.iter().enumerate() {
            let cw = style.col_width(w);
            let cell = Rect::from_min_size(pos2(x, rect.top()), vec2(cw, rect.height()));
            let lines = t.cell_lines(row, c);
            let clip = cell.shrink2(vec2(4.0, 0.0));
            if let Some(placed) = t.math.get(&(row, c)) {
                let line = math::Line {
                    text: cells.get(c).unwrap_or(""),
                    placed,
                    font: &style.body,
                    color: text_color,
                    width: f32::INFINITY,
                    marks: (&[], Color32::TRANSPARENT),
                };
                let galley = line.layout(ui, &view.formulas);
                let y = cell.center().y - galley.size().y / 2.0;
                let pos = pos2(clip.left(), y);
                let painter = painter.with_clip_rect(clip.intersect(painter.clip_rect()));
                painter.galley(pos, Arc::clone(&galley), text_color);
                let outlines = &mut self.outlines;
                line.paint(&painter, ui, &galley, pos, &view.formulas, outlines);
                painter.vline(x, rect.y_range(), stroke);
                x += cw;
                continue;
            }
            if let [text] = lines.as_slice() {
                if !text.is_empty() {
                    let galley =
                        painter.layout_no_wrap((*text).to_owned(), style.body.clone(), text_color);
                    // Numbers aligned right
                    let numeric = !header && looks_numeric(text) && galley.size().x <= clip.width();
                    let x = if numeric {
                        clip.right() - galley.size().x
                    } else {
                        clip.left()
                    };
                    // Align to the top within a wrapped row
                    let y = if t.lines_of(row) > 1 {
                        rect.top() + (style.cell_height() - galley.size().y) / 2.0
                    } else {
                        cell.center().y - galley.size().y / 2.0
                    };
                    painter
                        .with_clip_rect(clip.intersect(painter.clip_rect()))
                        .galley(pos2(x, y), galley, text_color);
                }
            } else {
                // Cells wider than the column wrap and are laid out from the top
                let mut y = rect.top() + (style.cell_height() - style.row) / 2.0;
                for text in lines {
                    let galley =
                        painter.layout_no_wrap(text.to_owned(), style.body.clone(), text_color);
                    painter
                        .with_clip_rect(clip.intersect(painter.clip_rect()))
                        .galley(pos2(clip.left(), y), galley, text_color);
                    y += style.row;
                }
            }
            painter.vline(x, rect.y_range(), stroke);
            x += cw;
        }
        painter.vline(x, rect.y_range(), stroke);
        painter.hline(row_rect.x_range(), rect.bottom(), stroke);
        if row == 0 {
            painter.hline(row_rect.x_range(), rect.top(), stroke);
        }
        // Make the whole row copyable with a click, so cell text can be selected and copied
        let resp = ui.interact(
            row_rect,
            ui.scope_id().with(("row", table, row)),
            Sense::click(),
        );
        resp.clone().on_hover_text(pick(
            "Double-click to copy the row",
            "ダブルクリックで行をコピー",
        ));
        if resp.double_clicked() {
            ui.ctx().copy_text(cells.join("\t"));
        }
    }
}

impl eframe::App for Gui {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.remember_position();
        self.positions.save();
        self.note_recent();
        self.epub_cleanup();
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.html.take_keys(raw_input);
        // egui moves to input fields and buttons on Tab, so unless typing or a dialog is open,
        // take it first and use it to switch between the list and the body (switch_focus in [keys])
        let modal = self.show_help || self.confirm_url.is_some() || self.bm_name.is_some();
        if modal || ctx.egui_wants_keyboard_input() {
            return;
        }
        raw_input.events.retain(|e| match e {
            egui::Event::Key {
                key: Key::Tab,
                pressed,
                ..
            } => {
                if *pressed {
                    self.held_tabs.push(Key::Tab);
                }
                false
            }
            _ => true,
        });
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll();
        self.poll_pdf(&ctx);
        if let Some(wait) = self.note_recent() {
            ctx.request_repaint_after(wait);
        }
        self.prefetch_next_hit();
        if self.hit_selected_at.is_some() {
            ctx.request_repaint_after(Duration::from_millis(160));
        }
        if self.grep.searching() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        // Dropped files
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        if let Some(p) = dropped.into_iter().chain(self.html.take_dropped()).next() {
            self.tab = LeftTab::Files;
            self.open_path(&p);
        }
        // Link clicked in the HTML
        if let Some(url) = self.html.take_links().pop() {
            self.follow_link(&url);
        }
        if self.confirm_url.is_some() {
            self.confirm_external(&ctx);
        } else if self.show_help {
            self.help_window(&ctx);
        } else if self.bm_name.is_some() {
            self.bookmark_name_dialog(&ctx);
        } else {
            self.handle_keys(&ctx);
        }

        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(2.0);
            self.top_bar(ui);
            ui.add_space(2.0);
        });
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        let list_rect = self.show_left.then(|| {
            egui::Panel::left("left")
                .resizable(true)
                .default_size(310.0)
                .show(ui, |ui| self.left_panel(ui))
                .response
                .rect
        });
        self.html_rect = None;
        let body_rect = egui::CentralPanel::default()
            .show(ui, |ui| self.preview(ui))
            .response
            .rect;
        self.place_html(&ctx, frame);
        self.track_pane(&ctx, list_rect, body_rect);
        dim(&ctx, self.brightness);
    }
}

/// Darken the whole window (`brightness` below 1.0) with black laid over everything egui draws,
/// popups and the key help included. The HTML / EPUB page is a separate native view, darkened by the page itself
/// (`HtmlView::set_brightness`).
fn dim(ctx: &egui::Context, brightness: f32) {
    let alpha = dim_alpha(brightness);
    if alpha == 0 {
        return;
    }
    ctx.layer_painter(egui::LayerId::new(
        egui::Order::Debug,
        egui::Id::unique("wviewer-dim"),
    ))
    .rect_filled(
        ctx.content_rect(),
        0.0,
        egui::Color32::from_black_alpha(alpha),
    );
}

/// Opacity (0–255) of the black laid over the window for `brightness` (1.0: none).
fn dim_alpha(brightness: f32) -> u8 {
    ((1.0 - brightness.clamp(0.0, 1.0)) * 255.0).round() as u8
}

/// Thin frame around the side that keys act on. Above the panels, but below the key help, dialogs and popups
/// (`Order::Foreground`), so it is not drawn across them.
fn pane_frame(ctx: &egui::Context, rect: Rect) {
    let color = ctx.global_style().visuals.selection.bg_fill;
    ctx.layer_painter(egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::unique("pane-focus"),
    ))
    .rect_stroke(
        rect.shrink(1.0),
        0.0,
        egui::Stroke::new(2.0, color),
        egui::StrokeKind::Inside,
    );
}

impl Gui {
    /// Point key input at the side clicked, and show the side keys act on with a thin frame.
    fn track_pane(&mut self, ctx: &egui::Context, list: Option<Rect>, body: Rect) {
        if !self.show_left {
            self.pane = Pane::Body;
        }
        if let Some(pos) = ctx.input(|i| {
            i.pointer
                .any_pressed()
                .then(|| i.pointer.press_origin())
                .flatten()
        }) {
            if list.is_some_and(|r| r.contains(pos)) {
                self.pane = Pane::List;
            } else if body.contains(pos) {
                self.pane = Pane::Body;
            }
        }
        let Some(list) = list else {
            return;
        };
        let rect = match self.pane {
            Pane::List => list,
            Pane::Body => body,
        };
        pane_frame(ctx, rect);
    }

    /// Ask whether a web link in the page may be opened in the browser.
    ///
    /// The destination shown is the real URL, not the page's visible text, with control characters and the like made visible.
    /// Enter and Esc mean "do not open". It opens only on the "Open" button or Y.
    fn confirm_external(&mut self, ctx: &egui::Context) {
        let Some(url) = self.confirm_url.clone() else {
            return;
        };
        let (yes, no) = ctx.input(|i| {
            (
                i.key_pressed(Key::Y),
                i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter) || i.key_pressed(Key::N),
            )
        });
        let mut choice = if yes {
            Some(true)
        } else if no {
            Some(false)
        } else {
            None
        };
        let shown = crate::width::sanitize(&url, 1);
        let modal = egui::Modal::new(egui::Id::unique("confirm-external")).show(ctx, |ui| {
            ui.set_max_width(560.0);
            ui.heading(pick("Open in the browser?", "ブラウザで開きますか？"));
            ui.add_space(6.0);
            ui.label(pick(
                "This link in the page points to:",
                "このページの中のリンクは、次の場所を指しています。",
            ));
            ui.add(egui::Label::new(egui::RichText::new(&shown).monospace()).wrap());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let no = ui.button(pick("Do not open (N)", "開かない (N)"));
                if ui
                    .button(pick("Open in the browser (Y)", "ブラウザで開く (Y)"))
                    .clicked()
                {
                    choice = Some(true);
                }
                if no.clicked() {
                    choice = Some(false);
                }
            });
        });
        if modal.should_close() && choice.is_none() {
            choice = Some(false);
        }
        match choice {
            Some(true) => {
                self.confirm_url = None;
                self.message = match html::open_external(&url) {
                    Ok(()) => tr!(
                        "Opened in the browser: {shown}",
                        "ブラウザで開きました: {shown}"
                    ),
                    Err(e) => tr!(
                        "Cannot open {shown} in the browser: {e}",
                        "{shown} をブラウザで開けません: {e}"
                    ),
                };
            }
            Some(false) => {
                self.confirm_url = None;
                self.message = tr!("Not opened: {shown}", "開きませんでした: {shown}");
            }
            None => {}
        }
    }

    /// Key help. Closes on Esc, the help key, or a click outside.
    fn help_window(&mut self, ctx: &egui::Context) {
        let (ctrl, alt, shift) =
            ctx.input(|i| (i.modifiers.command, i.modifiers.alt, i.modifiers.shift));
        let pressed: Vec<Key> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Key {
                        key, pressed: true, ..
                    } => Some(*key),
                    _ => None,
                })
                .collect()
        });
        let mut close = pressed.iter().any(|&k| {
            k == Key::Escape || config_action(k, ctrl, alt, shift) == Some(crate::app::Key::Help)
        });
        let sections = crate::help::gui(&crate::config::get().keys);
        let modal = egui::Modal::new(egui::Id::unique("key-help")).show(ctx, |ui| {
            ui.set_max_width(640.0);
            ui.heading(pick("Keys", "キー操作"));
            ui.add_space(4.0);
            let max_h = (ctx.content_rect().height() - 140.0).max(120.0);
            egui::ScrollArea::vertical()
                .max_height(max_h)
                .show(ui, |ui| {
                    // One table, so the key column has the same width in every section
                    egui::Grid::new("key-help")
                        .num_columns(2)
                        .spacing([16.0, 2.0])
                        .show(ui, |ui| {
                            for (n, section) in sections.iter().enumerate() {
                                if n > 0 {
                                    // One blank line between sections (add_space cannot be used inside a Grid)
                                    ui.label("");
                                    ui.end_row();
                                }
                                ui.label(RichText::new(section.title).strong());
                                ui.end_row();
                                for e in &section.entries {
                                    ui.label(RichText::new(&e.keys).monospace());
                                    ui.label(e.text);
                                    ui.end_row();
                                }
                            }
                        });
                });
            ui.add_space(8.0);
            if ui.button(pick("Close", "閉じる")).clicked() {
                close = true;
            }
        });
        if close || modal.should_close() {
            self.show_help = false;
        }
    }

    /// Fit the WebView to the HTML area (hide it if not HTML).
    fn place_html(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let target = if self.epub_active() {
            self.epub_target()
        } else {
            self.path.clone()
        };
        match (self.html_rect, target) {
            // Popups such as lists (the EPUB contents) would be hidden under the WebView, so hide it while one is open
            (Some(_), Some(_))
                if egui::Popup::is_any_open(ctx)
                    || self.confirm_url.is_some()
                    || self.show_help
                    || self.bm_name.is_some() =>
            {
                self.html.conceal()
            }
            (Some(rect), Some(path)) => {
                self.html.set_zoom(self.zoom);
                self.html.set_brightness(self.brightness);
                self.html.show(frame, ctx, &path, rect);
                if let Some(e) = &self.html.failed {
                    self.message = e.clone();
                }
            }
            _ => self.html.hide(),
        }
        // When egui's side is pressed, take key input back from the WebView
        if ctx.input(|i| i.pointer.any_pressed()) {
            self.html.focus_parent();
        }
        self.html.end_frame();
    }
}

/// Sizes and fonts used for drawing.
struct Styles {
    body: FontId,
    row: f32,
    char_width: f32,
    scrollbar: f32,
}

impl Styles {
    fn new(ui: &Ui, mono: bool, zoom: f32) -> Self {
        let mut body = if mono {
            egui::TextStyle::Monospace.resolve(ui.style())
        } else {
            egui::TextStyle::Body.resolve(ui.style())
        };
        body.size *= zoom;
        let (row, char_width) = ui.fonts_mut(|f| {
            (
                f.row_height(&body),
                f.layout_no_wrap("0".into(), body.clone(), Color32::WHITE)
                    .size()
                    .x,
            )
        });
        Styles {
            body,
            row,
            char_width,
            scrollbar: ui.spacing().scroll.bar_width + ui.spacing().scroll.bar_outer_margin + 8.0,
        }
    }

    fn heading(&self, level: u8) -> FontId {
        let scale = match level {
            1 => 1.7,
            2 => 1.45,
            3 => 1.25,
            _ => 1.1,
        };
        FontId::proportional(self.body.size * scale)
    }

    fn col_width(&self, w: usize) -> f32 {
        w as f32 * self.char_width + 12.0
    }

    fn cell_height(&self) -> f32 {
        self.row + 8.0
    }
}

/// Size of a line with formulas.
fn math_size(
    ui: &Ui,
    view: &View,
    text: &str,
    placed: &[math::Placed],
    font: &FontId,
    width: f32,
) -> Vec2 {
    let line = math::Line {
        text,
        placed,
        font,
        color: ui.visuals().text_color(),
        width,
        marks: (&[], Color32::TRANSPARENT),
    };
    line.layout(ui, &view.formulas).size()
}

/// Place at the top left of `rect` (`Ui::put` centers).
fn put_left(ui: &mut Ui, rect: Rect, widget: impl egui::Widget) {
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(Align::Min)),
        |ui| ui.add(widget),
    );
}

/// Text layout for one line. If `mark` is given, that term gets a background color.
/// `colors` holds the source code color ranges (empty when not coloring) and whether the theme is dark.
fn text_job(
    s: &str,
    font: &FontId,
    color: Color32,
    width: f32,
    mark: Option<(&str, Color32)>,
    colors: (&[syntax::Span], bool),
) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let ranges = mark.map(|(q, _)| match_ranges(s, q)).unwrap_or_default();
    if ranges.is_empty() && colors.0.is_empty() {
        job.append(s, 0.0, TextFormat::simple(font.clone(), color));
        return job;
    }
    // Split the color ranges where they overlap search matches (the match color wins on matches)
    for (start, end, class, marked) in syntax::segments(s.len(), colors.0, &ranges) {
        let format = if marked {
            let mut f = TextFormat::simple(font.clone(), Color32::BLACK);
            f.background = mark.map(|m| m.1).unwrap_or_default();
            f
        } else {
            let c = class.map_or(color, |c| syntax_color(c, colors.1));
            TextFormat::simple(font.clone(), c)
        };
        job.append(&s[start..end], 0.0, format);
    }
    job
}

/// Source code colors in the GUI, different for dark and light themes.
fn syntax_color(class: syntax::Class, dark: bool) -> Color32 {
    use syntax::Class::*;
    let (d, l) = match class {
        Comment => ((128, 134, 145), (106, 115, 125)),
        String => ((152, 195, 121), (3, 47, 98)),
        Constant => ((209, 154, 102), (0, 92, 197)),
        Keyword => ((198, 120, 221), (215, 58, 73)),
        Type => ((229, 192, 123), (111, 66, 193)),
        Function => ((97, 175, 239), (111, 66, 193)),
        Tag => ((224, 108, 117), (34, 134, 58)),
        Inserted => ((152, 195, 121), (34, 134, 58)),
        Deleted => ((224, 108, 117), (179, 29, 40)),
    };
    let (r, g, b) = if dark { d } else { l };
    Color32::from_rgb(r, g, b)
}

/// Ranges (byte positions) where `q` appears, ignoring case.
fn match_ranges(s: &str, q: &str) -> Vec<(usize, usize)> {
    if q.is_empty() {
        return Vec::new();
    }
    let (hay, needle) = if q.is_ascii() {
        (s.to_ascii_lowercase(), q.to_ascii_lowercase())
    } else {
        let lower = s.to_lowercase();
        // If there are characters whose length changes when lower-cased, positions do not line up, so mark the whole line
        if lower.len() != s.len() {
            return vec![(0, s.len())];
        }
        (lower, q.to_lowercase())
    };
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(p) = hay[from..].find(&needle) {
        let start = from + p;
        let end = start + needle.len();
        if !s.is_char_boundary(start) || !s.is_char_boundary(end) {
            break;
        }
        out.push((start, end));
        from = end;
    }
    out
}

fn looks_numeric(s: &str) -> bool {
    let t = s
        .trim()
        .trim_start_matches(['-', '+', '¥', '$'])
        .trim_end_matches('%');
    !t.is_empty()
        && t.chars()
            .all(|c| c.is_ascii_digit() || c == '.' || c == ',')
}

/// Display size of an image: never larger than the original, fitted within `max_w` x `max_h`.
/// Width and height after turning 90° x `quarters` clockwise.
fn rotated_size(px: [usize; 2], quarters: u8) -> [usize; 2] {
    if quarters % 2 == 1 {
        [px[1], px[0]]
    } else {
        px
    }
}

/// Texture coordinates that land at the screen's top left, top right, bottom right and bottom left when pasted turned 90° x `quarters` clockwise.
fn rotated_uvs(quarters: u8) -> [Pos2; 4] {
    let corners = [
        pos2(0.0, 0.0),
        pos2(1.0, 0.0),
        pos2(1.0, 1.0),
        pos2(0.0, 1.0),
    ];
    // Turned clockwise, the original bottom left comes to the screen's top left
    let shift = usize::from(4 - quarters % 4);
    std::array::from_fn(|i| corners[(i + shift) % 4])
}

/// Action bound to the pressed key in the config file ([keys]).
/// Keys that go to wviewer even while a rendered page has key input: the help key, zoom (+ - 0)
/// and brightness ({ }).
#[cfg_attr(not(all(feature = "html", target_os = "linux")), allow(dead_code))]
pub(crate) fn viewer_key(key: Key, ctrl: bool, alt: bool, shift: bool) -> bool {
    config_action(key, ctrl, alt, shift) == Some(crate::app::Key::Help)
        || (!ctrl
            && !alt
            && matches!(
                key,
                Key::Plus
                    | Key::Equals
                    | Key::Minus
                    | Key::Num0
                    | Key::OpenCurlyBracket
                    | Key::CloseCurlyBracket
            ))
}

fn config_action(key: Key, ctrl: bool, alt: bool, shift: bool) -> Option<crate::app::Key> {
    lookup_action(&crate::config::get().keys, key, ctrl, alt, shift)
}

fn lookup_action(
    keys: &crate::config::KeyMap,
    key: Key,
    ctrl: bool,
    alt: bool,
    shift: bool,
) -> Option<crate::app::Key> {
    use ratatui::crossterm::event::KeyModifiers;
    // The key map drops Shift on character keys, so Shift+Space would be found as Space (page down).
    // It is a fixed key of the GUI (page up)
    if key == Key::Space && shift && !ctrl && !alt {
        return None;
    }
    let code = key_code(key, shift)?;
    let mut mods = KeyModifiers::NONE;
    mods.set(KeyModifiers::CONTROL, ctrl);
    mods.set(KeyModifiers::ALT, alt);
    mods.set(KeyModifiers::SHIFT, shift);
    keys.lookup(code, mods)
}

/// Translate an egui key into the config file notation (the terminal version's keys).
fn key_code(key: Key, shift: bool) -> Option<ratatui::crossterm::event::KeyCode> {
    use ratatui::crossterm::event::KeyCode as C;
    Some(match key {
        Key::ArrowUp => C::Up,
        Key::ArrowDown => C::Down,
        Key::ArrowLeft => C::Left,
        Key::ArrowRight => C::Right,
        Key::PageUp => C::PageUp,
        Key::PageDown => C::PageDown,
        Key::Home => C::Home,
        Key::End => C::End,
        Key::Enter => C::Enter,
        Key::Escape => C::Esc,
        Key::Backspace => C::Backspace,
        Key::Tab if shift => C::BackTab,
        Key::Tab => C::Tab,
        Key::Insert => C::Insert,
        Key::Delete => C::Delete,
        Key::Space => C::Char(' '),
        // egui has no < > keys, so translate Shift+, and Shift+. which are shared by US and JIS layouts
        Key::Comma if shift => C::Char('<'),
        Key::Period if shift => C::Char('>'),
        _ => {
            let name = key.symbol_or_name();
            if let Some(n) = name.strip_prefix('F')
                && let Ok(n) = n.parse::<u8>()
            {
                return Some(C::F(n));
            }
            let mut chars = name.chars();
            let c = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            // Character keys become upper case with Shift (so the terminal-style "R" works)
            C::Char(if shift {
                c.to_ascii_uppercase()
            } else {
                c.to_ascii_lowercase()
            })
        }
    })
}

/// Sizes that + / - step through for text and rendered pages.
const TEXT_ZOOM_STEPS: [f32; 12] = [
    0.5, 0.67, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0,
];

/// Brightness levels that { / } step through (1.0: normal).
const BRIGHTNESS_STEPS: [f32; 9] = [0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0];

/// The next step above or below `current` (None at the end).
fn next_zoom(steps: &[f32], current: f32, larger: bool) -> Option<f32> {
    if larger {
        steps.iter().copied().find(|&z| z > current * 1.01)
    } else {
        steps.iter().rev().copied().find(|&z| z < current * 0.99)
    }
}

fn picture_size(px: [usize; 2], ppp: f32, max_w: f32, max_h: f32) -> Vec2 {
    let natural = vec2(px[0] as f32 / ppp, px[1] as f32 / ppp);
    let scale = (max_w / natural.x)
        .min(max_h.max(50.0) / natural.y)
        .min(1.0);
    natural * scale
}

fn list_dir(dir: &Path) -> std::io::Result<Vec<Entry>> {
    let show_hidden = crate::config::get().show_hidden;
    let mut entries: Vec<Entry> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| {
            let path = e.path();
            Entry {
                name: e.file_name().to_string_lossy().into_owned(),
                is_dir: path.is_dir(),
                path,
            }
        })
        .filter(|e| show_hidden || !e.name.starts_with('.'))
        .collect();
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.cmp(&b.name)));
    if let Some(parent) = dir.parent() {
        entries.insert(
            0,
            Entry {
                name: "..".into(),
                path: parent.to_path_buf(),
                is_dir: true,
            },
        );
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Texts drawn by one pass of the status bar in a window `width` wide, with where they are.
    fn status_bar_texts(gui: &mut Gui, ctx: &egui::Context, width: f32) -> Vec<(String, Rect)> {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 100.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| gui.status_bar(ui));
        out.textures_delta.clear();
        out.shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some((
                    t.galley.rows.iter().map(|r| r.text()).collect(),
                    t.visual_bounding_rect(),
                )),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn config_warnings_are_shown_in_the_status_bar() {
        let dir = crate::tempdir::create("wviewer-test").unwrap();
        let file = dir.join("a.txt");
        std::fs::write(&file, "hello").unwrap();
        let warning = "Not using the config file: reason";
        for start in [&dir, &file] {
            let ctx = egui::Context::default();
            let mut gui = Gui::new(&ctx, start, warning.to_owned());
            let wide = status_bar_texts(&mut gui, &ctx, 3000.0);
            assert!(wide.iter().any(|(t, _)| t == warning), "{wide:?}");
            assert!(
                wide.iter().any(|(t, _)| t.contains("W:折り返し")),
                "{wide:?}"
            );
            // Without room, the key hints go and the message is not covered
            let narrow = status_bar_texts(&mut gui, &ctx, 400.0);
            assert!(
                narrow.iter().any(|(t, _)| t.starts_with("Not using")),
                "{narrow:?}"
            );
            assert!(
                !narrow.iter().any(|(t, _)| t.contains("W:折り返し")),
                "{narrow:?}"
            );
            assert!(narrow.iter().all(|(_, r)| r.right() <= 400.0), "{narrow:?}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn pane_frame_is_drawn_below_dialogs() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(200.0, 200.0));
        let mut shapes = Vec::new();
        // The second pass, because egui only measures a new dialog in the first
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                egui::Modal::new(egui::Id::unique("test-dialog")).show(ui.ctx(), |ui| {
                    ui.label("dialog");
                });
                pane_frame(ui.ctx(), rect);
            });
            out.textures_delta.clear();
            shapes = std::mem::take(&mut out.shapes);
        }
        // Shapes come in the order they are painted
        let frame = shapes.iter().position(
            |s| matches!(&s.shape, egui::Shape::Rect(r) if r.stroke.width == 2.0 && r.rect == rect.shrink(1.0)),
        );
        let dialog = shapes
            .iter()
            .position(|s| matches!(&s.shape, egui::Shape::Text(_)));
        assert!(frame.is_some() && dialog.is_some());
        assert!(frame < dialog, "{frame:?} {dialog:?}");
    }

    #[test]
    fn app_icon_decodes() {
        let icon = app_icon();
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }

    #[test]
    fn match_ranges_ignore_case() {
        assert_eq!(
            match_ranges("Foo foo FOO", "foo"),
            vec![(0, 3), (4, 7), (8, 11)]
        );
        assert_eq!(match_ranges("日本語の日本", "日本"), vec![(0, 6), (12, 18)]);
        assert!(match_ranges("abc", "").is_empty());
    }

    #[test]
    fn rotation_swaps_size_and_turns_texture_corners() {
        assert_eq!(rotated_size([40, 20], 0), [40, 20]);
        assert_eq!(rotated_size([40, 20], 1), [20, 40]);
        assert_eq!(rotated_size([40, 20], 2), [40, 20]);
        assert_eq!(rotated_uvs(0)[0], pos2(0.0, 0.0));
        // 90° clockwise: original bottom left at top left, original top left at top right
        assert_eq!(rotated_uvs(1)[0], pos2(0.0, 1.0));
        assert_eq!(rotated_uvs(1)[1], pos2(0.0, 0.0));
        // 90° counterclockwise: original top right at top left
        assert_eq!(rotated_uvs(3)[0], pos2(1.0, 0.0));
    }

    #[test]
    fn rotate_keys_follow_the_config() {
        use crate::app::Key as Action;
        let keys = crate::config::KeyMap::default();
        let at = |key, ctrl, shift| lookup_action(&keys, key, ctrl, false, shift);
        assert_eq!(at(Key::R, false, false), Some(Action::RotateRight));
        assert_eq!(at(Key::R, false, true), Some(Action::RotateLeft));
        // Ctrl+R stays reload
        assert_eq!(at(Key::R, true, false), None);
    }

    #[test]
    fn all_actions_follow_the_config() {
        use crate::app::Key as Action;
        let keys = crate::config::KeyMap::default();
        let at = |key, shift| lookup_action(&keys, key, false, false, shift);
        assert_eq!(at(Key::J, false), Some(Action::Down));
        assert_eq!(at(Key::ArrowUp, false), Some(Action::Up));
        assert_eq!(at(Key::Space, false), Some(Action::PageDown));
        // Shift+Space is not Space: handle_keys pages up with it
        assert_eq!(at(Key::Space, true), None);
        assert_eq!(at(Key::G, true), Some(Action::Bottom));
        assert_eq!(at(Key::Tab, false), Some(Action::SwitchFocus));
        assert_eq!(at(Key::V, false), Some(Action::ToggleLayout));
        assert_eq!(at(Key::Slash, false), Some(Action::SearchStart));
        assert_eq!(at(Key::N, true), Some(Action::SearchPrev));
        assert_eq!(at(Key::F, true), Some(Action::Grep));
        assert_eq!(at(Key::CloseBracket, false), Some(Action::NextPage));
        assert_eq!(at(Key::Comma, true), Some(Action::ScrollLeft));
        assert_eq!(at(Key::Escape, false), Some(Action::Quit));
        assert_eq!(at(Key::Num3, false), Some(Action::GoBookmark(3)));
        assert_eq!(at(Key::W, false), None);

        // Changing a binding changes it in the GUI too (b pages back as in less, and so on)
        let (config, warnings) = crate::config::parse(
            "[keys]\npage_up = [\"b\", \"PageUp\"]\nbookmarks = \"A-b\"\ndown = \"C-n\"\n",
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        let k = &config.keys;
        assert_eq!(
            lookup_action(k, Key::B, false, false, false),
            Some(Action::PageUp)
        );
        assert_eq!(
            lookup_action(k, Key::B, false, true, false),
            Some(Action::Bookmarks)
        );
        assert_eq!(
            lookup_action(k, Key::N, true, false, false),
            Some(Action::Down)
        );
        assert_eq!(lookup_action(k, Key::J, false, false, false), None);
    }

    #[test]
    fn help_keys_follow_the_config() {
        use crate::app::Key as Action;
        // ? arrives with Shift on many layouts
        assert_eq!(
            config_action(Key::Questionmark, false, false, true),
            Some(Action::Help)
        );
        assert_eq!(
            config_action(Key::F1, false, false, false),
            Some(Action::Help)
        );
        assert_eq!(config_action(Key::F1, true, false, false), None);
    }

    #[test]
    fn zoom_steps_stop_at_the_ends() {
        assert_eq!(next_zoom(&TEXT_ZOOM_STEPS, 1.0, true), Some(1.1));
        assert_eq!(next_zoom(&TEXT_ZOOM_STEPS, 1.0, false), Some(0.9));
        // From a size between steps (PDF fitted to the width) to the next one
        assert_eq!(next_zoom(&TEXT_ZOOM_STEPS, 1.3, true), Some(1.5));
        assert_eq!(next_zoom(&TEXT_ZOOM_STEPS, 3.0, true), None);
        assert_eq!(next_zoom(&TEXT_ZOOM_STEPS, 0.5, false), None);
    }

    #[test]
    fn brightness_steps_down_to_a_fifth_and_back_to_normal() {
        assert_eq!(next_zoom(&BRIGHTNESS_STEPS, 1.0, false), Some(0.9));
        assert_eq!(next_zoom(&BRIGHTNESS_STEPS, 1.0, true), None);
        assert_eq!(next_zoom(&BRIGHTNESS_STEPS, 0.2, false), None);
        // From a level set in the config file between steps
        assert_eq!(next_zoom(&BRIGHTNESS_STEPS, 0.75, true), Some(0.8));
        assert_eq!(dim_alpha(1.0), 0);
        assert_eq!(dim_alpha(0.8), 51);
        assert_eq!(dim_alpha(0.2), 204);
    }

    #[test]
    fn help_and_zoom_keys_reach_wviewer_from_a_page() {
        assert!(viewer_key(Key::OpenCurlyBracket, false, false, true));
        assert!(viewer_key(Key::CloseCurlyBracket, false, false, true));
        assert!(viewer_key(Key::Questionmark, false, false, true));
        assert!(viewer_key(Key::F1, false, false, false));
        assert!(viewer_key(Key::Plus, false, false, true));
        assert!(viewer_key(Key::Minus, false, false, false));
        // Ctrl+C (copy from the page) and other keys stay with the page
        assert!(!viewer_key(Key::C, true, false, false));
        assert!(!viewer_key(Key::J, false, false, false));
        assert!(!viewer_key(Key::Minus, true, false, false));
    }

    #[test]
    fn pictures_never_grow() {
        assert_eq!(
            picture_size([100, 50], 1.0, 1000.0, 1000.0),
            vec2(100.0, 50.0)
        );
        assert_eq!(
            picture_size([2000, 1000], 1.0, 500.0, 1000.0),
            vec2(500.0, 250.0)
        );
        assert_eq!(
            picture_size([200, 100], 2.0, 1000.0, 1000.0),
            vec2(100.0, 50.0)
        );
    }

    #[test]
    fn numbers_are_detected() {
        assert!(looks_numeric("1,234.5"));
        assert!(looks_numeric("-3%"));
        assert!(!looks_numeric("abc"));
        assert!(!looks_numeric(""));
    }
}
