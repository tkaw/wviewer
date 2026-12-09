//! HTML を OS のブラウザエンジン（WebView）で見た目通りに表示する。
//!
//! WebView は egui の描画の上に重ねる子ウィンドウで、プレビューの場所に合わせて動かす。
//! Windows は WebView2、macOS は WKWebView、Linux は WebKitGTK（X11 のみ）を使う。
//! Linux の WebKitGTK は実行時に読み込むので（`webkit`）、ビルドに開発用パッケージは要らない。
//! Linux の Wayland では XWayland で起動して表示する（`prefer_x11`）。
//! 作れない時（XWayland がない、ランタイムがない等）は `failed` に理由を入れ、文字の表示に戻す。

use std::path::Path;

use eframe::egui;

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
    use std::path::PathBuf;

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
        pub fn find(&mut self, _: &str, _: bool) {}
        pub fn find_after_load(&mut self, _: &str, _: usize) {}
        pub fn scroll(&self, _: Scroll) {}
        pub fn focus_parent(&self) {}
        pub fn take_dropped(&mut self) -> Vec<PathBuf> {
            Vec::new()
        }
        pub fn take_keys(&mut self, _: &mut egui::RawInput) {}
        pub fn end_frame(&mut self) {}
    }
}

#[cfg(feature = "html")]
mod imp {
    use super::*;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[cfg(target_os = "linux")]
    use crate::gui::webkit::{self, WebView};
    #[cfg(not(target_os = "linux"))]
    use wry::dpi::{PhysicalPosition, PhysicalSize};
    #[cfg(not(target_os = "linux"))]
    use wry::{DragDropEvent, PageLoadEvent, WebView, WebViewBuilder};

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
            let url = file_url(path);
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
            let handlers = webkit::Handlers {
                on_load: Box::new(move |finished, url| {
                    if finished && url != "about:blank" {
                        loaded.store(true, Ordering::Relaxed);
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
            WebViewBuilder::new()
                .with_url(url)
                .with_bounds(to_rect(bounds))
                .with_on_page_load_handler(move |event, url| {
                    if matches!(event, PageLoadEvent::Finished) && url != "about:blank" {
                        loaded.store(true, Ordering::Relaxed);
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
                .build_as_child(frame)
                .map_err(|e| format!("WebView を作れません: {e}"))
        }

        /// WebView に届いたキーを egui の入力に足す。
        pub fn take_keys(&mut self, _raw: &mut egui::RawInput) {
            #[cfg(target_os = "linux")]
            _raw.events.append(&mut self.keys.borrow_mut());
        }

        pub fn hide(&mut self) {
            if self.visible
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
            self.eval(match how {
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
