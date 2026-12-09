//! HTML を OS のブラウザエンジン（WebView）で見た目通りに表示する。
//!
//! WebView は egui の描画の上に重ねる子ウィンドウで、プレビューの場所に合わせて動かす。
//! Windows は WebView2、macOS は WKWebView、Linux は WebKitGTK（X11 のみ）を使う。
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

    use wry::dpi::{PhysicalPosition, PhysicalSize};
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
        pump: Option<gtk_pump::Pump>,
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
                let _ = webview.load_url(&url);
                self.shown = Some(path.to_path_buf());
            }
            if self.bounds != Some(bounds) {
                let _ = webview.set_bounds(to_rect(bounds));
                self.bounds = Some(bounds);
            }
            if !self.visible {
                let _ = webview.set_visible(true);
                self.visible = true;
            }
        }

        fn create(
            &mut self,
            frame: &eframe::Frame,
            ctx: &egui::Context,
            url: &str,
            bounds: (i32, i32, u32, u32),
        ) -> Result<WebView, String> {
            #[cfg(target_os = "linux")]
            {
                use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle};
                let handle = frame.window_handle().map_err(|e| e.to_string())?;
                let RawWindowHandle::Xlib(xlib_handle) = handle.as_raw() else {
                    return Err(wayland_reason());
                };
                if let Ok(xlib) = x11_dl::xlib::Xlib::open() {
                    let display = unsafe { (xlib.XOpenDisplay)(std::ptr::null()) };
                    if !display.is_null() {
                        self.x11_focus = Some((xlib, display, xlib_handle.window));
                    }
                }
                gtk::gdk::set_allowed_backends("x11");
                gtk::init().map_err(|e| format!("GTK を初期化できません: {e}"))?;
                let ctx = ctx.clone();
                self.pump = Some(gtk_pump::Pump::new(move || ctx.request_repaint()));
            }
            let loaded = Arc::clone(&self.loaded);
            let refocus = Arc::clone(&self.refocus);
            let ctx_load = ctx.clone();
            let dropped = Rc::clone(&self.dropped);
            let ctx_drop = ctx.clone();
            let builder = WebViewBuilder::new()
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
                });
            let webview = builder
                .build_as_child(frame)
                .map_err(|e| format!("WebView を作れません: {e}"))?;
            #[cfg(target_os = "linux")]
            linux_keys::forward(&webview, ctx, &self.keys, &self.web_has_keys);
            Ok(webview)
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
                let _ = w.set_visible(false);
                // 次に別の HTML を出す時に前のページが一瞬見えないよう、空にしておく
                let _ = w.load_url("about:blank");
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
            // Linux の wry は GTK の側のウィンドウに入力を移すだけなので、X11 で eframe のウィンドウに移す
            #[cfg(target_os = "linux")]
            if let Some((xlib, display, window)) = &self.x11_focus {
                unsafe {
                    // 入力が WebView（eframe のウィンドウの中）にある時だけ戻す。ほかのアプリからは取らない
                    if !x11_focus_inside(xlib, *display, *window) {
                        return;
                    }
                    (xlib.XSetInputFocus)(
                        *display,
                        *window,
                        x11_dl::xlib::RevertToParent,
                        x11_dl::xlib::CurrentTime,
                    );
                    (xlib.XFlush)(*display);
                }
                return;
            }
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
                let _ = w.evaluate_script(js);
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
        use gtk::gdk;
        use gtk::glib::Propagation;
        use gtk::prelude::*;
        use wry::WebViewExtUnix;

        pub fn forward(
            webview: &WebView,
            ctx: &egui::Context,
            keys: &Rc<RefCell<Vec<egui::Event>>>,
            web_has_keys: &Rc<std::cell::Cell<bool>>,
        ) {
            let widget = webview.webview();
            let has = Rc::clone(web_has_keys);
            widget.connect_button_press_event(move |_, _| {
                has.set(true);
                Propagation::Proceed
            });
            for pressed in [true, false] {
                let keys = Rc::clone(keys);
                let has = Rc::clone(web_has_keys);
                let ctx = ctx.clone();
                let handler = move |e: &gdk::EventKey| {
                    if has.get() {
                        return Propagation::Proceed;
                    }
                    let state = e.state();
                    let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
                    let modifiers = egui::Modifiers {
                        alt: state.contains(gdk::ModifierType::MOD1_MASK),
                        ctrl,
                        shift: state.contains(gdk::ModifierType::SHIFT_MASK),
                        mac_cmd: false,
                        command: ctrl,
                    };
                    let mut out = keys.borrow_mut();
                    if let Some(key) = egui_key(&e.keyval()) {
                        out.push(egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers,
                        });
                    }
                    if pressed
                        && !ctrl
                        && !modifiers.alt
                        && let Some(c) = e.keyval().to_unicode()
                        && !c.is_control()
                    {
                        out.push(egui::Event::Text(c.to_string()));
                    }
                    ctx.request_repaint();
                    Propagation::Stop
                };
                if pressed {
                    widget.connect_key_press_event(move |_, e| handler(e));
                } else {
                    widget.connect_key_release_event(move |_, e| handler(e));
                }
            }
        }

        fn egui_key(k: &gdk::keys::Key) -> Option<egui::Key> {
            let name = k.name()?;
            let name = match name.as_str() {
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

    fn to_rect((x, y, w, h): (i32, i32, u32, u32)) -> wry::Rect {
        wry::Rect {
            position: PhysicalPosition::new(x, y).into(),
            size: PhysicalSize::new(w, h).into(),
        }
    }

    /// GTK（GLib）のイベントを、忙しく回さずに eframe のイベントループで処理する。
    ///
    /// 描画のたびに GLib の待ち合わせ（prepare / query）だけをして、待つべきファイル記述子と
    /// 時間を見張りのスレッドに渡す。見張りはそれを poll し、何か起きたら egui を起こす。
    /// 起きた描画の終わりで check / dispatch をする。何も起きなければ CPU を使わない。
    #[cfg(target_os = "linux")]
    mod gtk_pump {
        use gtk::glib::ffi as g;
        use std::sync::mpsc::{Receiver, Sender, channel};

        pub struct Pump {
            ctx: *mut g::GMainContext,
            fds: Vec<g::GPollFD>,
            priority: i32,
            /// prepare / query をして、check / dispatch をまだしていない
            open: bool,
            send: Sender<(Vec<g::GPollFD>, i32)>,
            wake_write: i32,
        }

        impl Pump {
            pub fn new(wake: impl Fn() + Send + 'static) -> Self {
                let ctx = unsafe { g::g_main_context_default() };
                // GTK の処理はこのスレッド（eframe の主スレッド）でしかしない
                unsafe { g::g_main_context_acquire(ctx) };
                let mut pipe = [0i32; 2];
                unsafe { libc::pipe2(pipe.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) };
                let (send, recv) = channel();
                let wake_read = pipe[0];
                std::thread::Builder::new()
                    .name("gtk-watch".into())
                    .spawn(move || watch(recv, wake_read, wake))
                    .expect("thread");
                Pump {
                    ctx,
                    fds: Vec::new(),
                    priority: 0,
                    open: false,
                    send,
                    wake_write: pipe[1],
                }
            }

            pub fn run(&mut self) {
                unsafe {
                    if self.open {
                        g::g_poll(self.fds.as_mut_ptr(), self.fds.len() as u32, 0);
                        if g::g_main_context_check(
                            self.ctx,
                            self.priority,
                            self.fds.as_mut_ptr(),
                            self.fds.len() as i32,
                        ) != 0
                        {
                            g::g_main_context_dispatch(self.ctx);
                        }
                        self.open = false;
                    }
                    // 溜まっているものを片付ける（回り続けるものがあっても上限で止める）
                    for _ in 0..64 {
                        if g::g_main_context_iteration(self.ctx, 0) == 0 {
                            break;
                        }
                    }
                    g::g_main_context_prepare(self.ctx, &mut self.priority);
                    let mut timeout = -1;
                    loop {
                        let cap = self.fds.len().max(16);
                        self.fds.resize(cap, std::mem::zeroed());
                        let n = g::g_main_context_query(
                            self.ctx,
                            self.priority,
                            &mut timeout,
                            self.fds.as_mut_ptr(),
                            cap as i32,
                        ) as usize;
                        if n <= cap {
                            self.fds.truncate(n);
                            break;
                        }
                        self.fds.resize(n, std::mem::zeroed());
                    }
                    self.open = true;
                    // 見張りが古い待ち合わせで poll していたら起こしてから渡す
                    libc::write(self.wake_write, [0u8].as_ptr().cast(), 1);
                    let _ = self.send.send((self.fds.clone(), timeout));
                }
            }
        }

        fn watch(recv: Receiver<(Vec<g::GPollFD>, i32)>, wake_read: i32, wake: impl Fn()) {
            let mut buf = [0u8; 64];
            while let Ok(mut next) = recv.recv() {
                while let Ok(n) = recv.try_recv() {
                    next = n;
                }
                // 渡されたことを知らせる分は読み捨てる
                while unsafe { libc::read(wake_read, buf.as_mut_ptr().cast(), buf.len()) } > 0 {}
                let (fds, timeout) = next;
                let mut pfds: Vec<libc::pollfd> = fds
                    .iter()
                    .map(|f| libc::pollfd {
                        fd: f.fd,
                        events: f.events as i16,
                        revents: 0,
                    })
                    .collect();
                pfds.push(libc::pollfd {
                    fd: wake_read,
                    events: libc::POLLIN,
                    revents: 0,
                });
                let r = unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as _, timeout) };
                if r > 0 && pfds.last().unwrap().revents != 0 {
                    // 新しい待ち合わせが来た（来るまで recv で待つ）
                    continue;
                }
                wake();
            }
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
