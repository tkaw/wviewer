//! HTML を OS のブラウザエンジン（WebView）で見た目通りに表示する。
//!
//! WebView は egui の描画の上に重ねる子ウィンドウで、プレビューの場所に合わせて動かす。
//! Windows は WebView2、macOS は WKWebView、Linux は WebKitGTK（X11 のみ）を使う。
//! Linux の WebKitGTK は実行時に読み込むので（`webkit`）、ビルドに開発用パッケージは要らない。
//! Linux の Wayland では XWayland で起動して表示する（`prefer_x11`）。
//! 作れない時（XWayland がない、ランタイムがない等）は `failed` に理由を入れ、文字の表示に戻す。

use std::path::{Path, PathBuf};

use eframe::egui;

/// ページの中でクリックされたリンクの行き先。
#[derive(Debug, PartialEq)]
pub enum Link {
    /// 手元のファイル（`#` の後ろがあれば `fragment`）
    File {
        path: PathBuf,
        fragment: Option<String>,
    },
    /// Web などのリンク（OS のブラウザで開く）
    External(String),
}

/// リンクの URL を行き先にする。扱わないもの（javascript: など）は None。
pub fn parse_link(url: &str) -> Option<Link> {
    if url.len() >= 7 && url[..7].eq_ignore_ascii_case("file://") {
        let rest = &url[7..];
        let (rest, fragment) = match rest.split_once('#') {
            Some((r, f)) => (r, Some(percent_decode(f)).filter(|f| !f.is_empty())),
            None => (rest, None),
        };
        let rest = rest.split_once('?').map_or(rest, |(r, _)| r);
        // file://localhost/... の形
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        let mut path = percent_decode(rest);
        // Windows の file:///C:/... の形
        let b = path.as_bytes();
        if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
            path.remove(0);
        }
        return Some(Link::File {
            path: PathBuf::from(path),
            fragment,
        });
    }
    let lower = url.to_ascii_lowercase();
    ["http://", "https://", "mailto:"]
        .iter()
        .any(|p| lower.starts_with(p))
        .then(|| Link::External(url.to_owned()))
}

/// ページから wviewer に送る知らせの印。
const LINK_PREFIX: &str = "wviewer-link:";
const SCROLL_PREFIX: &str = "wviewer-scroll:";

/// WebView の外への通信を行き止まりにするプロキシ（このポートで待つものはふつうないので、すぐ失敗する）。
#[cfg_attr(any(not(feature = "html"), target_os = "linux"), allow(dead_code))]
const NO_NETWORK_HOST: &str = "127.0.0.1";
#[cfg_attr(any(not(feature = "html"), target_os = "linux"), allow(dead_code))]
const NO_NETWORK_PORT: &str = "1";

/// WebView のページの移動をどう扱うか。
#[derive(Debug, PartialEq)]
#[cfg_attr(not(feature = "html"), allow(dead_code))]
enum Navigation {
    /// ページの中でクリックされたリンク（行き先の URL）
    Link(String),
    /// スクロール位置の知らせ
    Scroll(Option<f32>),
    /// そのまま移ってよい（手元のファイル、空のページ）
    Allow,
    /// 止める（Web など外への移動）
    Block,
}

#[cfg_attr(not(feature = "html"), allow(dead_code))]
fn classify_navigation(url: &str) -> Navigation {
    if let Some(target) = url.strip_prefix(LINK_PREFIX) {
        return Navigation::Link(percent_decode(target));
    }
    if let Some(y) = url.strip_prefix(SCROLL_PREFIX) {
        return Navigation::Scroll(y.parse::<f32>().ok().filter(|y| y.is_finite()));
    }
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("file:") || lower == "about:blank" {
        Navigation::Allow
    } else {
        Navigation::Block
    }
}

/// %XX を戻す（UTF-8 として読めない分は置き換える）。
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(v) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Web のリンクなどを OS の既定のアプリ（ブラウザ）で開く。
pub fn open_external(url: &str) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(url);
        c
    };
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|mut child| {
            // 終わるのを待って片付ける（ゾンビを残さない）
            std::thread::spawn(move || child.wait());
        })
}

/// 見た目で表示する HTML か（拡張子で見る）。
pub fn is_html(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "html" | "htm" | "xhtml"))
}

/// Wayland の上で、HTML を見た目で表示するために X11（XWayland）で起動するか。
///
/// Linux の WebKitGTK は Wayland の窓に埋め込めないため、XWayland があればそちらで起動する。
/// 環境変数 WVIEWER_WAYLAND を設定すると Wayland のまま起動する（HTML は文字で表示する）。
pub fn prefer_x11() -> bool {
    #[cfg(all(feature = "html", target_os = "linux"))]
    {
        wants_x11(|k| std::env::var_os(k).filter(|v| !v.is_empty()).is_some())
            && has_xkbcommon_x11()
            && super::webkit::available()
    }
    #[cfg(not(all(feature = "html", target_os = "linux")))]
    false
}

/// winit の X11 はキー配置に libxkbcommon-x11 を使い、ないと起動できない（panic する）。
#[cfg(all(feature = "html", target_os = "linux"))]
fn has_xkbcommon_x11() -> bool {
    [c"libxkbcommon-x11.so.0", c"libxkbcommon-x11.so"]
        .iter()
        .any(|name| unsafe {
            let h = libc::dlopen(name.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
            if !h.is_null() {
                libc::dlclose(h);
            }
            !h.is_null()
        })
}

/// `set` は環境変数が空でなく設定されているか。
#[cfg_attr(not(all(feature = "html", target_os = "linux")), allow(dead_code))]
fn wants_x11(set: impl Fn(&str) -> bool) -> bool {
    set("WAYLAND_DISPLAY") && set("DISPLAY") && !set("WVIEWER_WAYLAND")
}

/// Wayland のまま起動していて HTML を埋め込めない時の説明。
#[cfg_attr(not(all(feature = "html", target_os = "linux")), allow(dead_code))]
fn wayland_reason() -> String {
    if std::env::var_os("WVIEWER_WAYLAND").is_some_and(|v| !v.is_empty()) {
        "WVIEWER_WAYLAND が設定されているため、HTML は文字で表示します（外して起動すると見た目で表示します）".into()
    } else {
        "XWayland（X11）で起動できないため、Wayland では HTML を文字で表示します（libxkbcommon-x11 と XWayland が要ります）".into()
    }
}

/// ページの送り方。
#[derive(Clone, Copy)]
pub enum Scroll {
    /// 縦にこれだけ動かす（下が正）
    #[cfg_attr(not(feature = "html"), allow(dead_code))]
    By(f32),
    PageDown,
    PageUp,
    Top,
    Bottom,
}

#[cfg(feature = "html")]
pub use imp::HtmlView;

#[cfg(not(feature = "html"))]
pub use stub::HtmlView;

#[cfg(not(feature = "html"))]
mod stub {
    use super::*;

    /// html 機能を外してビルドした時の代わり。いつも文字で表示する。
    pub struct HtmlView {
        pub failed: Option<String>,
    }

    impl HtmlView {
        pub fn new() -> Self {
            HtmlView {
                failed: Some("この版は HTML の見た目表示を含めずにビルドされています".into()),
            }
        }
        pub fn show(&mut self, _: &eframe::Frame, _: &egui::Context, _: &Path, _: egui::Rect) {}
        pub fn hide(&mut self) {}
        pub fn conceal(&mut self) {}
        pub fn find(&mut self, _: &str, _: bool) {}
        pub fn find_after_load(&mut self, _: &str, _: usize) {}
        pub fn scroll(&self, _: Scroll) {}
        pub fn focus_parent(&self) {}
        pub fn take_dropped(&mut self) -> Vec<PathBuf> {
            Vec::new()
        }
        pub fn take_keys(&mut self, _: &mut egui::RawInput) {}
        pub fn take_links(&mut self) -> Vec<String> {
            Vec::new()
        }
        pub fn open_fragment(&mut self, _: &Path, _: String) {}
        pub fn restore_scroll(&mut self, _: &Path, _: f32) {}
        pub fn scroll_y(&self, _: &Path) -> Option<f32> {
            None
        }
        pub fn end_frame(&mut self) {}
    }
}

#[cfg(feature = "html")]
mod imp {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[cfg(target_os = "linux")]
    use crate::gui::webkit::{self, WebView};
    #[cfg(not(target_os = "linux"))]
    use wry::dpi::{PhysicalPosition, PhysicalSize};
    #[cfg(not(target_os = "linux"))]
    use wry::{DragDropEvent, PageLoadEvent, WebView, WebViewBuilder};

    /// WebView にプロキシを設定できるか（macOS は 14 から。それより前に設定すると落ちる）。
    #[cfg(target_os = "macos")]
    fn proxy_supported() -> bool {
        std::process::Command::new("/usr/bin/sw_vers")
            .arg("-productVersion")
            .output()
            .ok()
            .and_then(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .trim()
                    .split('.')
                    .next()
                    .and_then(|m| m.parse::<u32>().ok())
            })
            .is_some_and(|major| major >= 14)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    fn proxy_supported() -> bool {
        true
    }

    pub struct HtmlView {
        webview: Option<WebView>,
        /// WebView を作れなかった理由（作れないなら文字で表示する）
        pub failed: Option<String>,
        /// いま読み込んでいるファイル
        shown: Option<PathBuf>,
        bounds: Option<(i32, i32, u32, u32)>,
        visible: bool,
        /// いまのページを読み終えたか
        loaded: Arc<AtomicBool>,
        /// ページを読み込んだので、キー入力を egui に戻す（WebKit は読み込むと入力を取る）
        refocus: Arc<AtomicBool>,
        /// 読み終えたら探す語と、その何番目か
        pending_find: Option<(String, usize)>,
        /// WebView の上に落とされたファイル
        dropped: Rc<RefCell<Vec<PathBuf>>>,
        /// クリックされたリンクの URL
        links: Rc<RefCell<Vec<String>>>,
        /// ページから知らされた縦のスクロール量
        page_y: Rc<std::cell::Cell<Option<f32>>>,
        /// 読み終えたら戻す縦のスクロール量（前に読んでいた位置）
        restore_y: Option<(PathBuf, f32)>,
        /// ページを読み終えたので、リンクを横取りするスクリプトを入れる
        inject: Arc<AtomicBool>,
        /// 次に開く時に `#` の後ろに付けるもの（リンクの行き先）
        fragment: Option<(PathBuf, String)>,
        #[cfg(target_os = "linux")]
        pump: Option<webkit::pump::Pump>,
        /// eframe のウィンドウ（X11）と、入力を戻すための接続
        /// WebView に届いたキーのうち egui に回すもの（X11 ではポインタの下の子ウィンドウにキーが届く）
        #[cfg(target_os = "linux")]
        keys: Rc<RefCell<Vec<egui::Event>>>,
        /// WebView をクリックしてキー入力を渡したか
        #[cfg(target_os = "linux")]
        web_has_keys: Rc<std::cell::Cell<bool>>,
        #[cfg(target_os = "linux")]
        x11_focus: Option<(
            x11_dl::xlib::Xlib,
            *mut x11_dl::xlib::Display,
            std::ffi::c_ulong,
        )>,
    }

    impl HtmlView {
        pub fn new() -> Self {
            HtmlView {
                webview: None,
                failed: None,
                shown: None,
                bounds: None,
                visible: false,
                loaded: Arc::new(AtomicBool::new(false)),
                refocus: Arc::new(AtomicBool::new(false)),
                pending_find: None,
                dropped: Rc::new(RefCell::new(Vec::new())),
                links: Rc::new(RefCell::new(Vec::new())),
                page_y: Rc::new(std::cell::Cell::new(None)),
                restore_y: None,
                inject: Arc::new(AtomicBool::new(false)),
                fragment: None,
                #[cfg(target_os = "linux")]
                pump: None,
                #[cfg(target_os = "linux")]
                keys: Rc::new(RefCell::new(Vec::new())),
                #[cfg(target_os = "linux")]
                web_has_keys: Rc::new(std::cell::Cell::new(false)),
                #[cfg(target_os = "linux")]
                x11_focus: None,
            }
        }

        /// `path` を `rect`（egui の座標）に表示する。
        pub fn show(
            &mut self,
            frame: &eframe::Frame,
            ctx: &egui::Context,
            path: &Path,
            rect: egui::Rect,
        ) {
            if self.failed.is_some() {
                return;
            }
            let ppp = ctx.pixels_per_point();
            let bounds = (
                (rect.min.x * ppp).round() as i32,
                (rect.min.y * ppp).round() as i32,
                ((rect.width() * ppp).round() as u32).max(1),
                ((rect.height() * ppp).round() as u32).max(1),
            );
            let mut url = file_url(path);
            if self.shown.as_deref() != Some(path)
                && let Some((p, f)) = self.fragment.take()
                && p == path
            {
                url.push('#');
                url.push_str(&fragment_escape(&f));
            }
            if self.webview.is_none() {
                match self.create(frame, ctx, &url, bounds) {
                    Ok(w) => {
                        self.webview = Some(w);
                        self.shown = Some(path.to_path_buf());
                        self.bounds = Some(bounds);
                        self.visible = true;
                    }
                    Err(e) => {
                        crate::gui::trace(|| format!("webview failed: {e}"));
                        self.failed = Some(e);
                        ctx.request_repaint();
                    }
                }
                return;
            }
            let webview = self.webview.as_ref().unwrap();
            if self.shown.as_deref() != Some(path) {
                self.loaded.store(false, Ordering::Relaxed);
                self.page_y.set(None);
                load_url(webview, &url);
                self.shown = Some(path.to_path_buf());
            }
            if self.bounds != Some(bounds) {
                set_bounds(webview, bounds);
                self.bounds = Some(bounds);
            }
            if !self.visible {
                set_visible(webview, true);
                self.visible = true;
            }
        }

        #[cfg(target_os = "linux")]
        fn create(
            &mut self,
            frame: &eframe::Frame,
            ctx: &egui::Context,
            url: &str,
            bounds: (i32, i32, u32, u32),
        ) -> Result<WebView, String> {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let handle = frame.window_handle().map_err(|e| e.to_string())?;
            let RawWindowHandle::Xlib(xlib_handle) = handle.as_raw() else {
                return Err(wayland_reason());
            };
            let lib = webkit::init()?;
            if let Ok(xlib) = x11_dl::xlib::Xlib::open() {
                let display = unsafe { (xlib.XOpenDisplay)(std::ptr::null()) };
                if !display.is_null() {
                    self.x11_focus = Some((xlib, display, xlib_handle.window));
                }
            }
            let ctx_pump = ctx.clone();
            self.pump = Some(webkit::pump::Pump::new(lib, move || {
                ctx_pump.request_repaint()
            }));
            let loaded = Arc::clone(&self.loaded);
            let refocus = Arc::clone(&self.refocus);
            let ctx_load = ctx.clone();
            let dropped = Rc::clone(&self.dropped);
            let ctx_drop = ctx.clone();
            let has = Rc::clone(&self.web_has_keys);
            let inject = Arc::clone(&self.inject);
            let links = Rc::clone(&self.links);
            let page_y = Rc::clone(&self.page_y);
            let ctx_link = ctx.clone();
            let handlers = webkit::Handlers {
                on_load: Box::new(move |finished, url| {
                    if finished && url != "about:blank" {
                        loaded.store(true, Ordering::Relaxed);
                        inject.store(true, Ordering::Relaxed);
                    }
                    // 一覧を j/k で送っている途中で HTML を開いても、キーが egui に届くように
                    refocus.store(true, Ordering::Relaxed);
                    ctx_load.request_repaint();
                }),
                on_key: linux_keys::forward(ctx, &self.keys, &self.web_has_keys),
                on_button_press: Box::new(move || has.set(true)),
                // WebView の上に落とされたファイルは、ページの移動ではなく wviewer で開く
                on_drop: Box::new(move |paths| {
                    dropped.borrow_mut().extend(paths);
                    ctx_drop.request_repaint();
                }),
                on_link: Box::new(move |url, user| navigate(url, user, &links, &page_y, &ctx_link)),
            };
            WebView::new(lib, xlib_handle.window, url, bounds, handlers)
                .map_err(|e| format!("WebView を作れません: {e}"))
        }

        #[cfg(not(target_os = "linux"))]
        fn create(
            &mut self,
            frame: &eframe::Frame,
            ctx: &egui::Context,
            url: &str,
            bounds: (i32, i32, u32, u32),
        ) -> Result<WebView, String> {
            let loaded = Arc::clone(&self.loaded);
            let refocus = Arc::clone(&self.refocus);
            let ctx_load = ctx.clone();
            let dropped = Rc::clone(&self.dropped);
            let ctx_drop = ctx.clone();
            let inject = Arc::clone(&self.inject);
            let (links, links_ipc) = (Rc::clone(&self.links), Rc::clone(&self.links));
            let (page_y, page_y_ipc) = (Rc::clone(&self.page_y), Rc::clone(&self.page_y));
            let (ctx_link, ctx_ipc) = (ctx.clone(), ctx.clone());
            let mut builder = WebViewBuilder::new();
            if proxy_supported() {
                builder = builder.with_proxy_config(wry::ProxyConfig::Http(wry::ProxyEndpoint {
                    host: NO_NETWORK_HOST.into(),
                    port: NO_NETWORK_PORT.into(),
                }));
            }
            builder
                .with_url(url)
                .with_bounds(to_rect(bounds))
                .with_on_page_load_handler(move |event, url| {
                    if matches!(event, PageLoadEvent::Finished) && url != "about:blank" {
                        loaded.store(true, Ordering::Relaxed);
                        inject.store(true, Ordering::Relaxed);
                    }
                    // 一覧を j/k で送っている途中で HTML を開いても、キーが egui に届くように
                    refocus.store(true, Ordering::Relaxed);
                    ctx_load.request_repaint();
                })
                // WebView の上に落とされたファイルは、ページの移動ではなく wviewer で開く
                .with_drag_drop_handler(move |event| {
                    if let DragDropEvent::Drop { paths, .. } = event {
                        dropped.borrow_mut().extend(paths);
                        ctx_drop.request_repaint();
                    }
                    true
                })
                // クリックされたリンクは、ページを移らずに wviewer で開く
                .with_ipc_handler(move |req| {
                    navigate(req.body(), false, &links_ipc, &page_y_ipc, &ctx_ipc);
                })
                // ページの移動は手元のファイルの中だけ。外へのリンクは知らせとして受け取る
                .with_navigation_handler(move |url| {
                    !navigate(&url, false, &links, &page_y, &ctx_link)
                })
                // ページの中身は動かさない・新しいウィンドウを開かない・ダウンロードしない・外と通信しない
                .with_javascript_disabled()
                .with_devtools(false)
                .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
                .with_download_started_handler(|_, _| false)
                .build_as_child(frame)
                .map_err(|e| format!("WebView を作れません: {e}"))
        }

        /// WebView に届いたキーを egui の入力に足す。
        pub fn take_keys(&mut self, _raw: &mut egui::RawInput) {
            #[cfg(target_os = "linux")]
            _raw.events.append(&mut self.keys.borrow_mut());
        }

        /// ページはそのままにして、一時的に隠す（egui のポップアップを WebView の下に隠さないため）。
        pub fn conceal(&mut self) {
            if self.visible
                && let Some(w) = &self.webview
            {
                set_visible(w, false);
                self.visible = false;
            }
        }

        pub fn hide(&mut self) {
            if (self.visible || self.shown.is_some())
                && let Some(w) = &self.webview
            {
                set_visible(w, false);
                // 次に別の HTML を出す時に前のページが一瞬見えないよう、空にしておく
                load_url(w, "about:blank");
                self.shown = None;
                self.visible = false;
            }
        }

        /// ページ内で語を探して選ぶ。
        pub fn find(&mut self, query: &str, forward: bool) {
            if query.is_empty() {
                return;
            }
            self.eval(&format!(
                "window.find({}, false, {}, true)",
                js_string(query),
                !forward
            ));
        }

        /// ページを読み終えたら（読み終えていればすぐ）、語の `nth` 番目（0 から）を探す。
        pub fn find_after_load(&mut self, query: &str, nth: usize) {
            self.pending_find = Some((query.to_owned(), nth));
        }

        pub fn scroll(&self, how: Scroll) {
            let by;
            self.eval(match how {
                Scroll::By(dy) => {
                    by = format!("window.scrollBy(0, {dy})");
                    &by
                }
                Scroll::PageDown => "window.scrollBy(0, window.innerHeight * 0.9)",
                Scroll::PageUp => "window.scrollBy(0, -window.innerHeight * 0.9)",
                Scroll::Top => "window.scrollTo(0, 0)",
                Scroll::Bottom => "window.scrollTo(0, document.documentElement.scrollHeight)",
            });
        }

        /// キー入力を egui に戻す（WebView をクリックした後で一覧などを操作する時）。
        pub fn focus_parent(&self) {
            if self.visible {
                self.give_focus_back();
            }
        }

        fn give_focus_back(&self) {
            #[cfg(target_os = "linux")]
            self.web_has_keys.set(false);
            // Linux は X11 で eframe のウィンドウに入力を移す
            #[cfg(target_os = "linux")]
            if let Some((xlib, display, window)) = &self.x11_focus {
                unsafe {
                    // 入力が WebView（eframe のウィンドウの中）にある時だけ戻す。ほかのアプリからは取らない
                    if x11_focus_inside(xlib, *display, *window) {
                        (xlib.XSetInputFocus)(
                            *display,
                            *window,
                            x11_dl::xlib::RevertToParent,
                            x11_dl::xlib::CurrentTime,
                        );
                        (xlib.XFlush)(*display);
                    }
                }
            }
            #[cfg(not(target_os = "linux"))]
            if let Some(w) = &self.webview {
                let _ = w.focus_parent();
            }
        }

        /// クリックされたリンクの URL。
        pub fn take_links(&mut self) -> Vec<String> {
            std::mem::take(&mut *self.links.borrow_mut())
        }

        /// `path` を次に表示する時に、ページの中の `fragment`（id）の場所を出す。
        /// いま表示しているページなら、すぐに移る。
        pub fn open_fragment(&mut self, path: &Path, fragment: String) {
            if self.shown.as_deref() == Some(path) {
                self.eval(&format!("location.hash = {}", js_string(&fragment)));
            } else {
                self.fragment = Some((path.to_path_buf(), fragment));
            }
        }

        /// `path` を次に読み終えたら、縦のスクロール量 `y` の位置へ戻す。
        /// `#` 付きのリンクで開く時は、そちらを優先する。
        pub fn restore_scroll(&mut self, path: &Path, y: f32) {
            if self.fragment.as_ref().is_some_and(|(p, _)| p == path) {
                return;
            }
            self.restore_y = Some((path.to_path_buf(), y));
        }

        /// `path` を表示していれば、その縦のスクロール量。
        pub fn scroll_y(&self, path: &Path) -> Option<f32> {
            if self.shown.as_deref() != Some(path) {
                return None;
            }
            self.page_y.get()
        }

        pub fn take_dropped(&mut self) -> Vec<PathBuf> {
            std::mem::take(&mut *self.dropped.borrow_mut())
        }

        fn eval(&self, js: &str) {
            if self.visible
                && let Some(w) = &self.webview
            {
                evaluate(w, js);
            }
        }

        /// 描画の終わりに呼ぶ。読み終えた後の検索をし、Linux では GTK のイベントを処理する。
        pub fn end_frame(&mut self) {
            if self.refocus.swap(false, Ordering::Relaxed) {
                self.give_focus_back();
            }
            if self.inject.swap(false, Ordering::Relaxed) {
                self.eval(PAGE_JS);
                if let Some((p, y)) = self.restore_y.take() {
                    if self.shown.as_ref() == Some(&p) {
                        self.eval(&format!("window.scrollTo(0, {y})"));
                    } else {
                        self.restore_y = Some((p, y));
                    }
                }
            }
            if self.pending_find.is_some() && self.loaded.load(Ordering::Relaxed) && self.visible {
                let (q, nth) = self.pending_find.take().unwrap();
                self.eval(&format!(
                    "(function(q, n) {{ var s = window.getSelection(); if (s) s.removeAllRanges(); \
                     for (var i = 0; i <= n; i++) {{ if (!window.find(q, false, false, false)) break; }} }})({}, {})",
                    js_string(&q),
                    nth
                ));
            }
            #[cfg(target_os = "linux")]
            if let Some(p) = &mut self.pump {
                p.run();
            }
        }
    }

    /// X11 では、ポインタが WebView の上にあるとキーが WebView に届く。
    /// WebView をクリックするまでは、それを egui に回して一覧などの操作に使う。
    #[cfg(target_os = "linux")]
    mod linux_keys {
        use super::*;
        use crate::gui::webkit::Key;

        /// WebView に届いたキーを `keys` に入れる関数。ページをクリックした後はページに任せる。
        pub fn forward(
            ctx: &egui::Context,
            keys: &Rc<RefCell<Vec<egui::Event>>>,
            web_has_keys: &Rc<std::cell::Cell<bool>>,
        ) -> Box<dyn Fn(Key) -> bool> {
            let keys = Rc::clone(keys);
            let has = Rc::clone(web_has_keys);
            let ctx = ctx.clone();
            Box::new(move |e: Key| {
                if has.get() {
                    return false;
                }
                let modifiers = egui::Modifiers {
                    alt: e.alt,
                    ctrl: e.ctrl,
                    shift: e.shift,
                    mac_cmd: false,
                    command: e.ctrl,
                };
                let mut out = keys.borrow_mut();
                if let Some(key) = egui_key(&e.name) {
                    out.push(egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: e.pressed,
                        repeat: false,
                        modifiers,
                    });
                }
                if e.pressed
                    && !e.ctrl
                    && !e.alt
                    && let Some(c) = e.text
                    && !c.is_control()
                {
                    out.push(egui::Event::Text(c.to_string()));
                }
                ctx.request_repaint();
                true
            })
        }

        /// GDK のキーの名前を egui のキーにする。
        pub(super) fn egui_key(name: &str) -> Option<egui::Key> {
            let name = match name {
                "Return" | "KP_Enter" => "Enter",
                "BackSpace" => "Backspace",
                "Page_Down" => "PageDown",
                "Page_Up" => "PageUp",
                "space" => "Space",
                "slash" => "Slash",
                "plus" => "Plus",
                "equal" => "Equals",
                "minus" => "Minus",
                "bracketleft" => "OpenBracket",
                "bracketright" => "CloseBracket",
                n if n.len() == 1 => return egui::Key::from_name(&n.to_ascii_uppercase()),
                n => n,
            };
            egui::Key::from_name(name)
        }
    }

    /// X11 の入力が `window` の子孫（`window` そのものは除く）にあるか。
    #[cfg(target_os = "linux")]
    unsafe fn x11_focus_inside(
        xlib: &x11_dl::xlib::Xlib,
        display: *mut x11_dl::xlib::Display,
        window: std::ffi::c_ulong,
    ) -> bool {
        unsafe {
            let mut focused = 0;
            let mut revert = 0;
            (xlib.XGetInputFocus)(display, &mut focused, &mut revert);
            if focused <= 1 || focused == window {
                return false;
            }
            let mut w = focused;
            for _ in 0..32 {
                let (mut root, mut parent) = (0, 0);
                let mut children = std::ptr::null_mut();
                let mut n = 0;
                if (xlib.XQueryTree)(display, w, &mut root, &mut parent, &mut children, &mut n) == 0
                {
                    return false;
                }
                if !children.is_null() {
                    (xlib.XFree)(children.cast());
                }
                if parent == window {
                    return true;
                }
                if parent == 0 || parent == root {
                    return false;
                }
                w = parent;
            }
            false
        }
    }

    // WebView の操作（Linux は webkit、ほかは wry）

    #[cfg(target_os = "linux")]
    fn load_url(w: &WebView, url: &str) {
        w.load_url(url);
    }
    #[cfg(target_os = "linux")]
    fn set_bounds(w: &WebView, bounds: (i32, i32, u32, u32)) {
        w.set_bounds(bounds);
    }
    #[cfg(target_os = "linux")]
    fn set_visible(w: &WebView, visible: bool) {
        w.set_visible(visible);
    }

    #[cfg(target_os = "linux")]
    fn evaluate(w: &WebView, js: &str) {
        w.evaluate_script(js);
    }
    #[cfg(not(target_os = "linux"))]
    fn evaluate(w: &WebView, js: &str) {
        let _ = w.evaluate_script(js);
    }

    #[cfg(not(target_os = "linux"))]
    fn load_url(w: &WebView, url: &str) {
        let _ = w.load_url(url);
    }
    #[cfg(not(target_os = "linux"))]
    fn set_bounds(w: &WebView, bounds: (i32, i32, u32, u32)) {
        let _ = w.set_bounds(to_rect(bounds));
    }
    #[cfg(not(target_os = "linux"))]
    fn set_visible(w: &WebView, visible: bool) {
        let _ = w.set_visible(visible);
    }

    #[cfg(not(target_os = "linux"))]
    fn to_rect((x, y, w, h): (i32, i32, u32, u32)) -> wry::Rect {
        wry::Rect {
            position: PhysicalPosition::new(x, y).into(),
            size: PhysicalSize::new(w, h).into(),
        }
    }

    /// ページを読み終えたら入れるスクリプト。
    ///
    /// - リンクのクリックを横取りして、行き先を wviewer に渡す。同じページの中（`#` だけが違う）は
    ///   そのまま動かし、ページ自身が処理したクリックは触らない。
    /// - スクロールが止まったら、その位置を知らせる（次に開いた時に続きから見せるため）。
    ///
    /// wry（Windows / macOS）は IPC で、Linux は `wviewer-…:` への移動を止めて受け取る。
    const PAGE_JS: &str = r#"(function () {
  if (window.__wviewer) return;
  window.__wviewer = true;
  function send(m) {
    if (window.ipc && window.ipc.postMessage) window.ipc.postMessage(m);
    else location.href = m;
  }
  document.addEventListener('click', function (e) {
    if (e.defaultPrevented || e.button !== 0) return;
    var a = e.target && e.target.closest ? e.target.closest('a[href]') : null;
    if (!a) return;
    var u, here;
    try { u = new URL(a.href, location.href); here = new URL(location.href); } catch (_) { return; }
    if (u.protocol === 'javascript:') return;
    if (u.protocol === here.protocol && u.host === here.host && u.pathname === here.pathname
        && u.search === here.search) return;
    e.preventDefault();
    send('wviewer-link:' + encodeURIComponent(u.href));
  }, false);
  var timer = null;
  window.addEventListener('scroll', function () {
    if (timer) clearTimeout(timer);
    timer = setTimeout(function () {
      timer = null;
      send('wviewer-scroll:' + Math.round(window.scrollY));
    }, 300);
  }, { passive: true });
})();"#;

    /// ページが移ろうとした時（ページからの知らせも、`wviewer-…:` への移動で届く）。止めるなら true。
    ///
    /// 移ってよいのは手元のファイル（`file:`）と空のページだけ。外へ移ろうとしたら止め、
    /// 利用者がクリックした移動（`user`）なら行き先をリンクとして渡す（開く前に確かめる）。
    fn navigate(
        url: &str,
        user: bool,
        links: &RefCell<Vec<String>>,
        page_y: &std::cell::Cell<Option<f32>>,
        ctx: &egui::Context,
    ) -> bool {
        match super::classify_navigation(url) {
            super::Navigation::Link(target) => {
                links.borrow_mut().push(target);
                ctx.request_repaint();
                true
            }
            super::Navigation::Scroll(y) => {
                page_y.set(y);
                true
            }
            super::Navigation::Allow => false,
            super::Navigation::Block => {
                if user {
                    links.borrow_mut().push(url.to_owned());
                    ctx.request_repaint();
                }
                true
            }
        }
    }

    /// URL の `#` の後ろに置けるようにする。
    fn fragment_escape(f: &str) -> String {
        let mut out = String::new();
        for b in f.bytes() {
            if b.is_ascii_alphanumeric() || b"-._~:/?!$&'()*+,;=@".contains(&b) {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
        out
    }

    /// ファイルを開く URL（相対パスの画像や CSS も読めるよう、文字列ではなくファイルとして開く）。
    pub(super) fn file_url(path: &Path) -> String {
        let abs = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let mut s = abs.to_string_lossy().replace('\\', "/");
        // Windows の \\?\C:\... の形
        if let Some(rest) = s.strip_prefix("//?/") {
            s = rest.to_owned();
        }
        let mut url = String::from("file://");
        if !s.starts_with('/') {
            url.push('/');
        }
        for b in s.bytes() {
            if b.is_ascii_alphanumeric() || b"/-._~:".contains(&b) {
                url.push(b as char);
            } else {
                url.push_str(&format!("%{b:02X}"));
            }
        }
        url
    }

    /// JavaScript の文字列リテラル。
    pub(super) fn js_string(s: &str) -> String {
        let mut out = String::from("\"");
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => {
                    out.push_str(&format!("\\u{:04x}", c as u32))
                }
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn js_strings_are_escaped() {
            assert_eq!(js_string("a\"b\\c\n"), "\"a\\\"b\\\\c\\u000a\"");
            assert_eq!(js_string("日本"), "\"日本\"");
        }

        #[cfg(target_os = "linux")]
        #[test]
        fn gdk_key_names_map_to_egui_keys() {
            use super::linux_keys::egui_key;
            assert_eq!(egui_key("Return"), Some(egui::Key::Enter));
            assert_eq!(egui_key("Page_Down"), Some(egui::Key::PageDown));
            assert_eq!(egui_key("j"), Some(egui::Key::J));
            assert_eq!(egui_key("slash"), Some(egui::Key::Slash));
            assert_eq!(egui_key("Down"), Some(egui::Key::ArrowDown));
        }

        #[cfg(unix)]
        #[test]
        fn file_urls_are_percent_encoded() {
            assert_eq!(
                file_url(Path::new("/no/such dir/日.html")),
                "file:///no/such%20dir/%E6%97%A5.html"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_stays_on_local_files() {
        assert_eq!(classify_navigation("file:///tmp/a.html"), Navigation::Allow);
        assert_eq!(classify_navigation("about:blank"), Navigation::Allow);
        for url in [
            "https://example.com/",
            "http://127.0.0.1/x",
            "data:text/html,<script>1</script>",
            "javascript:alert(1)",
            "blob:null/1",
            "ftp://example.com/",
        ] {
            assert_eq!(classify_navigation(url), Navigation::Block, "{url}");
        }
        assert_eq!(
            classify_navigation("wviewer-link:https%3A%2F%2Fexample.com%2F"),
            Navigation::Link("https://example.com/".into())
        );
        assert_eq!(
            classify_navigation("wviewer-scroll:120"),
            Navigation::Scroll(Some(120.0))
        );
        assert_eq!(
            classify_navigation("wviewer-scroll:NaN"),
            Navigation::Scroll(None)
        );
    }

    #[test]
    fn links_are_parsed() {
        assert_eq!(
            parse_link("file:///tmp/a%20b/%E6%97%A5.html#sec%201"),
            Some(Link::File {
                path: PathBuf::from("/tmp/a b/日.html"),
                fragment: Some("sec 1".into()),
            })
        );
        assert_eq!(
            parse_link("file:///C:/doc/x.pdf?y=1"),
            Some(Link::File {
                path: PathBuf::from("C:/doc/x.pdf"),
                fragment: None,
            })
        );
        assert_eq!(
            parse_link("https://example.com/a"),
            Some(Link::External("https://example.com/a".into()))
        );
        assert_eq!(parse_link("javascript:void(0)"), None);
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%e3%81%82"), "あ");
    }

    #[test]
    fn html_is_detected_by_extension() {
        assert!(is_html(Path::new("a/b.HTML")));
        assert!(is_html(Path::new("x.htm")));
        assert!(!is_html(Path::new("x.md")));
        assert!(!is_html(Path::new("html")));
    }

    #[test]
    fn x11_is_chosen_only_on_wayland_with_xwayland() {
        let env = |vars: &'static [&'static str]| move |k: &str| vars.contains(&k);
        assert!(wants_x11(env(&["WAYLAND_DISPLAY", "DISPLAY"])));
        assert!(!wants_x11(env(&["DISPLAY"])));
        assert!(!wants_x11(env(&["WAYLAND_DISPLAY"])));
        assert!(!wants_x11(env(&[
            "WAYLAND_DISPLAY",
            "DISPLAY",
            "WVIEWER_WAYLAND"
        ])));
    }
}
