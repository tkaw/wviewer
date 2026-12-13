//! フォルダのブックマーク。手で編集できる小さな TOML ファイルに保存する（wfiler の bookmark.rs と同じ形）。
//!
//! ```toml
//! [[bookmark]]
//! name = "資料"          # 省略可。なければパスを表示する
//! path = "~/docs"        # 絶対パス、または ~（ホーム）で始まるパス
//!
//! [[bookmark]]
//! path = 'D:\Books'
//! ```
//!
//! ファイルの中の順が一覧の順で、先頭の 9 件は数字キー 1〜9 で移れる。
//! wviewer で変えるたびにファイルを書き直す（コメントは残らない）。変える前と一覧を開く時に、
//! ファイルがディスク上で変わっていれば読み直すので、手で直した分やほかの wviewer が書いた分を上書きしない。
//! ファイルを読めない（書き間違いなど）間は、一覧はそれまでの中身のままで何も保存しない（手で直した分を消さない）。
//!
//! 置き場所は設定ファイルと同じフォルダ（`~/.config/wviewer/bookmarks.toml`、
//! Windows は `%APPDATA%\wviewer\bookmarks.toml`）。環境変数 `WVIEWER_BOOKMARKS` で直接指定もできる。
//! 書く時は自分だけが読み書きできるようにし（0600）、読む大きさに上限を付ける（`crate::private`）。
//! 設定ファイルと同じく、ほかの利用者が書き換えられるなら使わない（ブックマークを別の場所へ向けられるため）。
//! 名前からは制御文字を除く（端末を操作されないように）。

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Deserialize;

/// ファイルに書けるブックマークの数。
pub const MAX_BOOKMARKS: usize = 1000;
/// 名前はこの文字数までにする。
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

/// ブックマークした1つのフォルダ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub path: PathBuf,
    /// あればパスの代わりに表示する名前
    pub name: Option<String>,
    /// ファイルに `~` で始まる形で書いてあった時のその文字列（保存しても展開しないため）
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

    /// 名前。なければパス。
    pub fn label(&self) -> String {
        match &self.name {
            Some(n) => n.clone(),
            None => self.path.display().to_string(),
        }
    }
}

/// 保存する形の名前。制御文字を除き、前後の空白を取り、`MAX_NAME_CHARS` 文字までにする。
/// 空なら名前なし。
pub fn clean_name(name: &str) -> Option<String> {
    let s: String = name.chars().filter(|c| !c.is_control()).collect();
    let s: String = s.trim().chars().take(MAX_NAME_CHARS).collect();
    let s = s.trim_end().to_string();
    (!s.is_empty()).then_some(s)
}

/// ブックマークの一覧（一覧の順）。
#[derive(Debug, Clone, Default)]
pub struct Bookmarks {
    items: Vec<Bookmark>,
    /// 保存先（None なら起動している間だけ覚える）
    file: Option<PathBuf>,
    /// `~` を展開するホームフォルダ
    home: Option<PathBuf>,
    /// 最後に読んだか書いた時の、ファイルの大きさと更新時刻
    stamp: Option<(u64, Option<SystemTime>)>,
    /// ファイルを使えない理由。その間は保存しない
    problem: Option<String>,
}

impl Bookmarks {
    /// 既定の場所から読む。テストの時は保存しない。
    pub fn load_default() -> Bookmarks {
        if cfg!(test) {
            return Bookmarks::default();
        }
        match file_path() {
            Some(f) => Bookmarks::load(f, home_dir()),
            None => Bookmarks::default(),
        }
    }

    /// `file` から読み（なければ空）、以後そこへ保存する。`home` は先頭の `~` に使う。
    /// 読めなければ空で始め、直るまで保存しない（`problem` で理由が分かる）。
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

    /// `n` 番目（1 から数える）。
    pub fn nth(&self, n: usize) -> Option<&Bookmark> {
        n.checked_sub(1).and_then(|i| self.items.get(i))
    }

    /// `dir` が何番目か（1 から数える）。
    pub fn number_of(&self, dir: &Path) -> Option<usize> {
        self.items.iter().position(|b| b.path == dir).map(|i| i + 1)
    }

    /// ファイルを使えない理由。直るまで変更は断る。
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// ファイルが前に読み書きした時から変わっていれば読み直す。何か変わったかを返す。
    pub fn reload_if_changed(&mut self) -> bool {
        let Some(file) = self.file.clone() else {
            return false;
        };
        let stamp = match std::fs::metadata(&file) {
            Ok(m) => Some((m.len(), m.modified().ok())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return self.set_problem(format!("ブックマークを読めません: {e}")),
        };
        // 持ち主や権限を直しても大きさと時刻は変わらないので、使えない間は毎回確かめる
        if stamp.is_some() && stamp == self.stamp && self.problem.is_none() {
            return false;
        }
        let Some(_) = stamp else {
            // ファイルがない: 手で消した（空になった）か、まだ保存していない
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
                Some(why) => Err(format!("ブックマークを使いません: {why}")),
                None => parse(&text, self.home.as_deref())
                    .map_err(|e| format!("ブックマークのファイルの誤り（{e}）")),
            },
            // 今まさに消された: ないのと同じ
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(format!("ブックマークを読めません: {e}")),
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

    /// 外での変更を取り込み、ファイルを使えなければ断る。
    fn prepare(&mut self) -> io::Result<()> {
        self.reload_if_changed();
        match &self.problem {
            Some(p) => Err(io::Error::new(io::ErrorKind::InvalidData, p.clone())),
            None => Ok(()),
        }
    }

    /// `dir` を末尾に加えて保存する。すでにあれば false（何も変えない）。
    pub fn add(&mut self, dir: &Path, name: Option<&str>) -> io::Result<bool> {
        self.prepare()?;
        if self.number_of(dir).is_some() {
            return Ok(false);
        }
        if !dir.is_absolute() || dir.to_str().is_none_or(|s| s.contains(char::is_control)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{} はブックマークできません", dir.display()),
            ));
        }
        if self.items.len() >= MAX_BOOKMARKS {
            return Err(io::Error::other(format!(
                "ブックマークが多すぎます（{MAX_BOOKMARKS} 件まで）"
            )));
        }
        self.items.push(Bookmark::new(dir, name));
        self.save().map(|_| true)
    }

    /// `dir` を一覧から外して保存する（フォルダそのものは触らない）。あったかを返す。
    pub fn remove(&mut self, dir: &Path) -> io::Result<bool> {
        self.prepare()?;
        let before = self.items.len();
        self.items.retain(|b| b.path != dir);
        if self.items.len() == before {
            return Ok(false);
        }
        self.save().map(|_| true)
    }

    /// `dir` の名前を変えて保存する（None か空白だけなら名前なし）。ブックマークしてあるかを返す。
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

    /// `dir` を 1 つ上（`up`）か下へ動かして保存する。新しい番号（1 から）を返す。
    /// ブックマークしていないか、すでに端なら None。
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

    /// 一覧をファイルに書く（保存先がないか、ファイルを使えない間は書かない）。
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

/// 既定の保存先: 設定ファイルと同じフォルダの bookmarks.toml。
/// `WVIEWER_CONFIG` で設定ファイルを別の場所にしても、ブックマークは決まったフォルダに置く
/// （wfiler と同じ。設定ファイルを試しに切り替えてもブックマークは変わらない）。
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
            .map(|s| format!("{}行目: ", text[..s.start].lines().count().max(1)))
            .unwrap_or_default();
        format!("{at}{}", e.message())
    })?;
    if raw.bookmark.len() > MAX_BOOKMARKS {
        return Err(format!("{MAX_BOOKMARKS} 件より多くあります"));
    }
    let mut out: Vec<Bookmark> = Vec::new();
    for (i, rb) in raw.bookmark.into_iter().enumerate() {
        let n = i + 1;
        if rb.path.contains(char::is_control) {
            return Err(format!("{n} 件目: パスに制御文字があります"));
        }
        let (path, written) = match expand_home(&rb.path, home) {
            Some(p) => (p, Some(rb.path.clone())),
            None => (PathBuf::from(&rb.path), None),
        };
        if !path.is_absolute() {
            return Err(format!(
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

/// `~`、`~/x`（Windows では `~\x` も）を `home` の下に。それ以外は None。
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

/// TOML の文字列。読みやすく直しやすいリテラル文字列（'C:\Users'）にできればそうし、
/// できなければエスケープした基本文字列にする。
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

        // 書き間違えたら、直すまで保存しない（一覧はそのまま）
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
        // 権限を直せば（大きさも時刻も変わらなくても）使う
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
