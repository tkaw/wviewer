//! アプリの状態とキー操作。

use std::path::{Path, PathBuf};

use crate::loader;

/// どちらのペインを操作しているか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Files,
    Preview,
}

/// ファイル一覧の1項目。
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
}

pub struct App {
    pub dir: PathBuf,
    pub entries: Vec<Entry>,
    pub selected: usize,
    pub focus: Focus,
    /// true なら2画面、false ならプレビューのみ
    pub dual: bool,
    pub preview_lines: Vec<String>,
    pub preview_scroll: usize,
    pub status: String,
    pub quit: bool,
}

impl App {
    pub fn new(start: &Path) -> std::io::Result<Self> {
        let (dir, file) = if start.is_dir() {
            (start.to_path_buf(), None)
        } else {
            let dir = start
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("."));
            (dir, Some(start.to_path_buf()))
        };
        let mut app = App {
            dir: dir.canonicalize()?,
            entries: Vec::new(),
            selected: 0,
            focus: Focus::Files,
            dual: true,
            preview_lines: Vec::new(),
            preview_scroll: 0,
            status: String::new(),
            quit: false,
        };
        app.read_dir()?;
        if let Some(file) = file {
            let name = file.file_name().map(|n| n.to_string_lossy().into_owned());
            if let Some(i) = app.entries.iter().position(|e| Some(&e.name) == name.as_ref()) {
                app.selected = i;
            }
            app.dual = false;
            app.focus = Focus::Preview;
        }
        app.update_preview();
        Ok(app)
    }

    fn read_dir(&mut self) -> std::io::Result<()> {
        let mut entries: Vec<Entry> = std::fs::read_dir(&self.dir)?
            .filter_map(Result::ok)
            .map(|e| {
                let path = e.path();
                Entry {
                    name: e.file_name().to_string_lossy().into_owned(),
                    is_dir: path.is_dir(),
                    path,
                }
            })
            .filter(|e| !e.name.starts_with('.'))
            .collect();
        // ディレクトリを先に、それぞれ名前順
        entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.cmp(&b.name)));
        if let Some(parent) = self.dir.parent() {
            entries.insert(
                0,
                Entry {
                    name: "..".into(),
                    path: parent.to_path_buf(),
                    is_dir: true,
                },
            );
        }
        self.entries = entries;
        self.selected = 0;
        Ok(())
    }

    pub fn selected_entry(&self) -> Option<&Entry> {
        self.entries.get(self.selected)
    }

    /// 選択中のファイルをプレビューに読み込む。
    pub fn update_preview(&mut self) {
        self.preview_scroll = 0;
        let Some(entry) = self.selected_entry() else {
            self.preview_lines.clear();
            return;
        };
        if entry.is_dir {
            self.preview_lines = vec![format!("[ディレクトリ] {}", entry.name)];
            self.status.clear();
            return;
        }
        match loader::load(&entry.path) {
            Ok(doc) => {
                self.preview_lines = doc.to_lines();
                self.status = format!("{} 行", self.preview_lines.len());
            }
            Err(e) => {
                self.preview_lines = vec![e.to_string()];
                self.status.clear();
            }
        }
    }

    fn enter(&mut self) {
        let Some(entry) = self.selected_entry().cloned() else {
            return;
        };
        if entry.is_dir {
            self.change_dir(entry.path);
        } else {
            self.focus = Focus::Preview;
        }
    }

    fn go_up(&mut self) {
        if let Some(parent) = self.dir.parent().map(Path::to_path_buf) {
            let from = self.dir.file_name().map(|n| n.to_string_lossy().into_owned());
            self.change_dir(parent);
            if let Some(i) = self.entries.iter().position(|e| Some(&e.name) == from.as_ref()) {
                self.selected = i;
                self.update_preview();
            }
        }
    }

    fn change_dir(&mut self, dir: PathBuf) {
        let old = std::mem::replace(&mut self.dir, dir);
        if let Err(e) = self.read_dir() {
            self.status = format!("開けません: {e}");
            self.dir = old;
            return;
        }
        self.update_preview();
    }

    fn move_selection(&mut self, delta: isize) {
        if self.entries.is_empty() {
            return;
        }
        let max = self.entries.len() as isize - 1;
        let next = (self.selected as isize + delta).clamp(0, max) as usize;
        if next != self.selected {
            self.selected = next;
            self.update_preview();
        }
    }

    fn scroll(&mut self, delta: isize, height: usize) {
        let max = self.preview_lines.len().saturating_sub(height.max(1)) as isize;
        self.preview_scroll = (self.preview_scroll as isize + delta).clamp(0, max.max(0)) as usize;
    }

    /// キー入力を処理する。`height` はプレビュー領域の行数。
    pub fn on_key(&mut self, key: Key, height: usize) {
        let page = height.max(1) as isize;
        match key {
            Key::Quit => self.quit = true,
            Key::ToggleLayout => {
                self.dual = !self.dual;
                if !self.dual {
                    self.focus = Focus::Preview;
                }
            }
            Key::SwitchFocus if self.dual => {
                self.focus = match self.focus {
                    Focus::Files => Focus::Preview,
                    Focus::Preview => Focus::Files,
                };
            }
            Key::SwitchFocus => {}
            Key::Up | Key::Down | Key::PageUp | Key::PageDown | Key::Top | Key::Bottom => {
                let delta = match key {
                    Key::Up => -1,
                    Key::Down => 1,
                    Key::PageUp => -page,
                    Key::PageDown => page,
                    Key::Top => isize::MIN / 2,
                    _ => isize::MAX / 2,
                };
                match self.focus {
                    Focus::Files => self.move_selection(delta),
                    Focus::Preview => self.scroll(delta, height),
                }
            }
            Key::Enter if self.focus == Focus::Files => self.enter(),
            Key::Enter => {}
            Key::Back => {
                if self.focus == Focus::Preview && self.dual {
                    self.focus = Focus::Files;
                } else if self.focus == Focus::Files {
                    self.go_up();
                }
            }
        }
    }
}

/// 端末に依存しないキー操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Quit,
    Up,
    Down,
    PageUp,
    PageDown,
    Top,
    Bottom,
    Enter,
    Back,
    SwitchFocus,
    ToggleLayout,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(name: &str) -> (PathBuf, App) {
        let dir = std::env::temp_dir().join(format!("wviewer-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.txt"), "1\n2\n3\n4\n5\n").unwrap();
        std::fs::write(dir.join("b.pdf"), "dummy").unwrap();
        let app = App::new(&dir).unwrap();
        (dir, app)
    }

    #[test]
    fn navigation_and_preview() {
        let (dir, mut app) = setup("nav");
        let names: Vec<_> = app.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["..", "sub", "a.txt", "b.pdf"]);

        app.on_key(Key::Down, 10);
        app.on_key(Key::Down, 10);
        assert_eq!(app.preview_lines, vec!["1", "2", "3", "4", "5"]);

        app.on_key(Key::Down, 10);
        assert_eq!(app.preview_lines, vec!["未対応の形式です: pdf"]);

        // サブディレクトリに入って戻ると、元の位置が選ばれている
        app.on_key(Key::Top, 10);
        app.on_key(Key::Down, 10);
        app.on_key(Key::Enter, 10);
        assert!(app.dir.ends_with("sub"));
        app.on_key(Key::Back, 10);
        assert_eq!(app.selected_entry().unwrap().name, "sub");

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn scroll_is_clamped_and_layout_toggles() {
        let (dir, mut app) = setup("scroll");
        app.on_key(Key::Bottom, 10);
        app.on_key(Key::Up, 10); // a.txt
        app.on_key(Key::SwitchFocus, 2);
        assert_eq!(app.focus, Focus::Preview);
        app.on_key(Key::PageDown, 2);
        app.on_key(Key::PageDown, 2);
        app.on_key(Key::PageDown, 2);
        assert_eq!(app.preview_scroll, 3);

        app.on_key(Key::ToggleLayout, 2);
        assert!(!app.dual);
        app.on_key(Key::SwitchFocus, 2);
        assert_eq!(app.focus, Focus::Preview);

        std::fs::remove_dir_all(dir).unwrap();
    }
}
