//! GUI 版のフォルダのブックマーク（左のパネルの「ブックマーク」タブと、名前を入れる小さな窓）。
//!
//! キーは TUI 版・wfiler と同じ: `b` で一覧、`B`（Shift+B）でいまのフォルダを加える、`1`〜`9` でそのブックマークへ。
//! 一覧では文字を打つと絞り込み、↑↓ で選び Enter で移る。Insert で追加、F2 で名前、
//! Ctrl+↑↓（Alt+↑↓）で並べ替え、Delete で外す、Esc でファイル一覧へ戻る。

use std::path::PathBuf;

use eframe::egui::{self, Key, RichText, ScrollArea, Ui, vec2};

use super::{Gui, LeftTab};

/// 入力中のブックマークの名前。
pub(super) struct NameEdit {
    dir: PathBuf,
    text: String,
    /// true なら名前の変更、false なら追加
    rename: bool,
    /// 開いた最初の描画で入力欄に移る
    focus: bool,
}

/// ブックマークのタブの状態。
#[derive(Default)]
pub(super) struct BookmarkTab {
    pub(super) filter: String,
    /// 絞り込んだ中で選んでいる位置
    selected: usize,
    /// 次の描画で絞り込みの欄に移る
    focus_filter: bool,
    /// 絞り込みの欄に入力中か（前の描画の時点）
    filter_focused: bool,
    scroll: bool,
}

impl Gui {
    /// ブックマークのタブを開く。ファイルが外で書き換えられていれば読み直す。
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

    /// いまのフォルダを加える（名前を聞く）。
    pub(super) fn add_bookmark(&mut self) {
        if let Some(n) = self.bookmarks.number_of(&self.dir) {
            self.message = format!("このフォルダはブックマーク {n} です");
            return;
        }
        self.bm_name = Some(NameEdit {
            dir: self.dir.clone(),
            text: String::new(),
            rename: false,
            focus: true,
        });
    }

    /// `n` 番目（1〜9）のブックマークへ。
    pub(super) fn go_bookmark_number(&mut self, n: u8) {
        match self.bookmarks.nth(n as usize) {
            Some(b) => {
                let dir = b.path.clone();
                self.go_bookmark(dir);
            }
            None => self.message = format!("ブックマーク {n} はありません"),
        }
    }

    fn go_bookmark(&mut self, dir: PathBuf) {
        if !dir.is_dir() {
            self.message = format!("見つかりません: {}", dir.display());
            return;
        }
        self.tab = LeftTab::Files;
        self.change_dir(dir);
    }

    /// 絞り込んだブックマークの、一覧での位置。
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

    /// ブックマークのタブで効くキー。処理したら true。
    /// 絞り込みの欄に入力中でも効くもの（↑↓、Enter、Esc など）もここで扱う。
    pub(super) fn bookmark_key(&mut self, key: Key, ctrl: bool, alt: bool, typing: bool) -> bool {
        if self.tab != LeftTab::Bookmarks {
            return false;
        }
        // 絞り込みの欄以外（ページ内検索など）に入力中なら触らない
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
                        Err(e) => self.message = format!("ブックマークを保存できません: {e}"),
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
            // 絞り込みの文字を消す Delete とは取り合わないよう、欄が空の時だけ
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
            Ok(_) => format!("ブックマークから外しました: {}", dir.display()),
            Err(e) => format!("ブックマークを保存できません: {e}"),
        };
    }

    /// 左のパネルのブックマークの一覧。
    pub(super) fn bookmark_list(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui
                .button("＋ このフォルダ")
                .on_hover_text(format!(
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
                    .small_button("名前")
                    .on_hover_text("名前を変える (F2)")
                    .clicked()
                {
                    self.rename_chosen();
                }
                if ui
                    .small_button("▲")
                    .on_hover_text("上へ (Ctrl+↑)")
                    .clicked()
                {
                    self.bookmark_key(Key::ArrowUp, true, false, false);
                }
                if ui
                    .small_button("▼")
                    .on_hover_text("下へ (Ctrl+↓)")
                    .clicked()
                {
                    self.bookmark_key(Key::ArrowDown, true, false, false);
                }
                if ui
                    .small_button("外す")
                    .on_hover_text("一覧から外す。フォルダそのものは消しません (Delete)")
                    .clicked()
                {
                    self.remove_chosen();
                }
            });
        });
        let filter = ui.add(
            egui::TextEdit::singleline(&mut self.bm_tab.filter)
                .id_salt("bookmark-filter")
                .hint_text("絞り込み（名前・パス）")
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
                format!(
                    "ブックマークはありません。\n「＋ このフォルダ」か {} で、いまのフォルダを加えます。",
                    add_key()
                )
            } else {
                "一致するものはありません".to_owned()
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
                    // 名前は制御文字を除いてあるが、見えない文字や向きを変える文字も見える形にする
                    let label = crate::width::sanitize(&b.label(), 1);
                    let path = crate::width::sanitize(&b.path.display().to_string(), 1);
                    let missing = !b.path.is_dir();
                    let mut text = if missing {
                        RichText::new(format!("{num}📁 {label}（見つかりません）")).weak()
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

    /// 名前を入れる窓。Enter で決め、Esc でやめる。
    pub(super) fn bookmark_name_dialog(&mut self, ctx: &egui::Context) {
        let Some(edit) = self.bm_name.as_mut() else {
            return;
        };
        let mut done = None;
        let modal = egui::Modal::new(egui::Id::unique("bookmark-name")).show(ctx, |ui| {
            ui.set_max_width(480.0);
            ui.heading(if edit.rename {
                "ブックマークの名前"
            } else {
                "ブックマークに加える"
            });
            ui.add_space(6.0);
            ui.label(crate::width::sanitize(&edit.dir.display().to_string(), 1));
            ui.add_space(4.0);
            let r = ui.add(
                egui::TextEdit::singleline(&mut edit.text)
                    .char_limit(crate::bookmarks::MAX_NAME_CHARS)
                    .hint_text("名前（空ならパスを表示）")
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
                if ui.button("やめる (Esc)").clicked() {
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
                        .map(|_| "名前を変えました".to_owned())
                } else {
                    self.bookmarks.add(&edit.dir, name).map(|_| {
                        match self.bookmarks.number_of(&edit.dir).unwrap_or(0) {
                            n @ 1..=9 => {
                                format!("ブックマーク {n} に加えました（{n} キーで移れます）")
                            }
                            n => format!("ブックマーク {n} に加えました"),
                        }
                    })
                };
                self.message = match result {
                    Ok(m) => m,
                    Err(e) => format!("ブックマークを保存できません: {e}"),
                };
            }
            Some(false) => self.bm_name = None,
            None => {}
        }
    }
}

/// いまのフォルダを加えるキー（設定ファイルの add_bookmark）。
fn add_key() -> String {
    crate::config::get()
        .keys
        .label(crate::app::Key::AddBookmark)
        .unwrap_or_else(|| "Insert".to_owned())
}
