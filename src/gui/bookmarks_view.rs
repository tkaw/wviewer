//! Folder bookmarks in the GUI (the "Bookmarks" tab in the left panel, and the small window for a name).
//!
//! Keys are the same as in the TUI and wfiler: `b` lists them, `B` (Shift+B) adds the current folder, `1`-`9` go to that bookmark.
//! In the list, typing filters, ↑↓ select and Enter goes there. Insert adds, F2 renames,
//! Ctrl+↑↓ (Alt+↑↓) reorder, Delete removes, Esc goes back to the file list.

use std::path::PathBuf;

use eframe::egui::{self, Key, RichText, ScrollArea, Ui, vec2};

use super::{Gui, LeftTab};
use crate::lang::pick;

/// Bookmark name being typed.
pub(super) struct NameEdit {
    dir: PathBuf,
    text: String,
    /// true to rename, false to add
    rename: bool,
    /// Move into the input field on the first draw after opening
    focus: bool,
}

/// State of the bookmarks tab.
#[derive(Default)]
pub(super) struct BookmarkTab {
    pub(super) filter: String,
    /// Selected position within the filtered list
    selected: usize,
    /// Move into the filter field on the next draw
    focus_filter: bool,
    /// Whether the filter field is being typed in (as of the previous draw)
    filter_focused: bool,
    scroll: bool,
}

impl Gui {
    /// Open the bookmarks tab. Reread the file if it was changed outside.
    pub(super) fn open_bookmarks(&mut self) {
        self.bookmarks.reload_if_changed();
        if let Some(p) = self.bookmarks.problem() {
            self.message = p.to_owned();
        }
        let selected = self.bookmarks.number_of(&self.dir).map_or(0, |n| n - 1);
        self.bm_tab = BookmarkTab {
            selected,
            focus_filter: true,
            scroll: true,
            ..BookmarkTab::default()
        };
        self.tab = LeftTab::Bookmarks;
        self.show_left = true;
        self.pane = super::Pane::List;
    }

    /// Add the current folder (asking for a name).
    pub(super) fn add_bookmark(&mut self) {
        if let Some(n) = self.bookmarks.number_of(&self.dir) {
            self.message = tr!(
                "This folder is bookmark {n}",
                "このフォルダはブックマーク {n} です"
            );
            return;
        }
        self.bm_name = Some(NameEdit {
            dir: self.dir.clone(),
            text: String::new(),
            rename: false,
            focus: true,
        });
    }

    /// Go to bookmark `n` (1-9).
    pub(super) fn go_bookmark_number(&mut self, n: u8) {
        match self.bookmarks.nth(n as usize) {
            Some(b) => {
                let dir = b.path.clone();
                self.go_bookmark(dir);
            }
            None => self.message = tr!("There is no bookmark {n}", "ブックマーク {n} はありません"),
        }
    }

    fn go_bookmark(&mut self, dir: PathBuf) {
        if !dir.is_dir() {
            self.message = tr!("Not found: {}", "見つかりません: {}", dir.display());
            return;
        }
        self.tab = LeftTab::Files;
        self.change_dir(dir);
    }

    /// Position in the list of a filtered bookmark.
    fn bookmark_matches(&self) -> Vec<usize> {
        let filter = self.bm_tab.filter.to_lowercase();
        self.bookmarks
            .items()
            .iter()
            .enumerate()
            .filter(|(_, b)| {
                filter.is_empty()
                    || b.label().to_lowercase().contains(&filter)
                    || b.path.to_string_lossy().to_lowercase().contains(&filter)
            })
            .map(|(i, _)| i)
            .collect()
    }

    fn chosen_bookmark(&self) -> Option<PathBuf> {
        let matches = self.bookmark_matches();
        let i = *matches.get(self.bm_tab.selected.min(matches.len().saturating_sub(1)))?;
        Some(self.bookmarks.items()[i].path.clone())
    }

    /// Keys that work in the bookmarks tab. true if handled.
    /// Keys that work even while typing in the filter field (↑↓, Enter, Esc and so on) are handled here too.
    pub(super) fn bookmark_key(&mut self, key: Key, ctrl: bool, alt: bool, typing: bool) -> bool {
        if self.tab != LeftTab::Bookmarks {
            return false;
        }
        // Leave it alone while typing in a field other than the filter (in-page search and so on)
        if typing && !self.bm_tab.filter_focused {
            return false;
        }
        let last = self.bookmark_matches().len().saturating_sub(1);
        self.bm_tab.selected = self.bm_tab.selected.min(last);
        let filter_empty = self.bm_tab.filter.is_empty();
        match key {
            Key::ArrowUp | Key::ArrowDown if ctrl || alt => {
                if let Some(dir) = self.chosen_bookmark() {
                    match self.bookmarks.move_one(&dir, key == Key::ArrowUp) {
                        Ok(Some(n)) => {
                            self.bm_tab.filter.clear();
                            self.bm_tab.selected = n - 1;
                            self.bm_tab.scroll = true;
                        }
                        Ok(None) => {}
                        Err(e) => {
                            self.message = tr!(
                                "Cannot save the bookmarks: {e}",
                                "ブックマークを保存できません: {e}"
                            )
                        }
                    }
                }
            }
            Key::ArrowUp => {
                self.bm_tab.selected = self.bm_tab.selected.saturating_sub(1);
                self.bm_tab.scroll = true;
            }
            Key::ArrowDown => {
                self.bm_tab.selected = (self.bm_tab.selected + 1).min(last);
                self.bm_tab.scroll = true;
            }
            Key::Enter => {
                if let Some(dir) = self.chosen_bookmark() {
                    self.go_bookmark(dir);
                }
            }
            Key::Escape => self.tab = LeftTab::Files,
            Key::Insert => self.add_bookmark(),
            Key::F2 => self.rename_chosen(),
            // Only when the field is empty, so as not to fight with Delete erasing filter text
            Key::Delete if !typing || filter_empty => self.remove_chosen(),
            _ => return false,
        }
        true
    }

    fn rename_chosen(&mut self) {
        let Some(dir) = self.chosen_bookmark() else {
            return;
        };
        let text = self
            .bookmarks
            .number_of(&dir)
            .and_then(|n| self.bookmarks.nth(n))
            .and_then(|b| b.name.clone())
            .unwrap_or_default();
        self.bm_name = Some(NameEdit {
            dir,
            text,
            rename: true,
            focus: true,
        });
    }

    fn remove_chosen(&mut self) {
        let Some(dir) = self.chosen_bookmark() else {
            return;
        };
        self.message = match self.bookmarks.remove(&dir) {
            Ok(_) => tr!(
                "Removed from the bookmarks: {}",
                "ブックマークから外しました: {}",
                dir.display()
            ),
            Err(e) => tr!(
                "Cannot save the bookmarks: {e}",
                "ブックマークを保存できません: {e}"
            ),
        };
    }

    /// Bookmark list in the left panel.
    pub(super) fn bookmark_list(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui
                .button(pick("＋ This folder", "＋ このフォルダ"))
                .on_hover_text(tr!(
                    "Bookmark the current folder ({} / Insert)",
                    "いまのフォルダをブックマークに加える ({} / Insert)",
                    add_key()
                ))
                .clicked()
            {
                self.add_bookmark();
            }
            let chosen = self.chosen_bookmark().is_some();
            ui.add_enabled_ui(chosen, |ui| {
                if ui
                    .small_button(pick("Rename", "名前"))
                    .on_hover_text(pick("Rename (F2)", "名前を変える (F2)"))
                    .clicked()
                {
                    self.rename_chosen();
                }
                if ui
                    .small_button("▲")
                    .on_hover_text(pick("Up (Ctrl+↑)", "上へ (Ctrl+↑)"))
                    .clicked()
                {
                    self.bookmark_key(Key::ArrowUp, true, false, false);
                }
                if ui
                    .small_button("▼")
                    .on_hover_text(pick("Down (Ctrl+↓)", "下へ (Ctrl+↓)"))
                    .clicked()
                {
                    self.bookmark_key(Key::ArrowDown, true, false, false);
                }
                if ui
                    .small_button(pick("Remove", "外す"))
                    .on_hover_text(pick(
                        "Remove from the list. The folder itself is not deleted (Delete)",
                        "一覧から外す。フォルダそのものは消しません (Delete)",
                    ))
                    .clicked()
                {
                    self.remove_chosen();
                }
            });
        });
        let filter = ui.add(
            egui::TextEdit::singleline(&mut self.bm_tab.filter)
                .id_salt("bookmark-filter")
                .hint_text(pick("Filter (name, path)", "絞り込み（名前・パス）"))
                .desired_width(f32::INFINITY),
        );
        if std::mem::take(&mut self.bm_tab.focus_filter) {
            filter.request_focus();
        }
        if filter.changed() {
            self.bm_tab.selected = 0;
        }
        self.bm_tab.filter_focused = filter.has_focus();
        ui.add_space(4.0);

        let matches = self.bookmark_matches();
        if matches.is_empty() {
            ui.weak(if self.bookmarks.items().is_empty() {
                tr!(
                    "No bookmarks.\n\"＋ This folder\" or {} adds the current folder.", "ブックマークはありません。\n「＋ このフォルダ」か {} で、いまのフォルダを加えます。",
                    add_key()
                )
            } else {
                pick("No matches", "一致するものはありません").to_owned()
            });
            return;
        }
        let selected = self.bm_tab.selected.min(matches.len() - 1);
        let scroll = std::mem::take(&mut self.bm_tab.scroll);
        let mut clicked = None;
        let mut double = None;
        ScrollArea::vertical()
            .id_salt("bookmarks")
            .auto_shrink(false)
            .show(ui, |ui| {
                for (row, &i) in matches.iter().enumerate() {
                    let b = &self.bookmarks.items()[i];
                    let num = if i < 9 {
                        format!("{} ", i + 1)
                    } else {
                        "   ".to_owned()
                    };
                    // Names have control characters removed, but invisible and direction-changing characters are made visible too
                    let label = crate::width::sanitize(&b.label(), 1);
                    let path = crate::width::sanitize(&b.path.display().to_string(), 1);
                    let missing = !b.path.is_dir();
                    let mut text = if missing {
                        RichText::new(tr!(
                            "{num}📁 {label} (not found)",
                            "{num}📁 {label}（見つかりません）"
                        ))
                        .weak()
                    } else {
                        RichText::new(format!("{num}📁 {label}"))
                            .color(ui.visuals().hyperlink_color)
                    };
                    if row == selected {
                        text = text.strong();
                    }
                    let r = ui
                        .add(
                            egui::Button::selectable(row == selected, text)
                                .truncate()
                                .min_size(vec2(ui.available_width(), 0.0)),
                        )
                        .on_hover_text(path);
                    if r.clicked() {
                        clicked = Some(row);
                    }
                    if r.double_clicked() {
                        double = Some(row);
                    }
                    if row == selected && scroll {
                        r.scroll_to_me(None);
                    }
                }
            });
        if let Some(row) = clicked.or(double) {
            self.bm_tab.selected = row;
        }
        if double.is_some()
            && let Some(dir) = self.chosen_bookmark()
        {
            self.go_bookmark(dir);
        }
    }

    /// Window for typing a name. Enter confirms, Esc cancels.
    pub(super) fn bookmark_name_dialog(&mut self, ctx: &egui::Context) {
        let Some(edit) = self.bm_name.as_mut() else {
            return;
        };
        let mut done = None;
        let modal = egui::Modal::new(egui::Id::unique("bookmark-name")).show(ctx, |ui| {
            ui.set_max_width(480.0);
            ui.heading(if edit.rename {
                pick("Bookmark name", "ブックマークの名前")
            } else {
                pick("Add bookmark", "ブックマークに加える")
            });
            ui.add_space(6.0);
            ui.label(crate::width::sanitize(&edit.dir.display().to_string(), 1));
            ui.add_space(4.0);
            let r = ui.add(
                egui::TextEdit::singleline(&mut edit.text)
                    .char_limit(crate::bookmarks::MAX_NAME_CHARS)
                    .hint_text(pick(
                        "Name (the path is shown if empty)",
                        "名前（空ならパスを表示）",
                    ))
                    .desired_width(f32::INFINITY),
            );
            if std::mem::take(&mut edit.focus) {
                r.request_focus();
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                done = Some(true);
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("OK (Enter)").clicked() {
                    done = Some(true);
                }
                if ui.button(pick("Cancel (Esc)", "やめる (Esc)")).clicked() {
                    done = Some(false);
                }
            });
        });
        if modal.should_close() && done.is_none() {
            done = Some(false);
        }
        match done {
            Some(true) => {
                let Some(edit) = self.bm_name.take() else {
                    return;
                };
                let name = Some(edit.text.as_str());
                let result = if edit.rename {
                    self.bookmarks
                        .rename(&edit.dir, name)
                        .map(|_| pick("Renamed", "名前を変えました").to_owned())
                } else {
                    self.bookmarks.add(&edit.dir, name).map(|_| {
                        match self.bookmarks.number_of(&edit.dir).unwrap_or(0) {
                            n @ 1..=9 => {
                                tr!(
                                    "Added as bookmark {n} (key {n} goes there)",
                                    "ブックマーク {n} に加えました（{n} キーで移れます）"
                                )
                            }
                            n => tr!("Added as bookmark {n}", "ブックマーク {n} に加えました"),
                        }
                    })
                };
                self.message = match result {
                    Ok(m) => m,
                    Err(e) => tr!(
                        "Cannot save the bookmarks: {e}",
                        "ブックマークを保存できません: {e}"
                    ),
                };
            }
            Some(false) => self.bm_name = None,
            None => {}
        }
    }
}

/// Key that adds the current folder (add_bookmark in the config file).
fn add_key() -> String {
    crate::config::get()
        .keys
        .label(crate::app::Key::AddBookmark)
        .unwrap_or_else(|| "Insert".to_owned())
}
