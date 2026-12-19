//! Linux WebView (WebKitGTK), loaded at run time.
//!
//! WebKitGTK and the GTK and GLib under it are not linked; they are found with `dlopen` after startup.
//! So building needs no WebKitGTK or GTK dev packages.
//! If `libwebkit2gtk-4.1.so.0` is missing at run time, HTML is shown as text.
//!
//! Only a few functions are used, so the C functions are called directly, without crates such as `webkit2gtk`.
//! Embedding works as in wry (a GTK window placed on an X11 child window).

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_ulong, c_void};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::OnceLock;

type Ptr = *mut c_void;
type GBool = c_int;

const LIB_NAMES: [&CStr; 2] = [c"libwebkit2gtk-4.1.so.0", c"libwebkit2gtk-4.1.so"];

/// GPollFD (GLib)
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GPollFd {
    pub fd: c_int,
    pub events: u16,
    pub revents: u16,
}

/// Start of GdkEventKey (GTK 3)
#[repr(C)]
struct GdkEventKey {
    kind: c_int,
    window: Ptr,
    send_event: i8,
    time: u32,
    state: c_uint,
    keyval: c_uint,
}

/// GtkAllocation
#[repr(C)]
struct GtkAllocation {
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
}

macro_rules! lib {
    ($($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        /// Loaded WebKitGTK, GTK and GLib functions
        #[allow(non_snake_case)]
        pub struct Lib {
            $($name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
        }

        impl Lib {
            fn load() -> Result<Lib, String> {
                let handle = LIB_NAMES
                    .iter()
                    .map(|n| unsafe { libc::dlopen(n.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) })
                    .find(|h| !h.is_null())
                    .ok_or_else(|| {
                        tr!(
                            "WebKitGTK (libwebkit2gtk-4.1) was not found, so HTML is shown as text",
                            "WebKitGTK（libwebkit2gtk-4.1）が見つからないため、HTML は文字で表示します"
                        )
                    })?;
                Ok(Lib {
                    $($name: unsafe {
                        let name = concat!(stringify!($name), "\0");
                        let f = libc::dlsym(handle, name.as_ptr().cast());
                        if f.is_null() {
                            return Err(tr!("WebKitGTK has no {}", "WebKitGTK に {} がありません", stringify!($name)));
                        }
                        std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($arg),*) $(-> $ret)?>(f)
                    },)*
                })
            }
        }
    };
}

lib! {
    // GLib / GObject
    g_main_context_default: fn() -> Ptr;
    g_main_context_acquire: fn(Ptr) -> GBool;
    g_main_context_prepare: fn(Ptr, *mut c_int) -> GBool;
    g_main_context_query: fn(Ptr, c_int, *mut c_int, *mut GPollFd, c_int) -> c_int;
    g_main_context_check: fn(Ptr, c_int, *mut GPollFd, c_int) -> GBool;
    g_main_context_dispatch: fn(Ptr);
    g_main_context_iteration: fn(Ptr, GBool) -> GBool;
    g_poll: fn(*mut GPollFd, c_uint, c_int) -> c_int;
    g_signal_connect_data: fn(Ptr, *const c_char, Ptr, Ptr, Ptr, c_int) -> c_ulong;
    g_filename_from_uri: fn(*const c_char, *mut *mut c_char, Ptr) -> *mut c_char;
    g_free: fn(Ptr);
    g_strfreev: fn(*mut *mut c_char);
    // GDK
    gdk_set_allowed_backends: fn(*const c_char);
    gdk_display_get_default: fn() -> Ptr;
    gdk_x11_display_get_xdisplay: fn(Ptr) -> Ptr;
    gdk_x11_window_foreign_new_for_display: fn(Ptr, c_ulong) -> Ptr;
    gdk_window_resize: fn(Ptr, c_int, c_int);
    gdk_keyval_name: fn(c_uint) -> *const c_char;
    gdk_keyval_to_unicode: fn(c_uint) -> u32;
    gdk_drop_finish: fn(Ptr, GBool, u32);
    // GTK
    gtk_init_check: fn(*mut c_int, *mut *mut *mut c_char) -> GBool;
    gtk_window_new: fn(c_int) -> Ptr;
    gtk_window_move: fn(Ptr, c_int, c_int);
    gtk_window_resize: fn(Ptr, c_int, c_int);
    gtk_widget_set_window: fn(Ptr, Ptr);
    gtk_widget_set_has_window: fn(Ptr, GBool);
    gtk_widget_realize: fn(Ptr);
    gtk_widget_get_window: fn(Ptr) -> Ptr;
    gtk_widget_get_scale_factor: fn(Ptr) -> c_int;
    gtk_widget_size_allocate: fn(Ptr, *mut GtkAllocation);
    gtk_widget_show_all: fn(Ptr);
    gtk_widget_hide: fn(Ptr);
    gtk_widget_queue_resize: fn(Ptr);
    gtk_box_new: fn(c_int, c_int) -> Ptr;
    gtk_box_pack_start: fn(Ptr, Ptr, GBool, GBool, c_uint);
    gtk_container_add: fn(Ptr, Ptr);
    gtk_selection_data_get_uris: fn(Ptr) -> *mut *mut c_char;
    // WebKit
    webkit_web_view_new: fn() -> Ptr;
    webkit_web_view_load_uri: fn(Ptr, *const c_char);
    webkit_web_view_get_uri: fn(Ptr) -> *const c_char;
    webkit_web_view_run_javascript: fn(Ptr, *const c_char, Ptr, Ptr, Ptr);
    webkit_web_view_set_zoom_level: fn(Ptr, f64);
    webkit_navigation_policy_decision_get_navigation_action: fn(Ptr) -> Ptr;
    webkit_navigation_action_get_request: fn(Ptr) -> Ptr;
    webkit_uri_request_get_uri: fn(Ptr) -> *const c_char;
    webkit_policy_decision_ignore: fn(Ptr);
    webkit_navigation_action_is_user_gesture: fn(Ptr) -> GBool;
    webkit_response_policy_decision_is_mime_type_supported: fn(Ptr) -> GBool;
    webkit_web_view_get_settings: fn(Ptr) -> Ptr;
    webkit_settings_set_enable_javascript_markup: fn(Ptr, GBool);
    webkit_settings_set_enable_developer_extras: fn(Ptr, GBool);
    webkit_settings_set_javascript_can_open_windows_automatically: fn(Ptr, GBool);
    webkit_web_view_get_website_data_manager: fn(Ptr) -> Ptr;
    webkit_website_data_manager_set_network_proxy_settings: fn(Ptr, c_int, Ptr);
    webkit_network_proxy_settings_new: fn(*const c_char, *const *const c_char) -> Ptr;
    webkit_network_proxy_settings_free: fn(Ptr);
}

/// Load WebKitGTK (later calls return the first result).
pub fn lib() -> Result<&'static Lib, String> {
    static LIB: OnceLock<Result<Lib, String>> = OnceLock::new();
    LIB.get_or_init(Lib::load).as_ref().map_err(Clone::clone)
}

/// Whether WebKitGTK is installed (checked without loading it).
pub fn available() -> bool {
    LIB_NAMES.iter().any(|name| unsafe {
        let h = libc::dlopen(name.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
        if !h.is_null() {
            libc::dlclose(h);
        }
        !h.is_null()
    })
}

/// Initialize GTK on X11.
pub fn init() -> Result<&'static Lib, String> {
    let lib = lib()?;
    static INIT: OnceLock<bool> = OnceLock::new();
    let ok = *INIT.get_or_init(|| unsafe {
        (lib.gdk_set_allowed_backends)(c"x11".as_ptr());
        (lib.gtk_init_check)(std::ptr::null_mut(), std::ptr::null_mut()) != 0
    });
    if ok {
        Ok(lib)
    } else {
        Err(tr!("Cannot initialize GTK", "GTK を初期化できません"))
    }
}

// ---- Signals ----

/// Connect a Rust closure to a GObject signal. `T` is the type the signal's trampoline receives.
unsafe fn connect<T>(lib: &Lib, obj: Ptr, signal: &CStr, trampoline: Ptr, data: T) {
    unsafe extern "C" fn drop_data<T>(data: Ptr, _closure: Ptr) {
        drop(unsafe { Box::from_raw(data.cast::<T>()) });
    }
    let data = Box::into_raw(Box::new(data)).cast::<c_void>();
    unsafe {
        (lib.g_signal_connect_data)(
            obj,
            signal.as_ptr(),
            trampoline,
            data,
            drop_data::<T> as *const () as Ptr,
            0,
        );
    }
}

type OnLoad = Box<dyn Fn(bool, String)>;
type OnKey = Box<dyn Fn(Key) -> bool>;
type OnPress = Box<dyn Fn()>;
type OnDrop = Rc<Dropper>;
type OnLink = Box<dyn Fn(&str, bool) -> bool>;

/// On navigation, or when receiving a file.
///
/// Navigation is left to `on_link` (the URL, and whether the user caused it); navigation it returns true for is stopped.
/// Files of kinds that cannot be shown are not received (no downloads).
unsafe extern "C" fn on_decide_policy(_view: Ptr, decision: Ptr, kind: c_int, data: Ptr) -> GBool {
    let lib = lib_unchecked();
    // WEBKIT_POLICY_DECISION_TYPE_RESPONSE = 2
    if kind == 2 {
        unsafe {
            if (lib.webkit_response_policy_decision_is_mime_type_supported)(decision) == 0 {
                (lib.webkit_policy_decision_ignore)(decision);
                return 1;
            }
        }
        return 0;
    }
    // WEBKIT_POLICY_DECISION_TYPE_NAVIGATION_ACTION = 0, NEW_WINDOW_ACTION = 1
    if kind != 0 && kind != 1 {
        return 0;
    }
    let f = unsafe { &*data.cast::<OnLink>() };
    unsafe {
        let action = (lib.webkit_navigation_policy_decision_get_navigation_action)(decision);
        if action.is_null() {
            (lib.webkit_policy_decision_ignore)(decision);
            return 1;
        }
        let req = (lib.webkit_navigation_action_get_request)(action);
        if req.is_null() {
            (lib.webkit_policy_decision_ignore)(decision);
            return 1;
        }
        let uri = (lib.webkit_uri_request_get_uri)(req);
        if uri.is_null() {
            (lib.webkit_policy_decision_ignore)(decision);
            return 1;
        }
        let user = (lib.webkit_navigation_action_is_user_gesture)(action) != 0;
        // No new windows (the destination is treated as a link)
        if f(&CStr::from_ptr(uri).to_string_lossy(), user) || kind == 1 {
            (lib.webkit_policy_decision_ignore)(decision);
            return 1;
        }
    }
    0
}

/// Proxy that dead-ends outside traffic (nothing normally listens on this port, so it fails at once).
const NO_NETWORK_PROXY: &CStr = c"http://127.0.0.1:1";

/// Make sure page contents cannot run anything or talk to the outside (viewing does nothing).
///
/// - Scripts in the page do not run (only the script wviewer injects runs)
/// - Developer tools and new windows opened by scripts are blocked
/// - http(s) traffic goes to a proxy that leads nowhere (outside images and CSS are not fetched)
unsafe fn lock_down(lib: &Lib, view: Ptr) {
    unsafe {
        let settings = (lib.webkit_web_view_get_settings)(view);
        if !settings.is_null() {
            (lib.webkit_settings_set_enable_javascript_markup)(settings, 0);
            (lib.webkit_settings_set_enable_developer_extras)(settings, 0);
            (lib.webkit_settings_set_javascript_can_open_windows_automatically)(settings, 0);
        }
        let manager = (lib.webkit_web_view_get_website_data_manager)(view);
        if !manager.is_null() {
            let proxy = (lib.webkit_network_proxy_settings_new)(
                NO_NETWORK_PROXY.as_ptr(),
                std::ptr::null(),
            );
            if !proxy.is_null() {
                // WEBKIT_NETWORK_PROXY_MODE_CUSTOM = 2
                (lib.webkit_website_data_manager_set_network_proxy_settings)(manager, 2, proxy);
                (lib.webkit_network_proxy_settings_free)(proxy);
            }
        }
    }
}

unsafe extern "C" fn on_load_changed(view: Ptr, event: c_int, data: Ptr) {
    let f = unsafe { &*data.cast::<OnLoad>() };
    let uri = unsafe { (lib_unchecked().webkit_web_view_get_uri)(view) };
    let uri = if uri.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(uri) }
            .to_string_lossy()
            .into_owned()
    };
    // WEBKIT_LOAD_FINISHED = 3
    f(event == 3, uri);
}

unsafe extern "C" fn on_key(_w: Ptr, event: *const GdkEventKey, data: Ptr) -> GBool {
    let f = unsafe { &*data.cast::<OnKey>() };
    let e = unsafe { &*event };
    let lib = lib_unchecked();
    let name = unsafe { (lib.gdk_keyval_name)(e.keyval) };
    let key = Key {
        // GDK_KEY_PRESS = 8
        pressed: e.kind == 8,
        name: if name.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(name) }
                .to_string_lossy()
                .into_owned()
        },
        text: char::from_u32(unsafe { (lib.gdk_keyval_to_unicode)(e.keyval) })
            .filter(|&c| c != '\0'),
        shift: e.state & 1 != 0,
        ctrl: e.state & (1 << 2) != 0,
        alt: e.state & (1 << 3) != 0,
    };
    f(key) as GBool
}

unsafe extern "C" fn on_button_press(_w: Ptr, _event: Ptr, data: Ptr) -> GBool {
    let f = unsafe { &*data.cast::<OnPress>() };
    f();
    0
}

/// GTK functions are only called after init(), so they are loaded.
fn lib_unchecked() -> &'static Lib {
    lib().expect("WebKitGTK is loaded")
}

/// Collect files dropped onto the WebView (same steps as wry).
///
/// GTK reports a drop on the page as drag-data-received -> drag-leave -> drag-drop.
/// Remember the received paths and hand them over on drag-drop (the page does not navigate).
struct Dropper {
    paths: RefCell<Option<Vec<PathBuf>>>,
    on_drop: Box<dyn Fn(Vec<PathBuf>)>,
}

unsafe extern "C" fn on_drag_data_received(
    _w: Ptr,
    _ctx: Ptr,
    _x: c_int,
    _y: c_int,
    data: Ptr,
    info: c_uint,
    _time: c_uint,
    user: Ptr,
) {
    // Of the types WebKit accepts, number 2 is a list of file URIs
    if info != 2 {
        return;
    }
    let d = unsafe { &*user.cast::<OnDrop>() };
    let lib = lib_unchecked();
    let mut paths = Vec::new();
    unsafe {
        let uris = (lib.gtk_selection_data_get_uris)(data);
        if uris.is_null() {
            return;
        }
        let mut p = uris;
        while !(*p).is_null() {
            let file = (lib.g_filename_from_uri)(*p, std::ptr::null_mut(), std::ptr::null_mut());
            if !file.is_null() {
                use std::os::unix::ffi::OsStrExt;
                let bytes = CStr::from_ptr(file).to_bytes();
                paths.push(PathBuf::from(std::ffi::OsStr::from_bytes(bytes)));
                (lib.g_free)(file.cast());
            }
            p = p.add(1);
        }
        (lib.g_strfreev)(uris);
    }
    *d.paths.borrow_mut() = Some(paths);
}

unsafe extern "C" fn on_drag_drop(
    _w: Ptr,
    ctx: Ptr,
    _x: c_int,
    _y: c_int,
    time: c_uint,
    user: Ptr,
) -> GBool {
    let d = unsafe { &*user.cast::<OnDrop>() };
    let Some(paths) = d.paths.borrow_mut().take() else {
        return 0;
    };
    unsafe { (lib_unchecked().gdk_drop_finish)(ctx, 1, time) };
    (d.on_drop)(paths);
    1
}

unsafe extern "C" fn on_realize(window: Ptr, gdk_window: Ptr) {
    unsafe { (lib_unchecked().gtk_widget_set_window)(window, gdk_window) };
}

/// A key that reached the WebView.
pub struct Key {
    pub pressed: bool,
    /// GDK key name ("Return", "a" and so on)
    pub name: String,
    pub text: Option<char>,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

/// WebKitGTK WebView embedded as a child of an X11 window.
pub struct WebView {
    lib: &'static Lib,
    xlib: x11_dl::xlib::Xlib,
    xdisplay: *mut x11_dl::xlib::Display,
    /// X11 window made as a child of eframe's window, carrying the WebView
    container: c_ulong,
    window: Ptr,
    view: Ptr,
}

pub struct Handlers {
    pub on_load: Box<dyn Fn(bool, String)>,
    pub on_key: Box<dyn Fn(Key) -> bool>,
    pub on_button_press: Box<dyn Fn()>,
    pub on_drop: Box<dyn Fn(Vec<PathBuf>)>,
    /// Receives the URL, and whether the user caused it, when the page tries to navigate; returns true to stop it
    pub on_link: OnLink,
}

impl WebView {
    /// Create a WebView at `bounds` (physical pixels) in `parent` (an X11 window) and open `url`.
    pub fn new(
        lib: &'static Lib,
        parent: c_ulong,
        url: &str,
        bounds: (i32, i32, u32, u32),
        h: Handlers,
    ) -> Result<WebView, String> {
        let xlib = x11_dl::xlib::Xlib::open().map_err(|e| e.to_string())?;
        let url = CString::new(url).map_err(|e| e.to_string())?;
        unsafe {
            let display = (lib.gdk_display_get_default)();
            if display.is_null() {
                return Err(tr!(
                    "Cannot open the X11 display",
                    "X11 のディスプレイを開けません"
                ));
            }
            let xdisplay = (lib.gdk_x11_display_get_xdisplay)(display).cast();
            let (x, y, w, h_) = bounds;
            let container = (xlib.XCreateSimpleWindow)(xdisplay, parent, x, y, w, h_, 0, 0, 0);
            (xlib.XMapWindow)(xdisplay, container);

            let gdk_window = (lib.gdk_x11_window_foreign_new_for_display)(display, container);
            // GTK_WINDOW_TOPLEVEL. Draws into the X11 window above
            let window = (lib.gtk_window_new)(0);
            // on_realize receives the GdkWindow as data, so pass it as is, not boxed
            (lib.g_signal_connect_data)(
                window,
                c"realize".as_ptr(),
                on_realize as *const () as Ptr,
                gdk_window,
                std::ptr::null_mut(),
                0,
            );
            (lib.gtk_widget_set_has_window)(window, 1);
            (lib.gtk_widget_realize)(window);
            // GTK_ORIENTATION_VERTICAL
            let vbox = (lib.gtk_box_new)(1, 0);
            (lib.gtk_container_add)(window, vbox);

            let view = (lib.webkit_web_view_new)();
            lock_down(lib, view);
            connect::<OnLoad>(
                lib,
                view,
                c"load-changed",
                on_load_changed as *const () as Ptr,
                h.on_load,
            );
            let on_key_shared: Rc<OnKey> = Rc::new(h.on_key);
            for sig in [c"key-press-event", c"key-release-event"] {
                let f = Rc::clone(&on_key_shared);
                connect::<OnKey>(
                    lib,
                    view,
                    sig,
                    on_key as *const () as Ptr,
                    Box::new(move |k| f(k)),
                );
            }
            connect::<OnPress>(
                lib,
                view,
                c"button-press-event",
                on_button_press as *const () as Ptr,
                h.on_button_press,
            );
            let dropper: OnDrop = Rc::new(Dropper {
                paths: RefCell::new(None),
                on_drop: h.on_drop,
            });
            connect::<OnDrop>(
                lib,
                view,
                c"drag-data-received",
                on_drag_data_received as *const () as Ptr,
                Rc::clone(&dropper),
            );
            connect::<OnDrop>(
                lib,
                view,
                c"drag-drop",
                on_drag_drop as *const () as Ptr,
                dropper,
            );
            connect::<OnLink>(
                lib,
                view,
                c"decide-policy",
                on_decide_policy as *const () as Ptr,
                h.on_link,
            );
            (lib.gtk_box_pack_start)(vbox, view, 1, 1, 0);
            (lib.webkit_web_view_load_uri)(view, url.as_ptr());
            (lib.gtk_widget_show_all)(window);

            let wv = WebView {
                lib,
                xlib,
                xdisplay,
                container,
                window,
                view,
            };
            wv.set_bounds(bounds);
            Ok(wv)
        }
    }

    pub fn load_url(&self, url: &str) {
        if let Ok(url) = CString::new(url) {
            unsafe { (self.lib.webkit_web_view_load_uri)(self.view, url.as_ptr()) };
        }
    }

    /// `bounds` is in physical pixels. GTK takes logical pixels.
    pub fn set_bounds(&self, (x, y, w, h): (i32, i32, u32, u32)) {
        unsafe {
            let scale = (self.lib.gtk_widget_get_scale_factor)(self.view).max(1);
            let (x, y, w, h) = (x / scale, y / scale, w as i32 / scale, h as i32 / scale);
            (self.lib.gtk_window_move)(self.window, x, y);
            // Also tell GTK the size it should keep; otherwise it goes back to its own idea of the
            // size (the first one) when the window is shown again or its contents ask for a resize
            (self.lib.gtk_window_resize)(self.window, w.max(1), h.max(1));
            let gdk_window = (self.lib.gtk_widget_get_window)(self.window);
            if !gdk_window.is_null() {
                (self.lib.gdk_window_resize)(gdk_window, w.max(1), h.max(1));
            }
            let mut alloc = GtkAllocation {
                x: 0,
                y: 0,
                width: w.max(1),
                height: h.max(1),
            };
            (self.lib.gtk_widget_size_allocate)(self.window, &mut alloc);
        }
    }

    pub fn set_visible(&self, visible: bool) {
        unsafe {
            if visible {
                (self.xlib.XMapWindow)(self.xdisplay, self.container);
                (self.lib.gtk_widget_show_all)(self.view);
                (self.lib.gtk_widget_queue_resize)(self.view);
                (self.lib.gtk_widget_show_all)(self.window);
            } else {
                (self.xlib.XUnmapWindow)(self.xdisplay, self.container);
                (self.lib.gtk_widget_hide)(self.view);
                (self.lib.gtk_widget_hide)(self.window);
            }
        }
    }

    /// Page zoom (1.0: normal). Kept when another page is loaded.
    pub fn set_zoom(&self, zoom: f64) {
        unsafe { (self.lib.webkit_web_view_set_zoom_level)(self.view, zoom) };
    }

    pub fn evaluate_script(&self, js: &str) {
        if let Ok(js) = CString::new(js) {
            unsafe {
                (self.lib.webkit_web_view_run_javascript)(
                    self.view,
                    js.as_ptr(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
        }
    }
}

/// Handle GTK (GLib) events in eframe's event loop without busy looping.
///
/// On every draw, do only GLib's prepare / query and hand the file descriptors and timeout to wait on
/// to a watcher thread. The watcher polls them and wakes egui when something happens.
/// check / dispatch happen at the end of the draw that wakes. Nothing happening uses no CPU.
pub mod pump {
    use super::{GPollFd, Lib, Ptr};
    use std::sync::mpsc::{Receiver, Sender, channel};

    pub struct Pump {
        lib: &'static Lib,
        ctx: Ptr,
        fds: Vec<GPollFd>,
        priority: i32,
        /// prepare / query done, check / dispatch not yet
        open: bool,
        send: Sender<(Vec<GPollFd>, i32)>,
        wake_write: i32,
    }

    impl Pump {
        pub fn new(lib: &'static Lib, wake: impl Fn() + Send + 'static) -> Self {
            let ctx = unsafe { (lib.g_main_context_default)() };
            // GTK work happens only on this thread (eframe's main thread)
            unsafe { (lib.g_main_context_acquire)(ctx) };
            let mut pipe = [0i32; 2];
            unsafe { libc::pipe2(pipe.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) };
            let (send, recv) = channel();
            let wake_read = pipe[0];
            std::thread::Builder::new()
                .name("gtk-watch".into())
                .spawn(move || watch(recv, wake_read, wake))
                .expect("thread");
            Pump {
                lib,
                ctx,
                fds: Vec::new(),
                priority: 0,
                open: false,
                send,
                wake_write: pipe[1],
            }
        }

        pub fn run(&mut self) {
            let g = self.lib;
            unsafe {
                if self.open {
                    (g.g_poll)(self.fds.as_mut_ptr(), self.fds.len() as u32, 0);
                    if (g.g_main_context_check)(
                        self.ctx,
                        self.priority,
                        self.fds.as_mut_ptr(),
                        self.fds.len() as i32,
                    ) != 0
                    {
                        (g.g_main_context_dispatch)(self.ctx);
                    }
                    self.open = false;
                }
                // Clear what has built up (stopping at a limit even if something keeps going)
                for _ in 0..64 {
                    if (g.g_main_context_iteration)(self.ctx, 0) == 0 {
                        break;
                    }
                }
                (g.g_main_context_prepare)(self.ctx, &mut self.priority);
                let mut timeout = -1;
                loop {
                    let cap = self.fds.len().max(16);
                    self.fds.resize(cap, GPollFd::default());
                    let n = (g.g_main_context_query)(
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
                    self.fds.resize(n, GPollFd::default());
                }
                self.open = true;
                // If the watcher is polling an old wait, wake it before handing over
                libc::write(self.wake_write, [0u8].as_ptr().cast(), 1);
                let _ = self.send.send((self.fds.clone(), timeout));
            }
        }
    }

    fn watch(recv: Receiver<(Vec<GPollFd>, i32)>, wake_read: i32, wake: impl Fn()) {
        let mut buf = [0u8; 64];
        while let Ok(mut next) = recv.recv() {
            while let Ok(n) = recv.try_recv() {
                next = n;
            }
            // Discard the bytes that signal a hand-over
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
                // A new wait has arrived (recv waits until it does)
                continue;
            }
            wake();
        }
    }
}
