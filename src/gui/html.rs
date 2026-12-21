//! Show HTML as it looks, with the OS browser engine (WebView).
//!
//! The WebView is a child window laid over egui's drawing, moved to follow the preview area.
//! WebView2 on Windows, WKWebView on macOS, WebKitGTK on Linux (X11 only).
//! WebKitGTK on Linux is loaded at run time (`webkit`), so building needs no dev packages.
//! On Linux Wayland, the app starts under XWayland to show it (`prefer_x11`).
//! When it cannot be created (no XWayland, no runtime and so on), the reason goes in `failed` and text display is used instead.

use std::path::{Path, PathBuf};

use eframe::egui;

/// Where a link clicked in the page leads.
#[derive(Debug, PartialEq)]
pub enum Link {
    /// A local file (`fragment` if there is anything after `#`)
    File {
        path: PathBuf,
        fragment: Option<String>,
    },
    /// A web or other link (opened in the OS browser)
    External(String),
}

/// Turn a link URL into a destination. None for what is not handled (javascript: and so on).
pub fn parse_link(url: &str) -> Option<Link> {
    if url.len() >= 7 && url[..7].eq_ignore_ascii_case("file://") {
        let rest = &url[7..];
        let (rest, fragment) = match rest.split_once('#') {
            Some((r, f)) => (r, Some(percent_decode(f)).filter(|f| !f.is_empty())),
            None => (rest, None),
        };
        let rest = rest.split_once('?').map_or(rest, |(r, _)| r);
        // The file://localhost/... form
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        let mut path = percent_decode(rest);
        // The Windows file:///C:/... form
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

/// Marker for messages from the page to wviewer.
const LINK_PREFIX: &str = "wviewer-link:";
const SCROLL_PREFIX: &str = "wviewer-scroll:";

/// Proxy that dead-ends the WebView's outside traffic (nothing normally listens on this port, so it fails at once).
#[cfg_attr(any(not(feature = "html"), target_os = "linux"), allow(dead_code))]
const NO_NETWORK_HOST: &str = "127.0.0.1";
#[cfg_attr(any(not(feature = "html"), target_os = "linux"), allow(dead_code))]
const NO_NETWORK_PORT: &str = "1";

/// How to treat navigation in the WebView.
#[derive(Debug, PartialEq)]
#[cfg_attr(not(feature = "html"), allow(dead_code))]
enum Navigation {
    /// A link clicked in the page (destination URL)
    Link(String),
    /// A scroll position report
    Scroll(Option<f32>),
    /// May go ahead (local files, the empty page)
    Allow,
    /// Stop it (navigation out, to the web and so on)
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

/// Decode %XX (what is not valid UTF-8 is replaced).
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

/// Open a web link or the like with the OS default app (the browser).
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
            // Wait for it to finish and clean up (leave no zombie)
            std::thread::spawn(move || child.wait());
        })
}

/// Whether the HTML is shown rendered (by extension).
pub fn is_html(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "html" | "htm" | "xhtml"))
}

/// Whether to start under X11 (XWayland) on Wayland, to show HTML rendered.
///
/// WebKitGTK on Linux cannot be embedded in a Wayland window, so start under XWayland if it is there.
/// Setting the WVIEWER_WAYLAND environment variable starts on Wayland (HTML is shown as text).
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

/// winit's X11 backend uses libxkbcommon-x11 for the keyboard layout and cannot start (panics) without it.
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

/// `set` tells whether the environment variable is set and not empty.
#[cfg_attr(not(all(feature = "html", target_os = "linux")), allow(dead_code))]
fn wants_x11(set: impl Fn(&str) -> bool) -> bool {
    set("WAYLAND_DISPLAY") && set("DISPLAY") && !set("WVIEWER_WAYLAND")
}

/// Explanation for when the app runs on Wayland and cannot embed HTML.
#[cfg_attr(not(all(feature = "html", target_os = "linux")), allow(dead_code))]
fn wayland_reason() -> String {
    if std::env::var_os("WVIEWER_WAYLAND").is_some_and(|v| !v.is_empty()) {
        tr!(
            "WVIEWER_WAYLAND is set, so HTML is shown as text (start without it to show HTML rendered)",
            "WVIEWER_WAYLAND が設定されているため、HTML は文字で表示します（外して起動すると見た目で表示します）"
        )
    } else {
        tr!(
            "Cannot start under XWayland (X11), so on Wayland HTML is shown as text (libxkbcommon-x11 and XWayland are needed)",
            "XWayland（X11）で起動できないため、Wayland では HTML を文字で表示します（libxkbcommon-x11 と XWayland が要ります）"
        )
    }
}

/// How to move through the page.
#[derive(Clone, Copy)]
pub enum Scroll {
    /// Move this far vertically (positive is down)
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

    /// Stand-in when built without the html feature. Always shows text.
    pub struct HtmlView {
        pub failed: Option<String>,
    }

    impl HtmlView {
        pub fn new() -> Self {
            HtmlView {
                failed: Some(tr!(
                    "This build does not include rendered HTML display",
                    "この版は HTML の見た目表示を含めずにビルドされています"
                )),
            }
        }
        pub fn show(&mut self, _: &eframe::Frame, _: &egui::Context, _: &Path, _: egui::Rect) {}
        pub fn hide(&mut self) {}
        pub fn set_zoom(&mut self, _: f32) {}
        pub fn set_brightness(&mut self, _: f32) {}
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

    /// Whether a proxy can be set on the WebView (macOS 14 and later; setting it earlier crashes).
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
        /// Why the WebView could not be created (text display is used if so)
        pub failed: Option<String>,
        /// File being loaded now
        shown: Option<PathBuf>,
        bounds: Option<(i32, i32, u32, u32)>,
        visible: bool,
        /// Whether the current page has finished loading
        loaded: Arc<AtomicBool>,
        /// The page has loaded, so give key input back to egui (WebKit takes input when it loads)
        refocus: Arc<AtomicBool>,
        /// Term to search for once loaded, and which occurrence
        pending_find: Option<(String, usize)>,
        /// File dropped onto the WebView
        dropped: Rc<RefCell<Vec<PathBuf>>>,
        /// URL of a clicked link
        links: Rc<RefCell<Vec<String>>>,
        /// Vertical scroll amount reported by the page
        page_y: Rc<std::cell::Cell<Option<f32>>>,
        /// Vertical scroll amount to restore once loaded (the earlier reading position)
        restore_y: Option<(PathBuf, f32)>,
        /// The page has loaded, so inject the script that intercepts links
        inject: Arc<AtomicBool>,
        /// What to append after `#` next time it opens (the link destination)
        fragment: Option<(PathBuf, String)>,
        /// Page zoom wanted, and the one last given to the WebView
        zoom: f32,
        applied_zoom: Option<f32>,
        /// Brightness wanted (1.0: normal), and the one last given to the loaded page
        brightness: f32,
        applied_brightness: Option<f32>,
        #[cfg(target_os = "linux")]
        pump: Option<webkit::pump::Pump>,
        /// eframe's window (X11) and the connection used to take input back
        /// Keys that reached the WebView and go on to egui (on X11 keys go to the child window under the pointer)
        #[cfg(target_os = "linux")]
        keys: Rc<RefCell<Vec<egui::Event>>>,
        /// Whether the WebView was clicked and given key input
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
                zoom: 1.0,
                applied_zoom: None,
                brightness: 1.0,
                applied_brightness: None,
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

        /// Show `path` at `rect` (egui coordinates).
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
            // Show first, then size: on Linux, showing the GTK window gives it back the size GTK last
            // knew, which undoes a size set while it was hidden (e.g. the window was resized while the
            // contents list or the help was open). So set the size again every time it is shown.
            let shown_now = !self.visible;
            if shown_now {
                set_visible(webview, true);
                self.visible = true;
            }
            if shown_now || self.bounds != Some(bounds) {
                set_bounds(webview, bounds);
                self.bounds = Some(bounds);
            }
            if self.applied_zoom != Some(self.zoom) {
                set_zoom(webview, self.zoom);
                self.applied_zoom = Some(self.zoom);
            }
        }

        /// Page zoom (1.0: normal), given to the WebView when it is next shown.
        pub fn set_zoom(&mut self, zoom: f32) {
            self.zoom = zoom;
        }

        /// Brightness of the page (1.0: normal), given to the page once it is shown and loaded.
        /// The WebView lies over egui's window, so egui's darkening does not reach it.
        pub fn set_brightness(&mut self, brightness: f32) {
            self.brightness = brightness;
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
                    // So that keys reach egui even when HTML opens while moving through the list with j/k
                    refocus.store(true, Ordering::Relaxed);
                    ctx_load.request_repaint();
                }),
                on_key: linux_keys::forward(ctx, &self.keys, &self.web_has_keys),
                on_button_press: Box::new(move || has.set(true)),
                // A file dropped onto the WebView is opened in wviewer, not navigated to
                on_drop: Box::new(move |paths| {
                    dropped.borrow_mut().extend(paths);
                    ctx_drop.request_repaint();
                }),
                on_link: Box::new(move |url, user| navigate(url, user, &links, &page_y, &ctx_link)),
            };
            WebView::new(lib, xlib_handle.window, url, bounds, handlers).map_err(|e| {
                tr!(
                    "Cannot create the WebView: {e}",
                    "WebView を作れません: {e}"
                )
            })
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
                    // So that keys reach egui even when HTML opens while moving through the list with j/k
                    refocus.store(true, Ordering::Relaxed);
                    ctx_load.request_repaint();
                })
                // A file dropped onto the WebView is opened in wviewer, not navigated to
                .with_drag_drop_handler(move |event| {
                    if let DragDropEvent::Drop { paths, .. } = event {
                        dropped.borrow_mut().extend(paths);
                        ctx_drop.request_repaint();
                    }
                    true
                })
                // A clicked link is opened in wviewer without the page navigating
                .with_ipc_handler(move |req| {
                    navigate(req.body(), false, &links_ipc, &page_y_ipc, &ctx_ipc);
                })
                // Navigation only within local files. Links out are received as messages
                .with_navigation_handler(move |url| {
                    !navigate(&url, false, &links, &page_y, &ctx_link)
                })
                // Page contents do not run, no new windows open, no downloads, no outside traffic
                .with_javascript_disabled()
                .with_devtools(false)
                .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
                .with_download_started_handler(|_, _| false)
                .build_as_child(frame)
                .map_err(|e| {
                    tr!(
                        "Cannot create the WebView: {e}",
                        "WebView を作れません: {e}"
                    )
                })
        }

        /// Add keys that reached the WebView to egui's input.
        pub fn take_keys(&mut self, _raw: &mut egui::RawInput) {
            #[cfg(target_os = "linux")]
            _raw.events.append(&mut self.keys.borrow_mut());
        }

        /// Hide it for now, keeping the page (so egui popups are not hidden under the WebView).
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
                // Empty it, so the previous page does not flash when the next HTML is shown
                load_url(w, "about:blank");
                self.shown = None;
                self.visible = false;
            }
        }

        /// Find a term in the page and select it.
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

        /// Once the page has loaded (at once if it already has), find occurrence `nth` (from 0) of the term.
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

        /// Give key input back to egui (when using the list and so on after clicking the WebView).
        pub fn focus_parent(&self) {
            if self.visible {
                self.give_focus_back();
            }
        }

        fn give_focus_back(&self) {
            #[cfg(target_os = "linux")]
            self.web_has_keys.set(false);
            // On Linux, move input to eframe's window with X11
            #[cfg(target_os = "linux")]
            if let Some((xlib, display, window)) = &self.x11_focus {
                unsafe {
                    // Only take it back when input is in the WebView (inside eframe's window). Never from other apps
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

        /// URL of a clicked link.
        pub fn take_links(&mut self) -> Vec<String> {
            std::mem::take(&mut *self.links.borrow_mut())
        }

        /// Next time `path` is shown, show the place of `fragment` (an id) in the page.
        /// If that page is being shown now, go there at once.
        pub fn open_fragment(&mut self, path: &Path, fragment: String) {
            if self.shown.as_deref() == Some(path) {
                self.eval(&format!("location.hash = {}", js_string(&fragment)));
            } else {
                self.fragment = Some((path.to_path_buf(), fragment));
            }
        }

        /// Next time `path` finishes loading, go back to vertical scroll amount `y`.
        /// When opened from a link with `#`, that takes precedence.
        pub fn restore_scroll(&mut self, path: &Path, y: f32) {
            if self.fragment.as_ref().is_some_and(|(p, _)| p == path) {
                return;
            }
            self.restore_y = Some((path.to_path_buf(), y));
        }

        /// Vertical scroll amount of `path`, if it is being shown.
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

        /// Called at the end of drawing. Runs the search waiting for the load, and on Linux handles GTK events.
        pub fn end_frame(&mut self) {
            if self.refocus.swap(false, Ordering::Relaxed) {
                self.give_focus_back();
            }
            if self.inject.swap(false, Ordering::Relaxed) {
                self.eval(PAGE_JS);
                // A new page: darken it again
                self.applied_brightness = None;
                if let Some((p, y)) = self.restore_y.take() {
                    if self.shown.as_ref() == Some(&p) {
                        self.eval(&format!("window.scrollTo(0, {y})"));
                    } else {
                        self.restore_y = Some((p, y));
                    }
                }
            }
            if self.visible
                && self.loaded.load(Ordering::Relaxed)
                && self.applied_brightness != Some(self.brightness)
            {
                self.eval(&dim_js(self.brightness));
                self.applied_brightness = Some(self.brightness);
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

    /// On X11, keys go to the WebView while the pointer is over it.
    /// Until the WebView is clicked, they are passed on to egui for the list and other actions.
    #[cfg(target_os = "linux")]
    mod linux_keys {
        use super::*;
        use crate::gui::webkit::Key;

        /// Function that puts keys that reached the WebView into `keys`. Once the page is clicked, the page handles them
        /// (except the keys in `viewer_key`).
        pub fn forward(
            ctx: &egui::Context,
            keys: &Rc<RefCell<Vec<egui::Event>>>,
            web_has_keys: &Rc<std::cell::Cell<bool>>,
        ) -> Box<dyn Fn(Key) -> bool> {
            let keys = Rc::clone(keys);
            let has = Rc::clone(web_has_keys);
            let ctx = ctx.clone();
            Box::new(move |e: Key| {
                let key = egui_key(&e.name);
                // Once the page is clicked it gets the keys, but the help key and zoom (+ - 0) still go to wviewer
                if has.get()
                    && !key.is_some_and(|k| crate::gui::viewer_key(k, e.ctrl, e.alt, e.shift))
                {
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
                if let Some(key) = key {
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

        /// Turn a GDK key name into an egui key.
        pub(super) fn egui_key(name: &str) -> Option<egui::Key> {
            let name = match name {
                "Return" | "KP_Enter" => "Enter",
                "BackSpace" => "Backspace",
                "Page_Down" => "PageDown",
                "Page_Up" => "PageUp",
                "space" => "Space",
                "slash" => "Slash",
                "question" => "Questionmark",
                "exclam" => "Exclamationmark",
                "comma" => "Comma",
                "period" => "Period",
                // egui has no < > keys; with Shift they are read as < > again (key_code)
                "less" => "Comma",
                "greater" => "Period",
                "colon" => "Colon",
                "semicolon" => "Semicolon",
                "backslash" => "Backslash",
                "bar" => "Pipe",
                "grave" => "Backtick",
                "apostrophe" => "Quote",
                "plus" | "KP_Add" => "Plus",
                "equal" => "Equals",
                "minus" | "KP_Subtract" => "Minus",
                "bracketleft" => "OpenBracket",
                "bracketright" => "CloseBracket",
                "braceleft" => "OpenCurlyBracket",
                "braceright" => "CloseCurlyBracket",
                n if n.len() == 1 => return egui::Key::from_name(&n.to_ascii_uppercase()),
                n => n,
            };
            egui::Key::from_name(name)
        }
    }

    /// Whether X11 input is in a descendant of `window` (not `window` itself).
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

    // WebView operations (webkit on Linux, wry elsewhere)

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
    fn set_zoom(w: &WebView, zoom: f32) {
        w.set_zoom(f64::from(zoom));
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
    fn set_zoom(w: &WebView, zoom: f32) {
        let _ = w.zoom(f64::from(zoom));
    }

    #[cfg(not(target_os = "linux"))]
    fn to_rect((x, y, w, h): (i32, i32, u32, u32)) -> wry::Rect {
        wry::Rect {
            position: PhysicalPosition::new(x, y).into(),
            size: PhysicalSize::new(w, h).into(),
        }
    }

    /// Script injected once the page has loaded.
    ///
    /// - Intercepts link clicks and passes the destination to wviewer. Within the same page (only `#` differs)
    ///   it lets them go, and clicks the page handled itself are left alone.
    /// - When scrolling stops, reports the position (to continue from there next time).
    ///
    /// wry (Windows / macOS) uses IPC; on Linux navigation to `wviewer-…:` is stopped and received.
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

    /// Script that darkens the page: black laid over the whole page at `1 - brightness` opacity,
    /// the same as egui lays over the rest of the window. It lets clicks and text selection through,
    /// holds no text (so searching the page does not find it), and is removed at full brightness.
    fn dim_js(brightness: f32) -> String {
        let alpha = (1.0 - brightness.clamp(0.0, 1.0)).max(0.0);
        format!(
            r#"(function (a) {{
  var d = document.getElementById('__wviewer_dim');
  if (!(a > 0)) {{ if (d) d.remove(); return; }}
  if (!d) {{
    d = document.createElement('div');
    d.id = '__wviewer_dim';
    d.setAttribute('aria-hidden', 'true');
    var p = {{ position: 'fixed', left: '0', top: '0', width: '100vw', height: '100vh', margin: '0',
      padding: '0', border: '0', display: 'block', background: '#000', 'pointer-events': 'none',
      'z-index': '2147483647' }};
    for (var k in p) d.style.setProperty(k, p[k], 'important');
    document.documentElement.appendChild(d);
  }}
  d.style.setProperty('opacity', String(a), 'important');
}})({alpha:.3})"#
        )
    }

    /// When the page tries to navigate (messages from the page also arrive as navigation to `wviewer-…:`). true to stop it.
    ///
    /// Only local files (`file:`) and the empty page may be navigated to. Navigation out is stopped, and
    /// if the user clicked it (`user`), the destination is passed on as a link (checked before opening).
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

    /// Make it safe to put after `#` in a URL.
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

    /// URL that opens the file (opened as a file, not a string, so relative images and CSS load too).
    pub(super) fn file_url(path: &Path) -> String {
        let abs = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let mut s = abs.to_string_lossy().replace('\\', "/");
        // The Windows \\?\C:\... form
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

    /// A JavaScript string literal.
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
            // ? (the help key) and + - (zoom) must reach egui while the pointer is over a page
            assert_eq!(egui_key("question"), Some(egui::Key::Questionmark));
            assert_eq!(egui_key("plus"), Some(egui::Key::Plus));
            assert_eq!(egui_key("braceleft"), Some(egui::Key::OpenCurlyBracket));
            assert_eq!(egui_key("KP_Subtract"), Some(egui::Key::Minus));
            assert_eq!(egui_key("less"), Some(egui::Key::Comma));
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
