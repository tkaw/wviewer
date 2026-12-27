//! Config file (TOML).
//!
//! Location: the `WVIEWER_CONFIG` environment variable, otherwise
//! `$XDG_CONFIG_HOME/wviewer/config.toml` on Linux and macOS (default `~/.config/wviewer/config.toml`),
//! `%APPDATA%\wviewer\config.toml` on Windows. Without a file everything runs with defaults.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use ratatui::style::Color;
use ratatui::symbols::border;
use ratatui_image::picker::ProtocolType;
use serde::Deserialize;

use crate::lang::pick;

use crate::app::Key;

/// Default config file, printed by `--print-config`.
pub const DEFAULT_CONFIG: &str = include_str!("default_config.toml");

/// Settings in effect.
#[derive(Debug, Clone)]
pub struct Config {
    pub keys: KeyMap,
    pub colors: Colors,
    /// Whether to start with two panes (always one pane when started with a file)
    pub dual: bool,
    /// Width of the file list in the two-pane layout (%)
    pub file_pane_percent: u16,
    /// Whether to list dot files
    pub show_hidden: bool,
    /// Tab stop width in columns
    pub tab_width: usize,
    /// Draw lines and the like in ASCII, for terminals that show East Asian ambiguous-width characters as two columns
    pub ambiguous_wide: bool,
    pub image: ImageMode,
    /// Remember the last read position of each file and show it from there next time
    pub remember_position: bool,
    /// List a file among the recent files once it has been shown for this many seconds (0: keep no history)
    pub recent_seconds: u16,
    /// Color text files whose language is known (source code, config files)
    pub syntax_highlight: bool,
    /// Language of on-screen text
    pub language: crate::lang::Setting,
    /// Brightness of the GUI window at startup (1.0: normal, 0.2: darkest)
    pub brightness: f32,
    /// PDF pages in the GUI at startup: two side by side
    pub two_pages: bool,
    /// Two pages side by side have the earlier page on the right
    pub right_to_left: bool,
    /// Two pages side by side start with the first page alone, as a cover
    pub cover_alone: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            keys: KeyMap::default(),
            colors: Colors::default(),
            dual: true,
            file_pane_percent: 30,
            show_hidden: false,
            tab_width: 8,
            ambiguous_wide: false,
            image: ImageMode::Auto,
            remember_position: true,
            recent_seconds: 10,
            syntax_highlight: true,
            language: crate::lang::Setting::Auto,
            brightness: 1.0,
            two_pages: false,
            right_to_left: false,
            cover_alone: true,
        }
    }
}

/// How images are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageMode {
    /// Ask the terminal
    Auto,
    /// Do not draw images, show only the text "[image]"
    Off,
    Force(ProtocolType),
}

#[derive(Debug, Clone)]
pub struct Colors {
    pub border: Color,
    pub border_focused: Color,
    pub directory: Color,
    /// None means reverse video
    pub selection_fg: Option<Color>,
    pub selection_bg: Option<Color>,
    pub status_fg: Color,
    pub status_bg: Color,
    pub match_fg: Color,
    pub match_bg: Color,
    /// Source code colors (in `syntax::Class` order)
    pub syntax: [Color; 9],
}

/// Config names of the source code colors (in `syntax::Class::ALL` order).
pub const SYNTAX_COLOR_NAMES: [&str; 9] = [
    "syntax_comment",
    "syntax_string",
    "syntax_constant",
    "syntax_keyword",
    "syntax_type",
    "syntax_function",
    "syntax_tag",
    "syntax_inserted",
    "syntax_deleted",
];

impl Colors {
    /// Color of the source code color class `class`.
    pub fn syntax(&self, class: crate::syntax::Class) -> Color {
        let i = crate::syntax::Class::ALL
            .iter()
            .position(|&c| c == class)
            .unwrap_or(0);
        self.syntax[i]
    }
}

impl Default for Colors {
    fn default() -> Self {
        Colors {
            border: Color::DarkGray,
            border_focused: Color::Cyan,
            directory: Color::Blue,
            selection_fg: None,
            selection_bg: None,
            status_fg: Color::Black,
            status_bg: Color::Gray,
            match_fg: Color::Black,
            match_bg: Color::Yellow,
            syntax: [
                Color::DarkGray,
                Color::Green,
                Color::Magenta,
                Color::Yellow,
                Color::Cyan,
                Color::Blue,
                Color::Blue,
                Color::Green,
                Color::Red,
            ],
        }
    }
}

/// Symbols the viewer draws itself, such as lines and the ellipsis.
#[derive(Debug, Clone, Copy)]
pub struct Glyphs {
    pub vbar: &'static str,
    pub hbar: &'static str,
    pub cross: &'static str,
    pub ellipsis: &'static str,
    pub border: border::Set<'static>,
}

const UNICODE_GLYPHS: Glyphs = Glyphs {
    vbar: "│",
    hbar: "─",
    cross: "┼",
    ellipsis: "…",
    border: border::PLAIN,
};

const ASCII_GLYPHS: Glyphs = Glyphs {
    vbar: "|",
    hbar: "-",
    cross: "+",
    ellipsis: "...",
    border: border::Set {
        top_left: "+",
        top_right: "+",
        bottom_left: "+",
        bottom_right: "+",
        vertical_left: "|",
        vertical_right: "|",
        horizontal_top: "-",
        horizontal_bottom: "-",
    },
};

impl Config {
    pub fn glyphs(&self) -> Glyphs {
        if self.ambiguous_wide {
            ASCII_GLYPHS
        } else {
            UNICODE_GLYPHS
        }
    }
}

static CONFIG: OnceLock<Config> = OnceLock::new();

/// Settings in use. Defaults before `install` (tests and so on).
pub fn get() -> &'static Config {
    CONFIG.get_or_init(Config::default)
}

/// Fix the settings once at startup.
pub fn install(config: Config) {
    let _ = CONFIG.set(config);
}

/// Location of the config file.
pub fn path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("WVIEWER_CONFIG").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    Some(default_dir()?.join("config.toml"))
}

/// The fixed folder for the config file (regardless of `WVIEWER_CONFIG`). Bookmarks are kept here too.
pub fn default_dir() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }?;
    Some(base.join("wviewer"))
}

/// Read the config file. Problems are filled in with defaults and returned as messages.
pub fn load() -> (Config, Vec<String>) {
    let Some(path) = path() else {
        return (Config::default(), Vec::new());
    };
    match crate::private::read(&path) {
        // Settings that other users can modify are not used (run with the defaults)
        Ok(text) => match crate::private::untrusted(&path) {
            Some(why) => (
                Config::default(),
                vec![tr!(
                    "Not using the config file: {why}",
                    "設定ファイルを使いません: {why}"
                )],
            ),
            None => parse(&text),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Config::default(), Vec::new()),
        Err(e) => (
            Config::default(),
            vec![tr!(
                "Cannot read the config file ({}): {e}",
                "設定ファイルを読めません（{}）: {e}",
                path.display()
            )],
        ),
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    #[serde(default)]
    display: RawDisplay,
    #[serde(default)]
    colors: HashMap<String, String>,
    #[serde(default)]
    keys: HashMap<String, OneOrMany>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDisplay {
    layout: Option<String>,
    file_pane_percent: Option<u16>,
    show_hidden: Option<bool>,
    tab_width: Option<usize>,
    ambiguous_wide: Option<bool>,
    image: Option<String>,
    remember_position: Option<bool>,
    recent_seconds: Option<u16>,
    syntax_highlight: Option<bool>,
    language: Option<String>,
    brightness: Option<u16>,
    two_pages: Option<bool>,
    right_to_left: Option<bool>,
    cover_alone: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

/// Parse the contents of a config file.
pub fn parse(text: &str) -> (Config, Vec<String>) {
    let mut config = Config::default();
    let mut warnings = Vec::new();
    let raw: RawConfig = match toml::from_str(text) {
        Ok(raw) => raw,
        Err(e) => {
            let msg = e.message().to_owned();
            let at = e
                .span()
                .map(|s| {
                    tr!(
                        "line {}: ",
                        "{}行目: ",
                        text[..s.start].lines().count().max(1)
                    )
                })
                .unwrap_or_default();
            warnings.push(tr!(
                "Error in the config file ({at}{msg}). Started with the defaults",
                "設定ファイルの誤り（{at}{msg}）。既定値で起動しました"
            ));
            return (config, warnings);
        }
    };

    let d = raw.display;
    match d.layout.as_deref() {
        None => {}
        Some("dual") => config.dual = true,
        Some("single") => config.dual = false,
        Some(other) => warnings.push(tr!(
            "layout must be dual or single: {other}",
            "layout は dual か single です: {other}"
        )),
    }
    if let Some(p) = d.file_pane_percent {
        config.file_pane_percent = p.clamp(10, 90);
    }
    if let Some(v) = d.show_hidden {
        config.show_hidden = v;
    }
    if let Some(v) = d.tab_width {
        config.tab_width = v.clamp(1, 16);
    }
    if let Some(v) = d.ambiguous_wide {
        config.ambiguous_wide = v;
    }
    if let Some(v) = d.remember_position {
        config.remember_position = v;
    }
    if let Some(v) = d.recent_seconds {
        config.recent_seconds = v.min(3600);
    }
    if let Some(v) = d.syntax_highlight {
        config.syntax_highlight = v;
    }
    if let Some(v) = d.brightness {
        config.brightness = f32::from(v.clamp(20, 100)) / 100.0;
    }
    if let Some(v) = d.two_pages {
        config.two_pages = v;
    }
    if let Some(v) = d.right_to_left {
        config.right_to_left = v;
    }
    if let Some(v) = d.cover_alone {
        config.cover_alone = v;
    }
    match d.language.as_deref() {
        None | Some("auto") => {}
        Some("en") => config.language = crate::lang::Setting::Fixed(crate::lang::Lang::En),
        Some("ja") => config.language = crate::lang::Setting::Fixed(crate::lang::Lang::Ja),
        Some(other) => warnings.push(tr!(
            "language must be auto, en or ja: {other}",
            "language は auto・en・ja のどれかです: {other}"
        )),
    }
    if let Some(v) = d.image {
        match parse_image_mode(&v) {
            Some(mode) => config.image = mode,
            None => warnings.push(tr!(
                "Unknown image value: {v}",
                "image の値が分かりません: {v}"
            )),
        }
    }

    for (name, value) in &raw.colors {
        let parsed = if value.eq_ignore_ascii_case("reverse") || value.eq_ignore_ascii_case("none")
        {
            Ok(None)
        } else {
            value.parse::<Color>().map(Some)
        };
        let Ok(color) = parsed else {
            warnings.push(tr!(
                "Unknown color name: {name} = {value}",
                "色の名前が分かりません: {name} = {value}"
            ));
            continue;
        };
        let c = &mut config.colors;
        let slot = match name.as_str() {
            "selection_fg" => {
                c.selection_fg = color;
                continue;
            }
            "selection_bg" => {
                c.selection_bg = color;
                continue;
            }
            "border" => &mut c.border,
            "border_focused" => &mut c.border_focused,
            "directory" => &mut c.directory,
            "status_fg" => &mut c.status_fg,
            "status_bg" => &mut c.status_bg,
            "match_fg" => &mut c.match_fg,
            "match_bg" => &mut c.match_bg,
            _ if SYNTAX_COLOR_NAMES.contains(&name.as_str()) => {
                let i = SYNTAX_COLOR_NAMES
                    .iter()
                    .position(|n| n == name)
                    .unwrap_or(0);
                &mut c.syntax[i]
            }
            _ => {
                warnings.push(tr!(
                    "Unknown color item: {name}",
                    "知らない色の項目です: {name}"
                ));
                continue;
            }
        };
        match color {
            Some(color) => *slot = color,
            None => warnings.push(tr!(
                "{name} cannot be reverse",
                "{name} に reverse は使えません"
            )),
        }
    }

    for (name, value) in &raw.keys {
        let Some(action) = action_from_name(name) else {
            warnings.push(tr!(
                "Unknown action name: {name}",
                "知らない操作の名前です: {name}"
            ));
            continue;
        };
        let specs = match value {
            OneOrMany::One(s) => vec![s.clone()],
            OneOrMany::Many(v) => v.clone(),
        };
        let mut bindings = Vec::new();
        for spec in specs {
            match KeyBinding::parse(&spec) {
                Some(b) => bindings.push(b),
                None => warnings.push(tr!(
                    "Cannot read the key: {name} = \"{spec}\"",
                    "キーの書き方が分かりません: {name} = \"{spec}\""
                )),
            }
        }
        config.keys.bind(action, bindings);
    }
    (config, warnings)
}

fn parse_image_mode(v: &str) -> Option<ImageMode> {
    Some(match v.to_ascii_lowercase().as_str() {
        "auto" => ImageMode::Auto,
        "off" | "none" => ImageMode::Off,
        "kitty" => ImageMode::Force(ProtocolType::Kitty),
        "sixel" => ImageMode::Force(ProtocolType::Sixel),
        "iterm2" | "iterm" => ImageMode::Force(ProtocolType::Iterm2),
        "blocks" | "halfblocks" => ImageMode::Force(ProtocolType::Halfblocks),
        _ => return None,
    })
}

/// Action names used in the config file.
pub(crate) const ACTIONS: &[(&str, Key)] = &[
    ("quit", Key::Quit),
    ("up", Key::Up),
    ("down", Key::Down),
    ("page_up", Key::PageUp),
    ("page_down", Key::PageDown),
    ("top", Key::Top),
    ("bottom", Key::Bottom),
    ("enter", Key::Enter),
    ("back", Key::Back),
    ("switch_focus", Key::SwitchFocus),
    ("toggle_layout", Key::ToggleLayout),
    ("search", Key::SearchStart),
    ("search_next", Key::SearchNext),
    ("search_prev", Key::SearchPrev),
    ("grep", Key::Grep),
    ("next_page", Key::NextPage),
    ("prev_page", Key::PrevPage),
    ("scroll_left", Key::ScrollLeft),
    ("scroll_right", Key::ScrollRight),
    ("image_protocol", Key::CycleImageProtocol),
    ("rotate_right", Key::RotateRight),
    ("rotate_left", Key::RotateLeft),
    ("help", Key::Help),
    ("recent", Key::Recent),
    ("bookmarks", Key::Bookmarks),
    ("add_bookmark", Key::AddBookmark),
    ("bookmark_1", Key::GoBookmark(1)),
    ("bookmark_2", Key::GoBookmark(2)),
    ("bookmark_3", Key::GoBookmark(3)),
    ("bookmark_4", Key::GoBookmark(4)),
    ("bookmark_5", Key::GoBookmark(5)),
    ("bookmark_6", Key::GoBookmark(6)),
    ("bookmark_7", Key::GoBookmark(7)),
    ("bookmark_8", Key::GoBookmark(8)),
    ("bookmark_9", Key::GoBookmark(9)),
];

fn action_from_name(name: &str) -> Option<Key> {
    ACTIONS.iter().find(|(n, _)| *n == name).map(|&(_, k)| k)
}

/// One key (with modifiers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyBinding {
    pub code: KeyCode,
    pub mods: KeyModifiers,
}

impl KeyBinding {
    /// Normalize a pressed key for comparison. Shift on character keys shows in the character itself, so drop it.
    pub fn new(code: KeyCode, mods: KeyModifiers) -> Self {
        let mut mods = mods & (KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT);
        let code = match code {
            KeyCode::BackTab => {
                mods.remove(KeyModifiers::SHIFT);
                KeyCode::BackTab
            }
            KeyCode::Char(c) => {
                mods.remove(KeyModifiers::SHIFT);
                KeyCode::Char(c)
            }
            other => other,
        };
        KeyBinding { code, mods }
    }

    /// Parse `"q"`, `"Esc"`, `"C-f"` (Ctrl+F), `"A-x"` (Alt+X), `"F1"` and so on.
    pub fn parse(spec: &str) -> Option<Self> {
        let mut mods = KeyModifiers::NONE;
        let mut rest = spec;
        loop {
            let lower = rest.to_ascii_lowercase();
            let prefix = [
                "c-", "ctrl-", "ctrl+", "a-", "alt-", "alt+", "m-", "s-", "shift-", "shift+",
            ]
            .into_iter()
            .find(|p| lower.starts_with(p) && rest.len() > p.len());
            let Some(p) = prefix else { break };
            mods |= match p.as_bytes()[0] {
                b'c' => KeyModifiers::CONTROL,
                b's' => KeyModifiers::SHIFT,
                _ => KeyModifiers::ALT,
            };
            rest = &rest[p.len()..];
        }
        let mut chars = rest.chars();
        let code = match (chars.next(), chars.next()) {
            (Some(c), None) => {
                if mods.contains(KeyModifiers::CONTROL) || mods.contains(KeyModifiers::ALT) {
                    KeyCode::Char(c.to_ascii_lowercase())
                } else if mods.contains(KeyModifiers::SHIFT) {
                    KeyCode::Char(c.to_ascii_uppercase())
                } else {
                    KeyCode::Char(c)
                }
            }
            _ => match rest.to_ascii_lowercase().as_str() {
                "esc" | "escape" => KeyCode::Esc,
                "enter" | "return" => KeyCode::Enter,
                "tab" => KeyCode::Tab,
                "backtab" => KeyCode::BackTab,
                "space" => KeyCode::Char(' '),
                "backspace" | "bs" => KeyCode::Backspace,
                "delete" | "del" => KeyCode::Delete,
                "insert" | "ins" => KeyCode::Insert,
                "up" => KeyCode::Up,
                "down" => KeyCode::Down,
                "left" => KeyCode::Left,
                "right" => KeyCode::Right,
                "pageup" | "pgup" => KeyCode::PageUp,
                "pagedown" | "pgdn" => KeyCode::PageDown,
                "home" => KeyCode::Home,
                "end" => KeyCode::End,
                f if f.starts_with('f') => {
                    KeyCode::F(f[1..].parse().ok().filter(|n| (1..=24).contains(n))?)
                }
                _ => return None,
            },
        };
        if code == KeyCode::Tab && mods.contains(KeyModifiers::SHIFT) {
            return Some(KeyBinding::new(KeyCode::BackTab, mods));
        }
        Some(KeyBinding::new(code, mods))
    }

    /// Short form shown in the help.
    pub fn label(&self) -> String {
        let mut s = String::new();
        if self.mods.contains(KeyModifiers::CONTROL) {
            s.push_str("C-");
        }
        if self.mods.contains(KeyModifiers::ALT) {
            s.push_str("A-");
        }
        if self.mods.contains(KeyModifiers::SHIFT) {
            s.push_str("S-");
        }
        match self.code {
            KeyCode::Char(' ') => s.push_str("Space"),
            KeyCode::Char(c) => s.push(c),
            KeyCode::F(n) => s.push_str(&format!("F{n}")),
            KeyCode::PageUp => s.push_str("PgUp"),
            KeyCode::PageDown => s.push_str("PgDn"),
            other => s.push_str(&format!("{other:?}")),
        }
        s
    }
}

/// Table of keys and actions.
#[derive(Debug, Clone)]
pub struct KeyMap {
    /// Keys of each action (order kept, as the help shows it)
    bindings: Vec<(Key, Vec<KeyBinding>)>,
}

impl Default for KeyMap {
    fn default() -> Self {
        let defaults: &[(Key, &[&str])] = &[
            (Key::Quit, &["q", "Esc"]),
            (Key::Up, &["k", "Up"]),
            (Key::Down, &["j", "Down"]),
            (Key::PageUp, &["PageUp"]),
            (Key::PageDown, &["Space", "PageDown"]),
            (Key::Top, &["g", "Home"]),
            (Key::Bottom, &["G", "End"]),
            (Key::Enter, &["Enter", "l", "Right"]),
            (Key::Back, &["Backspace", "h", "Left"]),
            (Key::SwitchFocus, &["Tab"]),
            (Key::ToggleLayout, &["v"]),
            (Key::SearchStart, &["/"]),
            (Key::SearchNext, &["n"]),
            (Key::SearchPrev, &["N"]),
            (Key::Grep, &["F"]),
            (Key::NextPage, &["]"]),
            (Key::PrevPage, &["["]),
            (Key::ScrollLeft, &["<", "H"]),
            (Key::ScrollRight, &[">", "L"]),
            (Key::CycleImageProtocol, &["i"]),
            (Key::RotateRight, &["r"]),
            (Key::RotateLeft, &["R"]),
            (Key::Help, &["?", "F1"]),
            (Key::Recent, &["o"]),
            (Key::Bookmarks, &["b"]),
            (Key::AddBookmark, &["B"]),
            (Key::GoBookmark(1), &["1"]),
            (Key::GoBookmark(2), &["2"]),
            (Key::GoBookmark(3), &["3"]),
            (Key::GoBookmark(4), &["4"]),
            (Key::GoBookmark(5), &["5"]),
            (Key::GoBookmark(6), &["6"]),
            (Key::GoBookmark(7), &["7"]),
            (Key::GoBookmark(8), &["8"]),
            (Key::GoBookmark(9), &["9"]),
        ];
        KeyMap {
            bindings: defaults
                .iter()
                .map(|(k, specs)| {
                    let keys = specs
                        .iter()
                        .map(|s| KeyBinding::parse(s).unwrap())
                        .collect();
                    (*k, keys)
                })
                .collect(),
        }
    }
}

impl KeyMap {
    /// Replace the keys of an action. If one of the keys is on another action, take it off that one.
    pub fn bind(&mut self, action: Key, keys: Vec<KeyBinding>) {
        for (a, list) in &mut self.bindings {
            if *a != action {
                list.retain(|b| !keys.contains(b));
            }
        }
        match self.bindings.iter_mut().find(|(a, _)| *a == action) {
            Some((_, list)) => *list = keys,
            None => self.bindings.push((action, keys)),
        }
    }

    pub fn lookup(&self, code: KeyCode, mods: KeyModifiers) -> Option<Key> {
        let pressed = KeyBinding::new(code, mods);
        self.bindings
            .iter()
            .find(|(_, keys)| keys.contains(&pressed))
            .map(|(a, _)| *a)
    }

    /// The first key bound to an action, as text. None if it has none.
    pub fn label(&self, action: Key) -> Option<String> {
        self.bindings
            .iter()
            .find(|(a, _)| *a == action)
            .and_then(|(_, keys)| keys.first())
            .map(KeyBinding::label)
    }

    /// All keys bound to an action, as text (for the help screen).
    pub fn labels(&self, action: Key) -> Vec<String> {
        self.bindings
            .iter()
            .find(|(a, _)| *a == action)
            .map(|(_, keys)| keys.iter().map(KeyBinding::label).collect())
            .unwrap_or_default()
    }

    /// Key hints shown on the status line.
    pub fn help(&self) -> String {
        let items: &[(&[Key], &str)] = &[
            (&[Key::Help], pick("help", "ヘルプ")),
            (&[Key::Quit], pick("quit", "終了")),
            (&[Key::SwitchFocus], pick("pane", "左右")),
            (&[Key::ToggleLayout], pick("layout", "1/2画面")),
            (&[Key::SearchStart], pick("search", "検索")),
            (
                &[Key::SearchNext, Key::SearchPrev],
                pick("next/prev", "次/前"),
            ),
            (&[Key::Grep], pick("grep", "全体検索")),
            (&[Key::Bookmarks], pick("bookmarks", "ブックマーク")),
            (&[Key::Recent], pick("recent", "最近")),
            (&[Key::PrevPage, Key::NextPage], pick("page", "ページ")),
            (&[Key::ScrollLeft, Key::ScrollRight], pick("side", "横")),
        ];
        items
            .iter()
            .filter_map(|(actions, text)| {
                let labels: Option<Vec<String>> = actions.iter().map(|a| self.label(*a)).collect();
                labels.map(|l| format!("{}:{text}", l.join("/")))
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_file_matches_defaults() {
        let (config, warnings) = parse(DEFAULT_CONFIG);
        assert!(warnings.is_empty(), "{warnings:?}");
        let d = Config::default();
        assert_eq!(config.dual, d.dual);
        assert_eq!(config.file_pane_percent, d.file_pane_percent);
        assert_eq!(config.tab_width, d.tab_width);
        assert_eq!(config.image, d.image);
        assert_eq!(config.colors.border_focused, d.colors.border_focused);
        assert_eq!(config.colors.syntax, d.colors.syntax);
        assert_eq!(config.syntax_highlight, d.syntax_highlight);
        assert_eq!(config.brightness, d.brightness);
        assert_eq!(config.recent_seconds, d.recent_seconds);
        assert_eq!(config.two_pages, d.two_pages);
        assert_eq!(config.right_to_left, d.right_to_left);
        assert_eq!(config.cover_alone, d.cover_alone);
        assert_eq!(config.keys.help(), d.keys.help());
        assert_eq!(
            config.keys.bindings.len(),
            d.keys.bindings.len(),
            "既定の設定ファイルに全操作を書く"
        );
        for (action, keys) in &d.keys.bindings {
            let (_, got) = config
                .keys
                .bindings
                .iter()
                .find(|(a, _)| a == action)
                .unwrap();
            assert_eq!(got, keys, "{action:?}");
        }
    }

    #[test]
    fn two_page_view_can_be_set() {
        let (c, warnings) =
            parse("[display]\ntwo_pages = true\nright_to_left = true\ncover_alone = false");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(c.two_pages && c.right_to_left && !c.cover_alone);
    }

    #[test]
    fn brightness_is_a_percentage_kept_between_20_and_100() {
        let level = |text| parse(text).0.brightness;
        assert_eq!(level("[display]\nbrightness = 80"), 0.8);
        assert_eq!(level("[display]\nbrightness = 5"), 0.2);
        assert_eq!(level("[display]\nbrightness = 150"), 1.0);
        assert_eq!(level(""), 1.0);
    }

    #[test]
    fn recent_files_time_can_be_set_or_turned_off() {
        let seconds = |text| parse(text).0.recent_seconds;
        assert_eq!(seconds("[display]\nrecent_seconds = 0"), 0);
        assert_eq!(seconds("[display]\nrecent_seconds = 30"), 30);
        assert_eq!(seconds("[display]\nrecent_seconds = 60000"), 3600);
    }

    #[test]
    fn default_help_text() {
        assert_eq!(
            KeyMap::default().help(),
            "?:ヘルプ q:終了 Tab:左右 v:1/2画面 /:検索 n/N:次/前 F:全体検索 b:ブックマーク o:最近 [/]:ページ </>:横"
        );
        assert_eq!(
            crate::lang::with(crate::lang::Lang::En, || KeyMap::default().help()),
            "?:help q:quit Tab:pane v:layout /:search n/N:next/prev F:grep b:bookmarks o:recent [/]:page </>:side"
        );
    }

    #[test]
    fn language_setting() {
        use crate::lang::{Lang, Setting};
        assert_eq!(parse("").0.language, Setting::Auto);
        assert_eq!(
            parse("[display]\nlanguage = \"auto\"").0.language,
            Setting::Auto
        );
        assert_eq!(
            parse("[display]\nlanguage = \"en\"").0.language,
            Setting::Fixed(Lang::En)
        );
        assert_eq!(
            parse("[display]\nlanguage = \"ja\"").0.language,
            Setting::Fixed(Lang::Ja)
        );
        let (config, warnings) = crate::lang::with(Lang::En, || {
            parse("[display]\nlanguage = \"fr\"\nlayout = \"wide\"")
        });
        assert_eq!(config.language, Setting::Auto);
        assert!(
            warnings.contains(&"layout must be dual or single: wide".to_owned()),
            "{warnings:?}"
        );
        assert!(
            warnings.contains(&"language must be auto, en or ja: fr".to_owned()),
            "{warnings:?}"
        );
    }

    #[test]
    fn parses_key_specs() {
        let k = |s| KeyBinding::parse(s).unwrap();
        assert_eq!(
            k("q"),
            KeyBinding::new(KeyCode::Char('q'), KeyModifiers::NONE)
        );
        assert_eq!(
            k("G"),
            KeyBinding::new(KeyCode::Char('G'), KeyModifiers::SHIFT)
        );
        assert_eq!(
            k("C-f"),
            KeyBinding::new(KeyCode::Char('f'), KeyModifiers::CONTROL)
        );
        assert_eq!(k("Ctrl+F"), k("C-f"));
        assert_eq!(k("A-x").mods, KeyModifiers::ALT);
        assert_eq!(k("S-Tab").code, KeyCode::BackTab);
        assert_eq!(k("space").code, KeyCode::Char(' '));
        assert_eq!(k("F5").code, KeyCode::F(5));
        assert_eq!(k("-").code, KeyCode::Char('-'));
        assert_eq!(k("C--").code, KeyCode::Char('-'));
        assert!(KeyBinding::parse("Hyper-x").is_none());
        assert!(KeyBinding::parse("F99").is_none());
    }

    #[test]
    fn user_keys_replace_defaults_and_steal_conflicts() {
        let (config, warnings) = parse(
            r#"
            [keys]
            down = ["j", "C-n"]
            quit = "x"
            toggle_layout = "q"
            bogus = "z"
            up = "Hyper-k"
            "#,
        );
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        let k = &config.keys;
        let none = KeyModifiers::NONE;
        assert_eq!(
            k.lookup(KeyCode::Char('n'), KeyModifiers::CONTROL),
            Some(Key::Down)
        );
        assert_eq!(k.lookup(KeyCode::Down, none), None);
        assert_eq!(k.lookup(KeyCode::Char('x'), none), Some(Key::Quit));
        assert_eq!(k.lookup(KeyCode::Char('q'), none), Some(Key::ToggleLayout));
        assert_eq!(k.lookup(KeyCode::Esc, none), None);
        // Upper-case letters that arrive with Shift match as they are
        assert_eq!(
            k.lookup(KeyCode::Char('G'), KeyModifiers::SHIFT),
            Some(Key::Bottom)
        );
        assert!(k.help().starts_with("?:ヘルプ x:終了 Tab:左右 q:1/2画面"));
    }

    #[test]
    fn display_and_colors() {
        let (config, warnings) = parse(
            r##"
            [display]
            layout = "single"
            file_pane_percent = 150
            tab_width = 4
            ambiguous_wide = true
            image = "off"
            syntax_highlight = false

            [colors]
            syntax_keyword = "light red"
            border_focused = "#ff8800"
            directory = "light green"
            selection_bg = "blue"
            match_bg = "nope"
            "##,
        );
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(!config.dual);
        assert_eq!(config.file_pane_percent, 90);
        assert_eq!(config.tab_width, 4);
        assert_eq!(config.image, ImageMode::Off);
        assert_eq!(config.glyphs().vbar, "|");
        assert_eq!(config.colors.border_focused, Color::Rgb(0xff, 0x88, 0));
        assert_eq!(config.colors.directory, Color::LightGreen);
        assert_eq!(config.colors.selection_bg, Some(Color::Blue));
        assert_eq!(config.colors.match_bg, Color::Yellow);
        assert!(!config.syntax_highlight);
        assert_eq!(
            config.colors.syntax(crate::syntax::Class::Keyword),
            Color::LightRed
        );
    }

    #[test]
    fn syntax_errors_fall_back_to_defaults() {
        let (config, warnings) = parse("[display]\nlayout = \n");
        assert!(config.dual);
        assert!(warnings[0].contains("2行目"), "{warnings:?}");
        let (_, warnings) = parse("[display]\ntypo = 1\n");
        assert_eq!(warnings.len(), 1);
    }
}
