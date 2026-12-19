//! Language of on-screen text (English or Japanese).
//!
//! English is the default. Japanese is used when the locale is Japanese (`LC_ALL`, `LC_MESSAGES`,
//! `LANG`, or the OS setting on Windows and macOS), or when the config file says
//! `language = "ja"` under `[display]`.
//!
//! Text is written in place with both languages side by side: `tr!("Not found: {name}", "見つかりません: {name}")`
//! for formatted text and `pick("Help", "ヘルプ")` for fixed text.

use std::sync::atomic::{AtomicU8, Ordering};

/// Language of on-screen text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Ja,
}

/// Language setting in the config file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    /// Follow the locale
    Auto,
    Fixed(Lang),
}

const EN: u8 = 0;
const JA: u8 = 1;

// Tests default to Japanese: most of them check Japanese text, and background threads (loading,
// search) do not see the per-thread override of `with`. English is checked with `with(Lang::En, ..)`.
static CURRENT: AtomicU8 = AtomicU8::new(if cfg!(test) { JA } else { EN });

#[cfg(test)]
thread_local! {
    static OVERRIDE: std::cell::Cell<Option<Lang>> = const { std::cell::Cell::new(None) };
}

/// The language in use.
pub fn current() -> Lang {
    #[cfg(test)]
    if let Some(lang) = OVERRIDE.with(|o| o.get()) {
        return lang;
    }
    match CURRENT.load(Ordering::Relaxed) {
        JA => Lang::Ja,
        _ => Lang::En,
    }
}

/// Whether on-screen text is Japanese.
pub fn is_ja() -> bool {
    current() == Lang::Ja
}

/// `en` or `ja`, by the language in use.
pub fn pick<T>(en: T, ja: T) -> T {
    if is_ja() { ja } else { en }
}

/// Bullet put in front of list items.
pub fn bullet() -> &'static str {
    pick("•", "・")
}

/// Set the language from the config setting. Returns whether it changed.
pub fn apply(setting: Setting) -> bool {
    let lang = match setting {
        Setting::Fixed(lang) => lang,
        Setting::Auto => from_locale(),
    };
    let new = match lang {
        Lang::En => EN,
        Lang::Ja => JA,
    };
    CURRENT.swap(new, Ordering::Relaxed) != new
}

/// Language of the locale.
fn from_locale() -> Lang {
    // The first non-empty of these decides, as in POSIX
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Some(v) = std::env::var_os(var).filter(|v| !v.is_empty()) {
            return from_tag(&v.to_string_lossy());
        }
    }
    sys_locale::get_locale()
        .map(|tag| from_tag(&tag))
        .unwrap_or(Lang::En)
}

/// `ja`, `ja_JP.UTF-8`, `ja-JP` and so on are Japanese; anything else is English.
fn from_tag(tag: &str) -> Lang {
    let tag = tag.to_ascii_lowercase();
    if tag == "ja" || tag.starts_with("ja_") || tag.starts_with("ja-") || tag.starts_with("ja.") {
        Lang::Ja
    } else {
        Lang::En
    }
}

/// Formatted text in the language in use: `tr!("English {x}", "日本語 {x}")`.
macro_rules! tr {
    ($en:literal, $ja:literal $(, $arg:expr)* $(,)?) => {
        if $crate::lang::is_ja() {
            format!($ja $(, $arg)*)
        } else {
            format!($en $(, $arg)*)
        }
    };
}

/// Run `f` with on-screen text in `lang` (tests only; affects this thread only).
#[cfg(test)]
pub fn with<R>(lang: Lang, f: impl FnOnce() -> R) -> R {
    let old = OVERRIDE.with(|o| o.replace(Some(lang)));
    let r = f();
    OVERRIDE.with(|o| o.set(old));
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_tags() {
        for tag in ["ja", "ja_JP.UTF-8", "ja-JP", "JA_jp", "ja.UTF-8"] {
            assert_eq!(from_tag(tag), Lang::Ja, "{tag}");
        }
        for tag in ["", "C", "C.UTF-8", "POSIX", "en_US.UTF-8", "jam", "de-DE"] {
            assert_eq!(from_tag(tag), Lang::En, "{tag}");
        }
    }

    #[test]
    fn pick_and_tr_follow_the_language() {
        let n = 3;
        with(Lang::Ja, || {
            assert_eq!(pick("Help", "ヘルプ"), "ヘルプ");
            assert_eq!(tr!("{n} files", "{n} ファイル"), "3 ファイル");
        });
        with(Lang::En, || {
            assert_eq!(pick("Help", "ヘルプ"), "Help");
            assert_eq!(tr!("{n} files", "{n} ファイル"), "3 files");
        });
    }
}
