//! GUI 版（`wviewer --gui`）。
//!
//! 読み込みと検索は TUI と同じものを使い、表示だけを egui で行う。
//! 大きなファイルでも軽く動くよう、文書は1行ずつの項目に分けて、見えている項目だけを描く。

mod bookmarks_view;
mod epub_view;
mod html;
mod pdf;
mod pdf_view;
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
use crate::loader::Format;
use crate::positions::{Position, Positions};
use crate::syntax::{self, Highlighter};
use view::{Kind, View};
use worker::{Update, Worker};

/// 折り返しを行う本文の行数の上限。これより多いと行の高さを測るのに時間がかかるので折り返さない。
const MAX_WRAP_LINES: usize = 20_000;
/// 読み終えた文書を取っておく数。
const CACHE_SIZE: usize = 12;

/// 環境変数 WVIEWER_TRACE があれば、時間の測定用に出来事を標準エラーに書く。
pub(crate) fn trace(what: impl FnOnce() -> String) {
    use std::sync::OnceLock;
    static START: OnceLock<Option<std::time::Instant>> = OnceLock::new();
    let start =
        START.get_or_init(|| std::env::var_os("WVIEWER_TRACE").map(|_| std::time::Instant::now()));
    if let Some(t) = start {
        eprintln!("[{:7.1}ms] {}", t.elapsed().as_secs_f64() * 1000.0, what());
    }
}

/// ウィンドウのアイコン（開いた本）。元の絵は assets/icon.svg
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

/// GUI を起動する。`start` はディレクトリかファイル。
pub fn run(start: PathBuf) -> Result<(), String> {
    // Linux の Wayland では HTML の WebView を埋め込めないので、XWayland（X11）で起動する。
    // X11 につなげなければ Wayland のまま起動し直す（HTML は文字で表示する）
    if html::prefer_x11() {
        match run_with(start.clone(), true) {
            Err(e) => trace(|| format!("X11 で起動できないので Wayland で起動します: {e}")),
            ok => return ok,
        }
    }
    run_with(start, false)
}

fn run_with(start: PathBuf, _x11: bool) -> Result<(), String> {
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("wviewer")
            .with_icon(app_icon())
            // Linux のデスクトップがアイコンを探す名前（Wayland の app_id、X11 の WM_CLASS）。
            // assets/wviewer.desktop と合わせる。Wayland ではウィンドウからアイコンを渡せないので、これが要る
            .with_app_id("wviewer")
            .with_inner_size([1200.0, 800.0])
            .with_drag_and_drop(true),
        // 日本語の字形を優先するため、システムフォントは下で locale を指定して読む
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
            Ok(Box::new(Gui::new(&cc.egui_ctx, &start)))
        }),
    )
    .map_err(|e| format!("GUI を起動できませんでした: {e}"))
}

struct Entry {
    name: String,
    path: PathBuf,
    is_dir: bool,
}

/// キー入力を受ける側（端末版の Focus と同じ考え方）。
#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum Pane {
    /// 左の一覧（ファイル、検索結果、ブックマーク）
    List,
    /// 右の本文
    Body,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum LeftTab {
    Files,
    Grep,
    Bookmarks,
}

/// 項目の縦位置。幅や文書が変わった時だけ計り直す。
#[derive(Default)]
struct Layout {
    /// 幅（折り返す時）・折り返し・文書・高さ（画像がある時）・文字の大きさ
    key: Option<(u32, bool, u64, u32, u32, u8)>,
    tops: Vec<f32>,
    total: f32,
    content_width: f32,
    /// いちばん広い表の幅。折り返す時もこの幅までは横へスクロールできる
    table_width: f32,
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
    /// ソースコードの色付け（テキストで、言語が分かる時だけ）
    syntax: Option<Highlighter>,
    /// 文書が差し替わるたびに増やす（項目の位置や画像を作り直す目印）
    generation: u64,
    /// 読み込み中なら Some（ページ単位なら進み具合つき）
    loading: Option<Option<(usize, usize)>>,
    error: Option<String>,
    cache: Vec<(PathBuf, Format, Arc<View>)>,
    textures: HashMap<usize, TextureHandle>,
    /// 表示中の文書の画像を、時計回りに 90° を何回回して見せるか（別のファイルを開くと 0 に戻す）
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
    /// 横断検索の結果から開いた時に移る行（TUI の表示での行番号）
    jump_line: Option<usize>,

    /// 次の描画で見せる項目
    scroll_to_item: Option<usize>,
    /// 次の描画で移る縦位置
    scroll_to_y: Option<f32>,
    /// 次の描画で移る横位置
    scroll_to_x: Option<f32>,
    /// いま見えている範囲の上端と高さ、左端と幅
    view_top: f32,
    view_left: f32,
    view_width: f32,
    view_height: f32,
    message: String,
    /// ブラウザで開いてよいか確かめている Web のリンク
    confirm_url: Option<String>,
    /// キー操作のヘルプを開いているか
    show_help: bool,
    /// ↑↓ などのキーが一覧と本文のどちらに効くか
    pane: Pane,
    /// 左の一覧を出しているか（[keys] の toggle_layout で切り替える）
    show_left: bool,
    /// 本文を1行動かす高さ（最後に描いた文書の行の高さ）
    line_height: f32,
    /// egui が入力欄の移動に使う前に取っておいた Tab のキー
    held_tabs: Vec<Key>,

    /// PDF をページの画像で描くスレッド
    renderer: pdf::Renderer,
    /// pdfium を読み込めたか（まだ分からなければ None）
    pdfium: Option<Result<(), String>>,
    pdf: Option<pdf_view::PdfState>,
    /// PDF をページの画像で見せるか（false なら文字だけ）
    page_mode: bool,
    /// PDF の拡大率（None なら幅に合わせる）
    pdf_zoom: Option<f32>,
    /// 幅に合わせた時の拡大率
    pdf_fit_zoom: f32,
    pdf_scroll_to_hit: bool,
    /// 取っておいた PDF（最後に見たものが末尾）
    pdf_cache: Vec<pdf_view::PdfState>,
    /// 横断検索の結果から開いた時に移るページと、そのページの何番目の一致か
    pdf_jump: Option<(usize, usize)>,
    /// いまの幅で描く時のページの幅（ピクセル、先読みに使う）
    pdf_render_width: u32,
    /// 横断検索の結果を選んだ時刻（先読みの待ち合わせ）
    hit_selected_at: Option<std::time::Instant>,

    /// HTML を見た目通りに表示する WebView
    html: html::HtmlView,
    /// ファイルごとに最後に読んだ位置
    positions: Positions,
    /// 開いたファイルで、まだ戻っていない前の位置
    resume: Option<Position>,
    /// 見た目で表示している EPUB
    epub: Option<epub_view::EpubState>,
    /// EPUB を展開した一時フォルダ（終わる時に消す）
    epub_dirs: Vec<PathBuf>,
    /// 横断検索の結果から開いた EPUB で移る章
    epub_jump: Option<(usize, Option<String>)>,
    /// EPUB を開いた時に戻る、章の中のスクロール位置
    epub_resume_y: Option<f32>,
    /// この描画で WebView を置く場所（HTML を見た目で表示していなければ None）
    html_rect: Option<Rect>,
    /// フォルダのブックマーク
    bookmarks: crate::bookmarks::Bookmarks,
    bm_tab: bookmarks_view::BookmarkTab,
    /// 入力中のブックマークの名前
    bm_name: Option<bookmarks_view::NameEdit>,
}

impl Gui {
    fn new(ctx: &egui::Context, start: &Path) -> Self {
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
            pdf_zoom: None,
            pdf_fit_zoom: 1.0,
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
        };
        gui.open_path(start);
        gui
    }

    /// ディレクトリなら中を一覧し、ファイルならそのディレクトリを一覧して開く。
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

    /// HTML の中のリンクの行き先を開く。手元のファイルは wviewer で、Web は OS のブラウザで開く。
    fn follow_link(&mut self, url: &str) {
        match html::parse_link(url) {
            Some(html::Link::File { path, fragment }) => {
                // EPUB の中の別の章へ
                if self.epub_follow(&path, fragment.clone()) {
                    return;
                }
                if !path.exists() {
                    self.message = format!("リンク先が見つかりません: {}", path.display());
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
            // 外へのリンクは、行き先を見せて確かめてから開く（既定は「開かない」）
            Some(html::Link::External(url)) => self.confirm_url = Some(url),
            None => self.message = format!("このリンクは開けません: {url}"),
        }
    }

    fn change_dir(&mut self, dir: PathBuf) {
        let dir = dir.canonicalize().unwrap_or(dir);
        match list_dir(&dir) {
            Ok(entries) => {
                // 親に戻った時は、出てきたディレクトリを選んでおく
                let came_from = self.dir.clone();
                self.dir = dir;
                self.entries = entries;
                self.selected = self.entries.iter().position(|e| e.path == came_from);
                self.scroll_files = true;
                self.message.clear();
            }
            Err(e) => self.message = format!("{} を開けません: {e}", dir.display()),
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
        self.stash_pdf(&path);
        if self.path.as_ref() != Some(&path) {
            self.image_rotation = 0;
        }
        self.path = Some(path.clone());
        self.error = None;
        // 横断検索の結果から開いた時は、その一致へ移る（前の位置には戻らない）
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
        // PDF なら、文字を読み終えるのを待たずにページを開いて描く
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

    /// 表示する文書を差し替える。`fresh` なら先頭（または飛び先）から見せる。
    fn set_view(&mut self, format: Format, view: Arc<View>, fresh: bool) {
        self.format = Some(format);
        self.view = view;
        self.start_syntax();
        self.generation += 1;
        self.textures.clear();
        // ページ表示の PDF は、文字を読み終えても位置を変えない
        if fresh && !self.pdf_active() {
            self.scroll_to_y = Some(0.0);
        }
        self.rematch();
        self.open_pdf_if_needed();
        self.apply_jump();
    }

    /// テキストで言語が分かれば、色を付け始める（設定で切れる）。項目がすべて本文の行の時だけ
    /// （項目の番号が行の番号になる）。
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

    /// 文字の表示で、前に読んでいた行が読めたら、そこへ移る。
    fn apply_resume_text(&mut self) {
        let Some(r) = self.resume else {
            return;
        };
        // ページ表示（PDF）や EPUB の章で覚えた位置なら、そのページの先頭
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

    /// いま開いているファイルの、読んでいる位置を覚える。
    fn remember_position(&mut self) {
        let Some(path) = self.path.clone() else {
            return;
        };
        // まだ前の位置に戻っていない（すぐ別のファイルに移った）なら、前の位置のまま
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
            // 文字の表示（TUI も）では、その章の先頭の行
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
            if p.tops.len() < 2 {
                return;
            }
            let page = p.page_at(self.view_top);
            let (top, bottom) = (p.tops[page], p.tops[page + 1]);
            let frac = ((self.view_top - top) / (bottom - top).max(1.0)).clamp(0.0, 1.0);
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
                // 章が変われば、章の中のスクロール位置は使えない
                html_y: old
                    .html_y
                    .filter(|_| page.map(|p| p.0) == old.page.map(|p| p.0)),
            }
        };
        self.positions.set(&path, pos);
        self.positions.save();
    }

    /// 横断検索の結果から開いた時、その行へ移る。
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

    // ---- ページ内検索 ----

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
                self.message = format!("「{}」は見つかりません", self.search);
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

    // ---- 横断検索 ----

    fn start_grep(&mut self) {
        let q = self.grep_query.trim().to_owned();
        if q.is_empty() {
            return;
        }
        self.grep.start(self.dir.clone(), q.clone());
        self.tab = LeftTab::Grep;
        self.show_left = true;
        self.pane = Pane::List;
        // 開いた先で一致箇所が目立つよう、ページ内検索にも同じ語を入れる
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
        // 同じページにある一致のうち何番目か（PDF のページ表示で、その一致へ移るため）
        let rank = self.grep.hits[..i]
            .iter()
            .filter(|h| h.file == hit.file && h.page == hit.page)
            .count();
        self.pdf_jump = Some((hit.page, rank));
        if epub_view::is_epub(&path) {
            // その章を開き、章の中で何番目の一致かを探す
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

    // ---- 位置 ----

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
            // ページの途中にいれば、そのページの先頭へ
            let at_start = pages[cur] == self.top_item();
            if at_start { cur.saturating_sub(1) } else { cur }
        };
        self.scroll_to_item = Some(pages[target]);
    }

    // ---- キー操作 ----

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
            // 入力欄に関係なく効くもの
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
            // ヘルプのキーは設定ファイル（[keys] の help）に従う。入力欄では文字のキーは打つ字になる
            if (!typing || key.symbol_or_name().chars().count() > 1)
                && config_action(key, ctrl, alt, shift) == Some(crate::app::Key::Help)
            {
                self.show_help = true;
                continue;
            }
            if self.bookmark_key(key, ctrl, alt, typing) {
                continue;
            }
            if typing {
                continue;
            }
            // ほかの操作も端末版と同じく設定ファイル（[keys]）に従う。
            // Esc は GUI では「やめる・閉じる」に使うので、quit に入っていても終了しない
            if key != Key::Escape
                && let Some(action) = config_action(key, ctrl, alt, shift)
                && self.run_action(ctx, action)
            {
                continue;
            }
            // GUI だけの操作（決まっていて変えられない）
            let page = self.page_height();
            match key {
                Key::Space if shift => self.scroll_body(-page),
                Key::W => self.wrap = !self.wrap,
                Key::P => self.page_mode = !self.page_mode,
                Key::Plus | Key::Equals if self.pdf_active() => self.pdf_zoom_step(true),
                Key::Minus if self.pdf_active() => self.pdf_zoom_step(false),
                Key::Num0 if self.pdf_active() => self.pdf_zoom = None,
                // 画像のない文書では r / R も読み直し（Ctrl+R はいつでも）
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

    /// 設定ファイルで名前の付いた操作を行う。GUI では意味のない時は false（ほかのキーとして扱う）。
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
            // 画像のない文書では回さない（r は読み直しになる）
            A::RotateRight | A::RotateLeft if self.has_images() => {
                let turn = if action == A::RotateRight {
                    crate::images::Turn::Right
                } else {
                    crate::images::Turn::Left
                };
                self.image_rotation = crate::images::turned(self.image_rotation, turn);
            }
            A::RotateRight | A::RotateLeft => return false,
            // 端末の画像の表示方式は GUI にはない
            A::CycleImageProtocol => return false,
            A::Bookmarks => self.open_bookmarks(),
            A::AddBookmark => self.add_bookmark(),
            A::GoBookmark(n) => self.go_bookmark_number(n),
        }
        true
    }

    /// 1画面ぶんの高さ（少し重ねて送る）。
    fn page_height(&self) -> f32 {
        (self.view_height * 0.9).max(40.0)
    }

    /// 本文を縦に `dy` だけ動かす。±無限大なら先頭 / 末尾へ。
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

    /// 一覧で Enter: フォルダなら入り、ファイルなら開いて本文へ移る（端末版と同じ）。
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
        }
    }

    /// 戻る: 本文からは一覧へ、検索結果やブックマークからはファイル一覧へ、ファイル一覧からは親フォルダへ。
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

    // ---- 描画 ----

    fn top_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui
                .button("⬆")
                .on_hover_text("上のディレクトリ (Backspace)")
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
                    if ui.small_button("＋").on_hover_text("拡大 (+)").clicked() {
                        self.pdf_zoom_step(true);
                    }
                    if ui
                        .selectable_label(self.pdf_zoom.is_none(), "幅に合わせる")
                        .on_hover_text("ページの幅をウィンドウに合わせる (0)")
                        .clicked()
                    {
                        self.pdf_zoom = None;
                    }
                    if ui.small_button("－").on_hover_text("縮小 (-)").clicked() {
                        self.pdf_zoom_step(false);
                    }
                } else if !self.html_active() {
                    ui.toggle_value(&mut self.wrap, "折り返し")
                        .on_hover_text("長い行を折り返す (W)");
                }
                if self.html_available() {
                    ui.toggle_value(&mut self.page_mode, "見た目で表示")
                        .on_hover_text("HTML をブラウザのように表示する / 文字だけを表示する (P)");
                }
                if self.format == Some(Format::Pdf) && matches!(self.pdfium, Some(Ok(()))) {
                    ui.toggle_value(&mut self.page_mode, "ページ表示")
                        .on_hover_text("PDF をページのまま表示する / 文字だけを表示する (P)");
                }
                let help_keys = crate::config::get()
                    .keys
                    .labels(crate::app::Key::Help)
                    .join(" / ");
                if ui
                    .button("?")
                    .on_hover_text(format!("キー操作の一覧 ({help_keys})"))
                    .clicked()
                {
                    self.show_help = true;
                }
                if ui.button("⟳").on_hover_text("読み直す (F5)").clicked() {
                    self.reload();
                }
                ui.separator();
                // 横断検索
                if ui.button("横断検索").clicked() {
                    self.start_grep();
                }
                let grep_box = ui.add(
                    egui::TextEdit::singleline(&mut self.grep_query)
                        .id_salt("grep-query")
                        .hint_text("フォルダ内を検索 (Ctrl+Shift+F)")
                        .desired_width(200.0),
                );
                if std::mem::take(&mut self.focus_grep) {
                    grep_box.request_focus();
                }
                if grep_box.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    self.start_grep();
                }
                ui.separator();
                // ページ内検索
                if ui.small_button("▼").on_hover_text("次 (F3 / n)").clicked() {
                    self.step_match(true);
                }
                if ui
                    .small_button("▲")
                    .on_hover_text("前 (Shift+F3 / N)")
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
                        None => format!("{total}件"),
                    };
                    ui.label(label);
                }
                let search_box = ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .id_salt("search-query")
                        .hint_text("文書内を検索 (Ctrl+F)")
                        .desired_width(200.0),
                );
                if std::mem::take(&mut self.focus_search) {
                    search_box.request_focus();
                }
                // 小さな文書は打つたびに探し直す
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
                    ui.label(format!("{}/{} 章", e.chapter + 1, book.chapters.len()));
                }
            } else if self.html_active() {
                ui.label("HTML");
            } else if let Some(name) = self.syntax.as_ref().and_then(Highlighter::name) {
                // 色付けしている時は、テキストの代わりに言語の名前を出す
                ui.label(name);
            } else if let Some(f) = self.format {
                ui.label(f.label());
            }
            if let Some(enc) = self.view.encoding {
                ui.label(enc);
            }
            if self.pdf_active() {
                let pages = self.pdf.as_ref().map_or(0, |p| p.page_count());
                if pages > 0 {
                    ui.label(format!("{}/{pages} ページ", self.pdf_top_page() + 1));
                }
                let zoom = self.pdf_zoom.unwrap_or(self.pdf_fit_zoom);
                ui.label(format!("{:.0}%", zoom * 100.0));
            } else if !self.epub_active() {
                let pages = self.view.page_items.len();
                if pages > 1 {
                    let cur = self.view.page_of(self.top_item()) + 1;
                    ui.label(format!("{cur}/{pages} ページ"));
                }
            }
            if self.format == Some(Format::Pdf)
                && let Some(Err(e)) = &self.pdfium
            {
                ui.weak(format!("（{e}。文字だけを表示しています）"))
                    .on_hover_text("pdfium のライブラリを wviewer と同じフォルダに置くと、PDF をページのまま表示します");
            }
            if let Some(Some(e)) = self.pdf.as_ref().map(|p| p.failed.as_ref()) {
                ui.weak(format!("（{e}。文字だけを表示しています）"));
            }
            match self.loading {
                Some(Some((done, total))) => {
                    ui.spinner();
                    ui.label(format!("読み込み中 {done}/{total}"));
                }
                Some(None) => {
                    ui.spinner();
                    ui.label("読み込み中…");
                }
                None => {}
            }
            if self.wrap && self.text_lines() > MAX_WRAP_LINES {
                ui.label("（行が多いので折り返していません）");
            }
            if !self.message.is_empty() {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    crate::width::sanitize(&self.message, 1),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                // 端末版のステータス行と同じ案内（設定ファイルのキー）
                ui.weak(format!("{} W:折り返し", crate::config::get().keys.help()));
            });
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
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.tab, LeftTab::Files, "ファイル");
            let label = if self.grep.query.is_empty() {
                "検索結果".to_owned()
            } else {
                format!("検索結果 ({})", self.grep.hits.len())
            };
            ui.add_enabled_ui(!self.grep.query.is_empty(), |ui| {
                ui.selectable_value(&mut self.tab, LeftTab::Grep, label);
            });
            if ui
                .selectable_label(self.tab == LeftTab::Bookmarks, "ブックマーク")
                .on_hover_text({
                    let keys = &crate::config::get().keys;
                    let k = |a| keys.label(a).unwrap_or_else(|| "（なし）".to_owned());
                    format!(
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
        });
        ui.separator();
        match self.tab {
            LeftTab::Files => self.file_list(ui),
            LeftTab::Grep => self.grep_list(ui),
            LeftTab::Bookmarks => self.bookmark_list(ui),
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
                    // 見えない文字や向きを変える文字は目に見える記号にし、赤い ! を付ける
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
                    ui.label(format!("検索中 {done}/{total}"));
                });
            }
            None => {
                let mut s = format!("「{}」 {}件", self.grep.query, self.grep.hits.len());
                if self.grep.truncated {
                    s.push_str("（多すぎるので打ち切りました）");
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
            // 前の位置へは WebView の側で戻る
            self.resume = None;
            // WebView はこの場所に重ねて置く（描画の終わりで）
            let rect = ui.available_rect_before_wrap();
            ui.allocate_rect(rect, Sense::hover());
            self.html_rect = Some(rect);
            return;
        }
        if self.path.is_none() {
            ui.centered_and_justified(|ui| {
                ui.weak("左の一覧からファイルを選んでください（ファイルをここへドロップしても開けます）");
            });
            return;
        }
        let style = Styles::new(ui, self.format == Some(Format::Text));
        let width = (ui.available_width() - style.scrollbar).max(100.0);
        let height = ui.available_height();
        self.line_height = style.row;
        self.compute_layout(ui, &style, width, height);
        self.apply_resume_text();

        let mut area = ScrollArea::both()
            .id_salt(("preview", self.path.clone()))
            .auto_shrink(false);
        if let Some(item) = self.scroll_to_item.take()
            && let Some(&top) = self.layout.tops.get(item)
        {
            // 少し上に余裕を持たせる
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
            // 折り返す時も、画面より広い表は横へスクロールして見る
            let content_w = if wrap {
                self.layout.table_width.max(width)
            } else {
                self.layout.content_width.max(width)
            };
            // 折り返す文は画面の幅で折り返す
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
        // 裏で読み終えていない所を色なしで描いたら、少し後で描き直す
        if self.syntax.as_ref().is_some_and(Highlighter::waiting) {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        self.view_top = out.state.clamped_offset().y;
        self.view_height = out.inner_rect.height();
        self.view_left = out.state.clamped_offset().x;
        self.view_width = out.inner_rect.width();
    }

    /// いまのファイルが HTML で、見た目で表示できるか。
    fn html_available(&self) -> bool {
        self.html.failed.is_none()
            && self
                .path
                .as_deref()
                .is_some_and(|p| html::is_html(p) || epub_view::is_epub(p))
    }

    /// HTML を見た目で表示しているか。
    fn html_active(&self) -> bool {
        self.page_mode && self.html_available()
    }

    /// 横スクロール1回で動かす幅（見えている幅の3分の1）。
    fn hscroll_step(&self) -> f32 {
        (self.view_width / 3.0).max(40.0)
    }

    fn wrap_active(&self) -> bool {
        self.wrap && self.text_lines() <= MAX_WRAP_LINES
    }

    /// 各項目の高さを計り、縦位置を決める。
    fn compute_layout(&mut self, ui: &Ui, style: &Styles, width: f32, height: f32) {
        let wrap = self.wrap_active();
        let key = (
            if wrap { width.to_bits() } else { 0 },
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
        for item in &view.items {
            tops.push(y);
            y += match &item.kind {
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
                    let lines = view.tables[*table].lines_of(*row);
                    style.cell_height() + style.row * (lines - 1) as f32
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
        // 最後の項目の下端
        tops.push(y);
        self.layout = Layout {
            key: Some(key),
            tops,
            total: y + style.row,
            content_width,
            table_width,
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
        match &item.kind {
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
                    put_left(ui, rect, Label::new(RichText::new("[画像]").weak()));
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
                // 画素は作り直さず、貼り付ける時のテクスチャ座標を回す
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
        &self,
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
            if let [text] = lines.as_slice() {
                if !text.is_empty() {
                    let galley =
                        painter.layout_no_wrap((*text).to_owned(), style.body.clone(), text_color);
                    // 数値は右寄せ
                    let numeric = !header && looks_numeric(text) && galley.size().x <= clip.width();
                    let x = if numeric {
                        clip.right() - galley.size().x
                    } else {
                        clip.left()
                    };
                    // 折り返す行の中では上にそろえる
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
                // 列幅を超えるセルは折り返して上から並べる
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
        // セルの文字を選んで写せるよう、行全体をクリックで写せるようにする
        let resp = ui.interact(
            row_rect,
            ui.scope_id().with(("row", table, row)),
            Sense::click(),
        );
        resp.clone().on_hover_text("ダブルクリックで行をコピー");
        if resp.double_clicked() {
            ui.ctx().copy_text(cells.join("\t"));
        }
    }
}

impl eframe::App for Gui {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.remember_position();
        self.positions.save();
        self.epub_cleanup();
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.html.take_keys(raw_input);
        // egui は Tab で入力欄やボタンへ移ってしまうので、入力中やダイアログを開いている時の
        // ほかは先に取っておき、一覧と本文の切り替え（[keys] の switch_focus）に使う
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
        self.prefetch_next_hit();
        if self.hit_selected_at.is_some() {
            ctx.request_repaint_after(Duration::from_millis(160));
        }
        if self.grep.searching() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        // ファイルのドロップ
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
        // HTML の中でクリックされたリンク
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
                .default_size(280.0)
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
    }
}

impl Gui {
    /// クリックした側にキー入力を向け、キーの効く側を細い枠で示す。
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
        let color = ctx.global_style().visuals.selection.bg_fill;
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("pane-focus"),
        ))
        .rect_stroke(
            rect.shrink(1.0),
            0.0,
            egui::Stroke::new(2.0, color),
            egui::StrokeKind::Inside,
        );
    }

    /// ページの中の Web のリンクを、ブラウザで開いてよいか確かめる。
    ///
    /// 行き先はページの見た目の文字ではなく本当の URL を、制御文字などを見える形にして出す。
    /// Enter と Esc は「開かない」。開くのは「開く」を押すか Y の時だけ。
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
            ui.heading("ブラウザで開きますか？");
            ui.add_space(6.0);
            ui.label("このページの中のリンクは、次の場所を指しています。");
            ui.add(egui::Label::new(egui::RichText::new(&shown).monospace()).wrap());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let no = ui.button("開かない (N)");
                if ui.button("ブラウザで開く (Y)").clicked() {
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
                    Ok(()) => format!("ブラウザで開きました: {shown}"),
                    Err(e) => format!("{shown} をブラウザで開けません: {e}"),
                };
            }
            Some(false) => {
                self.confirm_url = None;
                self.message = format!("開きませんでした: {shown}");
            }
            None => {}
        }
    }

    /// キー操作のヘルプ。Esc・ヘルプのキー・外側のクリックで閉じる。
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
            ui.heading("キー操作");
            ui.add_space(4.0);
            let max_h = (ctx.content_rect().height() - 140.0).max(120.0);
            egui::ScrollArea::vertical()
                .max_height(max_h)
                .show(ui, |ui| {
                    // 1つの表にして、どの節もキーの列の幅をそろえる
                    egui::Grid::new("key-help")
                        .num_columns(2)
                        .spacing([16.0, 2.0])
                        .show(ui, |ui| {
                            for (n, section) in sections.iter().enumerate() {
                                if n > 0 {
                                    // 節の間を1行あける（Grid の中では add_space が使えない）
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
            if ui.button("閉じる").clicked() {
                close = true;
            }
        });
        if close || modal.should_close() {
            self.show_help = false;
        }
    }

    /// WebView を HTML の表示場所に合わせる（HTML でなければ隠す）。
    fn place_html(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let target = if self.epub_active() {
            self.epub_target()
        } else {
            self.path.clone()
        };
        match (self.html_rect, target) {
            // 一覧などのポップアップ（EPUB の目次）は WebView の下になって見えないので、開いている間は隠す
            (Some(_), Some(_))
                if egui::Popup::is_any_open(ctx)
                    || self.confirm_url.is_some()
                    || self.show_help
                    || self.bm_name.is_some() =>
            {
                self.html.conceal()
            }
            (Some(rect), Some(path)) => {
                self.html.show(frame, ctx, &path, rect);
                if let Some(e) = &self.html.failed {
                    self.message = e.clone();
                }
            }
            _ => self.html.hide(),
        }
        // egui の側を押したら、キー入力を WebView から戻す
        if ctx.input(|i| i.pointer.any_pressed()) {
            self.html.focus_parent();
        }
        self.html.end_frame();
    }
}

/// 描画に使う大きさとフォント。
struct Styles {
    body: FontId,
    row: f32,
    char_width: f32,
    scrollbar: f32,
}

impl Styles {
    fn new(ui: &Ui, mono: bool) -> Self {
        let body = if mono {
            egui::TextStyle::Monospace.resolve(ui.style())
        } else {
            egui::TextStyle::Body.resolve(ui.style())
        };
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

/// `rect` の左上に寄せて置く（`Ui::put` は中央に寄せる）。
fn put_left(ui: &mut Ui, rect: Rect, widget: impl egui::Widget) {
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(Align::Min)),
        |ui| ui.add(widget),
    );
}

/// 1行分の文字の組み方。`mark` があれば、その語に背景色を付ける。
/// `colors` はソースコードの色の範囲（色付けしない時は空）と、暗いテーマか。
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
    // 色の範囲を、検索の一致と重ねて区切る（一致の所は一致の色が勝つ）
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

/// GUI でのソースコードの色。暗いテーマと明るいテーマで変える。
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

/// 大文字小文字を区別せずに `q` が現れる範囲（バイト位置）。
fn match_ranges(s: &str, q: &str) -> Vec<(usize, usize)> {
    if q.is_empty() {
        return Vec::new();
    }
    let (hay, needle) = if q.is_ascii() {
        (s.to_ascii_lowercase(), q.to_ascii_lowercase())
    } else {
        let lower = s.to_lowercase();
        // 小文字にすると長さが変わる文字があれば、位置が合わないので行全体に印を付ける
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

/// 画像の表示サイズ。元の大きさより大きくせず、`max_w` × `max_h` に収める。
/// 時計回りに 90° × `quarters` 回した時の縦横。
fn rotated_size(px: [usize; 2], quarters: u8) -> [usize; 2] {
    if quarters % 2 == 1 {
        [px[1], px[0]]
    } else {
        px
    }
}

/// 時計回りに 90° × `quarters` 回して貼る時、画面上の左上・右上・右下・左下に来るテクスチャ座標。
fn rotated_uvs(quarters: u8) -> [Pos2; 4] {
    let corners = [
        pos2(0.0, 0.0),
        pos2(1.0, 0.0),
        pos2(1.0, 1.0),
        pos2(0.0, 1.0),
    ];
    // 時計回りに回すと、画面の左上には元の左下が来る
    let shift = usize::from(4 - quarters % 4);
    std::array::from_fn(|i| corners[(i + shift) % 4])
}

/// 押されたキーに設定ファイル（[keys]）で割り当てた操作。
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
    let code = key_code(key, shift)?;
    let mut mods = KeyModifiers::NONE;
    mods.set(KeyModifiers::CONTROL, ctrl);
    mods.set(KeyModifiers::ALT, alt);
    mods.set(KeyModifiers::SHIFT, shift);
    keys.lookup(code, mods)
}

/// egui のキーを、設定ファイルの書き方（端末版のキー）に読み替える。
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
        // egui には < > のキーがないので、US 配列・JIS 配列で共通の Shift+, と Shift+. を読み替える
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
            // 文字キーは Shift で大文字にする（端末版の "R" と同じ書き方で効くように）
            C::Char(if shift {
                c.to_ascii_uppercase()
            } else {
                c.to_ascii_lowercase()
            })
        }
    })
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
        // 時計回り 90°: 左上に元の左下、右上に元の左上
        assert_eq!(rotated_uvs(1)[0], pos2(0.0, 1.0));
        assert_eq!(rotated_uvs(1)[1], pos2(0.0, 0.0));
        // 反時計回り 90°: 左上に元の右上
        assert_eq!(rotated_uvs(3)[0], pos2(1.0, 0.0));
    }

    #[test]
    fn rotate_keys_follow_the_config() {
        use crate::app::Key as Action;
        let keys = crate::config::KeyMap::default();
        let at = |key, ctrl, shift| lookup_action(&keys, key, ctrl, false, shift);
        assert_eq!(at(Key::R, false, false), Some(Action::RotateRight));
        assert_eq!(at(Key::R, false, true), Some(Action::RotateLeft));
        // Ctrl+R は再読み込みのまま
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

        // 割り当てを変えると GUI でも変わる（less のように b で戻すなど）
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
        // ? は多くの配列で Shift と一緒に届く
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
