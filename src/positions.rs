//! Remember the last read position of each file (to continue from there next time it opens).
//!
//! Location: `$XDG_STATE_HOME/wviewer/positions.tsv` on Linux and macOS (default `~/.local/state/wviewer/`),
//! `%LOCALAPPDATA%\wviewer\positions.tsv` on Windows. The `WVIEWER_POSITIONS` environment variable can name it directly.
//! One file per line, most recently read last. The oldest are dropped to keep at most `MAX_ENTRIES`.

use std::path::{Path, PathBuf};

/// Number of files remembered.
const MAX_ENTRIES: usize = 1000;

/// Reading position.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Position {
    /// Top line on screen in text display (TUI line number, from 0)
    pub line: usize,
    /// Top page on screen in PDF page view (from 0), and the position within that page (0-1)
    pub page: Option<(usize, f32)>,
    /// Vertical scroll amount when HTML is shown rendered (CSS pixels)
    pub html_y: Option<f32>,
}

impl Position {
    /// Whether it is the top (nothing to remember).
    pub fn is_start(&self) -> bool {
        self.line == 0
            && self.page.is_none_or(|(p, f)| p == 0 && f <= 0.0)
            && self.html_y.is_none_or(|y| y <= 0.0)
    }
}

/// List of remembered positions.
pub struct Positions {
    /// Where to save (None: not saved)
    file: Option<PathBuf>,
    entries: Vec<(PathBuf, Position)>,
    /// Changed since loading (on save, laid over what other wviewer instances wrote)
    changed: Vec<(PathBuf, Option<Position>)>,
}

impl Positions {
    /// Read from the save location. Empty, and never saved, when remembering is off or in tests.
    pub fn load() -> Positions {
        if cfg!(test) || !crate::config::get().remember_position {
            return Positions::at(None);
        }
        Positions::at(file_path())
    }

    /// Read with `file` as the save location.
    pub fn at(file: Option<PathBuf>) -> Positions {
        let entries = file
            .as_deref()
            .and_then(|f| crate::private::read(f).ok())
            .map(|t| parse(&t))
            .unwrap_or_default();
        Positions {
            file,
            entries,
            changed: Vec::new(),
        }
    }

    /// Position of `path`.
    pub fn get(&self, path: &Path) -> Option<Position> {
        let key = key(path);
        self.entries
            .iter()
            .rev()
            .find(|(p, _)| *p == key)
            .map(|(_, pos)| *pos)
    }

    /// Remember the position of `path`. Forget it if it is the top.
    pub fn set(&mut self, path: &Path, pos: Position) {
        let key = key(path);
        let pos = (!pos.is_start()).then_some(pos);
        if self.get(&key) == pos {
            return;
        }
        apply(&mut self.entries, &key, pos);
        self.changed.push((key, pos));
    }

    /// Write out if anything changed. What other wviewer instances wrote is kept.
    pub fn save(&mut self) {
        let Some(file) = &self.file else {
            self.changed.clear();
            return;
        };
        if self.changed.is_empty() {
            return;
        }
        let mut entries = crate::private::read(file)
            .map(|t| parse(&t))
            .unwrap_or_default();
        for (key, pos) in self.changed.drain(..) {
            apply(&mut entries, &key, pos);
        }
        if entries.len() > MAX_ENTRIES {
            entries.drain(..entries.len() - MAX_ENTRIES);
        }
        // It lists the documents read, so make it readable by the owner only (and leave no half-written file)
        let _ = crate::private::write(file, &format_entries(&entries));
        self.entries = entries;
    }
}

/// File name used for remembering (absolute path).
fn key(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn apply(entries: &mut Vec<(PathBuf, Position)>, key: &Path, pos: Option<Position>) {
    entries.retain(|(p, _)| p != key);
    if let Some(pos) = pos {
        entries.push((key.to_path_buf(), pos));
    }
}

/// Default save location.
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

/// Each line is "line, page, position in page, HTML scroll amount, path" separated by tabs.
/// Missing values are `-`.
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
        // Even when another wviewer writes, what was written earlier is not lost
        two.set(&b, pb);
        two.save();

        let back = Positions::at(Some(file.clone()));
        assert_eq!(back.get(&a), Some(pa));
        assert_eq!(back.get(&b), Some(pb));

        // Going back to the top forgets it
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
