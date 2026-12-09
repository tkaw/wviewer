//! ファイルごとに、最後に読んだ位置を覚えておく（次に開いた時に続きから見せる）。
//!
//! 置き場所は Linux・macOS では `$XDG_STATE_HOME/wviewer/positions.tsv`（既定は `~/.local/state/wviewer/`）、
//! Windows では `%LOCALAPPDATA%\wviewer\positions.tsv`。環境変数 `WVIEWER_POSITIONS` で直接指定もできる。
//! 1 行に 1 ファイルで、新しく読んだものほど後ろ。古いものから捨てて `MAX_ENTRIES` 件までにする。

use std::path::{Path, PathBuf};

/// 覚えておくファイルの数。
const MAX_ENTRIES: usize = 1000;

/// 読んでいた位置。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Position {
    /// 文字で表示した時の、画面の一番上の行（TUI の行番号。0 から）
    pub line: usize,
    /// PDF をページで表示した時の、画面の一番上のページ（0 から）と、そのページの中の位置（0〜1）
    pub page: Option<(usize, f32)>,
    /// HTML を見た目で表示した時の縦のスクロール量（CSS ピクセル）
    pub html_y: Option<f32>,
}

impl Position {
    /// 先頭（覚えておく必要がない）か。
    pub fn is_start(&self) -> bool {
        self.line == 0
            && self.page.is_none_or(|(p, f)| p == 0 && f <= 0.0)
            && self.html_y.is_none_or(|y| y <= 0.0)
    }
}

/// 覚えている位置の一覧。
pub struct Positions {
    /// 保存先（None なら保存しない）
    file: Option<PathBuf>,
    entries: Vec<(PathBuf, Position)>,
    /// 読み込んでから変えたもの（保存する時、ほかの wviewer が書いた分に重ねる）
    changed: Vec<(PathBuf, Option<Position>)>,
}

impl Positions {
    /// 保存先から読む。覚えない設定、またはテストの時は空で、保存もしない。
    pub fn load() -> Positions {
        if cfg!(test) || !crate::config::get().remember_position {
            return Positions::at(None);
        }
        Positions::at(file_path())
    }

    /// `file` を保存先にして読む。
    pub fn at(file: Option<PathBuf>) -> Positions {
        let entries = file
            .as_deref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .map(|t| parse(&t))
            .unwrap_or_default();
        Positions {
            file,
            entries,
            changed: Vec::new(),
        }
    }

    /// `path` の位置。
    pub fn get(&self, path: &Path) -> Option<Position> {
        let key = key(path);
        self.entries
            .iter()
            .rev()
            .find(|(p, _)| *p == key)
            .map(|(_, pos)| *pos)
    }

    /// `path` の位置を覚える。先頭なら忘れる。
    pub fn set(&mut self, path: &Path, pos: Position) {
        let key = key(path);
        let pos = (!pos.is_start()).then_some(pos);
        if self.get(&key) == pos {
            return;
        }
        apply(&mut self.entries, &key, pos);
        self.changed.push((key, pos));
    }

    /// 変えたものがあれば書き出す。ほかの wviewer が書いた分は残す。
    pub fn save(&mut self) {
        let Some(file) = &self.file else {
            self.changed.clear();
            return;
        };
        if self.changed.is_empty() {
            return;
        }
        let mut entries = std::fs::read_to_string(file)
            .map(|t| parse(&t))
            .unwrap_or_default();
        for (key, pos) in self.changed.drain(..) {
            apply(&mut entries, &key, pos);
        }
        if entries.len() > MAX_ENTRIES {
            entries.drain(..entries.len() - MAX_ENTRIES);
        }
        let text = format_entries(&entries);
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // 書きかけのファイルを残さないよう、別名で書いてから置き換える
        let tmp = file.with_extension(format!("tmp{}", std::process::id()));
        if std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, file).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        self.entries = entries;
    }
}

/// 覚える時のファイルの名前（絶対パス）。
fn key(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn apply(entries: &mut Vec<(PathBuf, Position)>, key: &Path, pos: Option<Position>) {
    entries.retain(|(p, _)| p != key);
    if let Some(pos) = pos {
        entries.push((key.to_path_buf(), pos));
    }
}

/// 保存先の既定の場所。
fn file_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("WVIEWER_POSITIONS").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_STATE_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
    }?;
    Some(base.join("wviewer").join("positions.tsv"))
}

/// 1 行は「行番号、ページ、ページ内の位置、HTML のスクロール量、パス」をタブで区切ったもの。
/// ないものは `-`。
fn parse(text: &str) -> Vec<(PathBuf, Position)> {
    let mut out = Vec::new();
    for l in text.lines() {
        let mut f = l.splitn(5, '\t');
        let (Some(line), Some(page), Some(frac), Some(html), Some(path)) =
            (f.next(), f.next(), f.next(), f.next(), f.next())
        else {
            continue;
        };
        let Ok(line) = line.parse() else {
            continue;
        };
        let page = page
            .parse()
            .ok()
            .map(|p| (p, frac.parse::<f32>().unwrap_or(0.0).clamp(0.0, 1.0)));
        let html_y = html.parse::<f32>().ok().filter(|y| y.is_finite());
        if path.is_empty() {
            continue;
        }
        let key = PathBuf::from(path);
        apply(&mut out, &key, Some(Position { line, page, html_y }));
    }
    out
}

fn format_entries(entries: &[(PathBuf, Position)]) -> String {
    let mut s = String::new();
    for (path, pos) in entries {
        let Some(path) = path.to_str().filter(|p| !p.contains(['\n', '\r'])) else {
            continue;
        };
        let (page, frac) = match pos.page {
            Some((p, f)) => (p.to_string(), format!("{f:.4}")),
            None => ("-".into(), "-".into()),
        };
        let html = pos.html_y.map_or("-".into(), |y| format!("{y:.0}"));
        s.push_str(&format!("{}\t{page}\t{frac}\t{html}\t{path}\n", pos.line));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_round_trip_and_merge() {
        let dir = std::env::temp_dir().join(format!("wviewer-pos-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("positions.tsv");
        let a = dir.join("a b.txt");
        let b = dir.join("b.pdf");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&a, "x").unwrap();
        std::fs::write(&b, "x").unwrap();

        let mut one = Positions::at(Some(file.clone()));
        let mut two = Positions::at(Some(file.clone()));
        let pa = Position {
            line: 120,
            ..Default::default()
        };
        let pb = Position {
            line: 40,
            page: Some((3, 0.25)),
            html_y: None,
        };
        one.set(&a, pa);
        one.save();
        // 別の wviewer が書いても、先に書かれた分は消えない
        two.set(&b, pb);
        two.save();

        let back = Positions::at(Some(file.clone()));
        assert_eq!(back.get(&a), Some(pa));
        assert_eq!(back.get(&b), Some(pb));

        // 先頭に戻したら忘れる
        let mut three = Positions::at(Some(file.clone()));
        three.set(&a, Position::default());
        three.save();
        assert_eq!(Positions::at(Some(file)).get(&a), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn broken_lines_are_skipped() {
        let got = parse("x\t-\t-\t-\t/a\n5\t-\t-\t12\t/b\n7\t2\t0.5\t-\t/c\twith tab\n");
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].1.html_y, Some(12.0));
        assert_eq!(got[1].0, PathBuf::from("/c\twith tab"));
        assert_eq!(got[1].1.page, Some((2, 0.5)));
    }
}
