//! Folder bookmarks, saved in a small TOML file that can be edited by hand (same form as wfiler's bookmark.rs).
//!
//! ```toml
//! [[bookmark]]
//! name = "Papers"        # Optional. The path is shown if there is none
//! path = "~/docs"        # Absolute path, or a path starting with ~ (home)
//!
//! [[bookmark]]
//! path = 'D:\Books'
//! ```
//!
//! The order in the file is the order of the list; the first nine can be reached with the keys 1-9.
//! The file is rewritten on every change made in wviewer (comments are not kept). Before a change and when the list
//! is opened, the file is read again if it changed on disk, so hand edits and writes by other wviewer instances are not overwritten.
//! While the file cannot be read (a typo and so on), the list keeps its earlier contents and nothing is saved (hand edits are not lost).
//!
//! It lives in the same folder as the config file (`~/.config/wviewer/bookmarks.toml`,
//! Windows: `%APPDATA%\wviewer\bookmarks.toml`). The `WVIEWER_BOOKMARKS` environment variable can name it directly.
//! It is written readable and writable by the owner only (0600), and reads are size-limited (`crate::private`).
//! As with the config file, it is not used if other users can modify it (they could point bookmarks elsewhere).
//! Control characters are removed from names (so they cannot control the terminal).

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Deserialize;

/// Number of bookmarks the file may hold.
pub const MAX_BOOKMARKS: usize = 1000;
/// Names are cut to this many characters.
pub const MAX_NAME_CHARS: usize = 100;

const HEADER: &str = "\
# wviewer のブックマーク。手で編集できます（wviewer で変更すると書き直され、
# コメントは残りません）。ここでの順が一覧の順で、先頭 9 件は数字キー 1〜9
# で移動できます。path は絶対パスか ~（ホーム）で始まるパス、name は省略可。
# wviewer bookmarks. You can edit this file by hand. wviewer rewrites it when
# bookmarks are added, renamed, moved or removed, so comments are not kept.
# The order here is the order of the list; the first nine are on the keys
# 1 to 9. path: absolute, or starting with ~ (your home folder).
# name: optional, shown instead of the path.
";

/// One bookmarked folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub path: PathBuf,
    /// Name shown in place of the path, if any
    pub name: Option<String>,
    /// The string as written in the file when it started with `~` (so saving does not expand it)
    written: Option<String>,
}

impl Bookmark {
    pub fn new(path: impl Into<PathBuf>, name: Option<&str>) -> Self {
        Bookmark {
            path: path.into(),
            name: name.and_then(clean_name),
            written: None,
        }
    }

    /// The name, or the path if there is none.
    pub fn label(&self) -> String {
        match &self.name {
            Some(n) => n.clone(),
            None => self.path.display().to_string(),
        }
    }
}

/// The name in the form it is saved: control characters removed, surrounding spaces trimmed, cut to `MAX_NAME_CHARS` characters.
/// None if empty.
pub fn clean_name(name: &str) -> Option<String> {
    let s: String = name.chars().filter(|c| !c.is_control()).collect();
    let s: String = s.trim().chars().take(MAX_NAME_CHARS).collect();
    let s = s.trim_end().to_string();
    (!s.is_empty()).then_some(s)
}

/// List of bookmarks (in list order).
#[derive(Debug, Clone, Default)]
pub struct Bookmarks {
    items: Vec<Bookmark>,
    /// Where to save (None: kept only while running)
    file: Option<PathBuf>,
    /// Home folder used to expand `~`
    home: Option<PathBuf>,
    /// Size and modification time of the file when last read or written
    stamp: Option<(u64, Option<SystemTime>)>,
    /// Why the file cannot be used. Nothing is saved meanwhile
    problem: Option<String>,
}

impl Bookmarks {
    /// Read from the default location. Nothing is saved in tests.
    pub fn load_default() -> Bookmarks {
        if cfg!(test) {
            return Bookmarks::default();
        }
        match file_path() {
            Some(f) => Bookmarks::load(f, home_dir()),
            None => Bookmarks::default(),
        }
    }

    /// Read from `file` (empty if missing) and save there from then on. `home` is used for a leading `~`.
    /// If it cannot be read, start empty and do not save until fixed (`problem` tells why).
    pub fn load(file: impl Into<PathBuf>, home: Option<PathBuf>) -> Bookmarks {
        let mut b = Bookmarks {
            file: Some(file.into()),
            home,
            ..Bookmarks::default()
        };
        b.reload_if_changed();
        b
    }

    pub fn items(&self) -> &[Bookmark] {
        &self.items
    }

    /// The `n`th (counting from 1).
    pub fn nth(&self, n: usize) -> Option<&Bookmark> {
        n.checked_sub(1).and_then(|i| self.items.get(i))
    }

    /// Position of `dir` (counting from 1).
    pub fn number_of(&self, dir: &Path) -> Option<usize> {
        self.items.iter().position(|b| b.path == dir).map(|i| i + 1)
    }

    /// Why the file cannot be used. Changes are refused until it is fixed.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// Read the file again if it changed since it was last read or written. Returns whether anything changed.
    pub fn reload_if_changed(&mut self) -> bool {
        let Some(file) = self.file.clone() else {
            return false;
        };
        let stamp = match std::fs::metadata(&file) {
            Ok(m) => Some((m.len(), m.modified().ok())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => {
                return self.set_problem(tr!(
                    "Cannot read the bookmarks: {e}",
                    "ブックマークを読めません: {e}"
                ));
            }
        };
        // Fixing the owner or permissions does not change the size or time, so check every time while the file is unusable
        if stamp.is_some() && stamp == self.stamp && self.problem.is_none() {
            return false;
        }
        let Some(_) = stamp else {
            // No file: removed by hand (emptied), or not saved yet
            let changed = self.stamp.is_some() || self.problem.is_some();
            if self.stamp.is_some() {
                self.items.clear();
            }
            self.stamp = None;
            self.problem = None;
            return changed;
        };
        self.stamp = stamp;
        let parsed = match crate::private::read(&file) {
            Ok(text) => match crate::private::untrusted(&file) {
                Some(why) => Err(tr!(
                    "Not using the bookmarks: {why}",
                    "ブックマークを使いません: {why}"
                )),
                None => parse(&text, self.home.as_deref()).map_err(|e| {
                    tr!(
                        "Error in the bookmarks file ({e})",
                        "ブックマークのファイルの誤り（{e}）"
                    )
                }),
            },
            // Removed just now: same as missing
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(tr!(
                "Cannot read the bookmarks: {e}",
                "ブックマークを読めません: {e}"
            )),
        };
        match parsed {
            Ok(items) => {
                let changed = items != self.items || self.problem.is_some();
                self.items = items;
                self.problem = None;
                changed
            }
            Err(e) => self.set_problem(e),
        }
    }

    fn set_problem(&mut self, e: String) -> bool {
        let changed = self.problem.as_ref() != Some(&e);
        self.problem = Some(e);
        changed
    }

    /// Take in outside changes, and refuse if the file is unusable.
    fn prepare(&mut self) -> io::Result<()> {
        self.reload_if_changed();
        match &self.problem {
            Some(p) => Err(io::Error::new(io::ErrorKind::InvalidData, p.clone())),
            None => Ok(()),
        }
    }

    /// Add `dir` at the end and save. false if it is already there (nothing changes).
    pub fn add(&mut self, dir: &Path, name: Option<&str>) -> io::Result<bool> {
        self.prepare()?;
        if self.number_of(dir).is_some() {
            return Ok(false);
        }
        if !dir.is_absolute() || dir.to_str().is_none_or(|s| s.contains(char::is_control)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                tr!(
                    "{} cannot be bookmarked",
                    "{} はブックマークできません",
                    dir.display()
                ),
            ));
        }
        if self.items.len() >= MAX_BOOKMARKS {
            return Err(io::Error::other(tr!(
                "Too many bookmarks (up to {MAX_BOOKMARKS})",
                "ブックマークが多すぎます（{MAX_BOOKMARKS} 件まで）"
            )));
        }
        self.items.push(Bookmark::new(dir, name));
        self.save().map(|_| true)
    }

    /// Remove `dir` from the list and save (the folder itself is not touched). Returns whether it was there.
    pub fn remove(&mut self, dir: &Path) -> io::Result<bool> {
        self.prepare()?;
        let before = self.items.len();
        self.items.retain(|b| b.path != dir);
        if self.items.len() == before {
            return Ok(false);
        }
        self.save().map(|_| true)
    }

    /// Rename `dir` and save (None or only spaces means no name). Returns whether it is bookmarked.
    pub fn rename(&mut self, dir: &Path, name: Option<&str>) -> io::Result<bool> {
        self.prepare()?;
        let Some(b) = self.items.iter_mut().find(|b| b.path == dir) else {
            return Ok(false);
        };
        let name = name.and_then(clean_name);
        if b.name == name {
            return Ok(true);
        }
        b.name = name;
        self.save().map(|_| true)
    }

    /// Move `dir` up one (`up`) or down one and save. Returns its new number (from 1).
    /// None if it is not bookmarked or is already at that end.
    pub fn move_one(&mut self, dir: &Path, up: bool) -> io::Result<Option<usize>> {
        self.prepare()?;
        let Some(i) = self.items.iter().position(|b| b.path == dir) else {
            return Ok(None);
        };
        let j = if up {
            match i.checked_sub(1) {
                Some(j) => j,
                None => return Ok(None),
            }
        } else if i + 1 < self.items.len() {
            i + 1
        } else {
            return Ok(None);
        };
        self.items.swap(i, j);
        self.save().map(|_| Some(j + 1))
    }

    /// Write the list to the file (not while there is nowhere to save or the file is unusable).
    fn save(&mut self) -> io::Result<()> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        if let Some(p) = &self.problem {
            return Err(io::Error::new(io::ErrorKind::InvalidData, p.clone()));
        }
        crate::private::write(file, &to_toml(&self.items))?;
        self.stamp = std::fs::metadata(file)
            .ok()
            .map(|m| (m.len(), m.modified().ok()));
        Ok(())
    }
}

/// Default location: bookmarks.toml in the same folder as the config file.
/// Even when `WVIEWER_CONFIG` moves the config file elsewhere, bookmarks stay in the fixed folder
/// (as in wfiler: trying another config file does not change the bookmarks).
pub fn file_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("WVIEWER_BOOKMARKS").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    Some(crate::config::default_dir()?.join("bookmarks.toml"))
}

fn home_dir() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var)
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    #[serde(default)]
    bookmark: Vec<RawBookmark>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBookmark {
    path: String,
    #[serde(default)]
    name: Option<String>,
}

fn parse(text: &str, home: Option<&Path>) -> Result<Vec<Bookmark>, String> {
    let raw: RawFile = toml::from_str(text).map_err(|e| {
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
        format!("{at}{}", e.message())
    })?;
    if raw.bookmark.len() > MAX_BOOKMARKS {
        return Err(tr!(
            "More than {MAX_BOOKMARKS} entries",
            "{MAX_BOOKMARKS} 件より多くあります"
        ));
    }
    let mut out: Vec<Bookmark> = Vec::new();
    for (i, rb) in raw.bookmark.into_iter().enumerate() {
        let n = i + 1;
        if rb.path.contains(char::is_control) {
            return Err(tr!(
                "Entry {n}: the path has control characters",
                "{n} 件目: パスに制御文字があります"
            ));
        }
        let (path, written) = match expand_home(&rb.path, home) {
            Some(p) => (p, Some(rb.path.clone())),
            None => (PathBuf::from(&rb.path), None),
        };
        if !path.is_absolute() {
            return Err(tr!(
                "Entry {n}: {:?} is not an absolute path (start with /, a drive such as C:\\, or ~)",
                "{n} 件目: {:?} は絶対パスではありません（/、C:\\ のようなドライブ、~ のどれかで始めます）",
                rb.path
            ));
        }
        if out.iter().any(|b| b.path == path) {
            continue;
        }
        out.push(Bookmark {
            path,
            name: rb.name.as_deref().and_then(clean_name),
            written,
        });
    }
    Ok(out)
}

/// `~` and `~/x` (also `~\x` on Windows) under `home`. None otherwise.
fn expand_home(s: &str, home: Option<&Path>) -> Option<PathBuf> {
    let rest = s.strip_prefix('~')?;
    let home = home?;
    if rest.is_empty() {
        return Some(home.to_path_buf());
    }
    let seps: &[char] = if cfg!(windows) { &['/', '\\'] } else { &['/'] };
    let rest = rest.strip_prefix(seps)?;
    Some(home.join(rest))
}

fn to_toml(items: &[Bookmark]) -> String {
    let mut out = String::from(HEADER);
    for b in items {
        out.push_str("\n[[bookmark]]\n");
        if let Some(n) = &b.name {
            out.push_str(&format!("name = {}\n", toml_string(n)));
        }
        let path = match &b.written {
            Some(w) => w.clone(),
            None => b.path.to_string_lossy().into_owned(),
        };
        out.push_str(&format!("path = {}\n", toml_string(&path)));
    }
    out
}

/// A TOML string. Use a literal string ('C:\Users'), easy to read and edit, when possible,
/// otherwise an escaped basic string.
fn toml_string(s: &str) -> String {
    if !s.contains('\'') && !s.contains(char::is_control) {
        return format!("'{s}'");
    }
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn abs(name: &str) -> PathBuf {
        std::env::temp_dir().join(name)
    }

    fn paths(b: &Bookmarks) -> Vec<PathBuf> {
        b.items().iter().map(|b| b.path.clone()).collect()
    }

    fn tmp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wviewer-bm-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn add_rename_move_remove() {
        let mut b = Bookmarks::default();
        assert!(b.add(&abs("a"), None).unwrap());
        assert!(b.add(&abs("b"), Some("  Bee\u{1b}[31m ")).unwrap());
        assert!(!b.add(&abs("a"), Some("again")).unwrap(), "すでにある");
        assert!(b.add(Path::new("relative"), None).is_err());
        assert_eq!(b.nth(2).unwrap().name.as_deref(), Some("Bee[31m"));
        assert_eq!(b.nth(1).unwrap().label(), abs("a").display().to_string());
        assert!(b.nth(0).is_none() && b.nth(3).is_none());
        assert_eq!(b.number_of(&abs("b")), Some(2));

        assert!(b.rename(&abs("a"), Some("Aye")).unwrap());
        assert!(b.rename(&abs("b"), Some("   ")).unwrap());
        assert_eq!(b.nth(2).unwrap().name, None);
        assert!(!b.rename(&abs("zz"), Some("x")).unwrap());

        assert_eq!(b.move_one(&abs("b"), true).unwrap(), Some(1));
        assert_eq!(paths(&b), [abs("b"), abs("a")]);
        assert_eq!(b.move_one(&abs("b"), true).unwrap(), None, "先頭");
        assert_eq!(b.move_one(&abs("a"), false).unwrap(), None, "末尾");
        assert!(b.remove(&abs("b")).unwrap());
        assert!(!b.remove(&abs("b")).unwrap());
        assert_eq!(paths(&b), [abs("a")]);
        assert_eq!(
            clean_name(&"あ".repeat(500)).unwrap().chars().count(),
            MAX_NAME_CHARS
        );
    }

    #[test]
    fn saves_and_loads_a_hand_editable_file() {
        let dir = tmp("save");
        let file = dir.join("cfg").join("bookmarks.toml");
        let mut b = Bookmarks::load(&file, None);
        assert!(b.problem().is_none());
        b.add(&abs("x y"), Some("It's")).unwrap();
        b.add(&abs("z"), None).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("# wviewer のブックマーク"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let again = Bookmarks::load(&file, None);
        assert_eq!(again.items(), b.items());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_hand_edits_and_keeps_tilde() {
        let dir = tmp("hand");
        let home = dir.join("home");
        let file = dir.join("bookmarks.toml");
        std::fs::write(
            &file,
            format!(
                "# mine\n[[bookmark]]\npath = '~/src'\nname = 'Source'\n\n[[bookmark]]\npath = {:?}\n[[bookmark]]\npath = {:?}\n",
                abs("a").display().to_string(),
                abs("a").display().to_string()
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let mut b = Bookmarks::load(&file, Some(home.clone()));
        assert_eq!(b.problem(), None);
        assert_eq!(paths(&b), [home.join("src"), abs("a")], "重複は 1 つに");
        b.rename(&abs("a"), Some("A")).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("path = '~/src'"), "{text}");

        // After a mistake in the file, nothing is saved until it is fixed (the list stays as it was)
        std::fs::write(&file, "[[bookmark]]\npath = \n").unwrap();
        assert!(b.add(&abs("new"), None).is_err());
        assert!(b.problem().unwrap().contains("2行目"), "{:?}", b.problem());
        assert_eq!(b.items().len(), 2);
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "[[bookmark]]\npath = \n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_bad_entries() {
        for text in [
            "[[bookmark]]\npath = 'relative/dir'\n",
            "[[bookmark]]\nname = 'no path'\n",
            "[[bookmark]]\npath = '/x'\ncolour = 'red'\n",
            "[[bookmark]]\npath = \"/x\\u001b\"\n",
        ] {
            assert!(parse(text, None).is_err(), "{text}");
        }
        let many = "[[bookmark]]\npath = '/x'\n".repeat(MAX_BOOKMARKS + 1);
        assert!(parse(&many, None).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn untrusted_file_is_not_used() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmp("trust");
        let file = dir.join("bookmarks.toml");
        std::fs::write(&file, "[[bookmark]]\npath = '/x'\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o666)).unwrap();
        let mut b = Bookmarks::load(&file, None);
        assert!(b.items().is_empty());
        assert!(b.problem().unwrap().contains("使いません"));
        assert!(b.add(&abs("y"), None).is_err());
        // Once the permissions are fixed it is used (even if the size and time did not change)
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(b.reload_if_changed());
        assert_eq!(paths(&b), [PathBuf::from("/x")]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn toml_strings_round_trip() {
        for s in ["C:\\Users\\me", "it's", "tab\there", "\"q\""] {
            let t = format!("v = {}", toml_string(s));
            let v: toml::Table = toml::from_str(&t).unwrap();
            assert_eq!(v["v"].as_str(), Some(s));
        }
    }
}
