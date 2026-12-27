//! Recently viewed files in the GUI (the "Recent" tab in the left panel).
//!
//! Keys are the same as in the TUI: `o` lists them; in the list, typing filters, ↑↓ select, Enter opens the file,
//! Delete removes it from the list, Esc goes back to the file list.

use std::path::Path;
use std::time::Duration;

use eframe::egui::{self, Align, Key, Layout, RichText, ScrollArea, Ui, vec2};

use super::{Gui, LeftTab, Pane};
use crate::lang::pick;
use crate::recent::RecentList;

/// State of the recent files tab.
#[derive(Default)]
pub(super) struct RecentTab {
    pub(super) list: RecentList,
    /// Move into the filter field on the next draw
    focus_filter: bool,
    /// Whether the filter field is being typed in (as of the previous draw)
    filter_focused: bool,
    pub(super) scroll: bool,
}

impl Gui {
    /// Start timing the file now shown. Files unpacked from an EPUB are removed on exit, so they are not recorded.
    pub(super) fn watch_recent(&mut self, path: &Path) {
        let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let unpacked = !self.epub_dirs.is_empty()
            && self
                .epub_dirs
                .iter()
                .any(|d| real(path).starts_with(real(d)));
        self.recent.watch((!unpacked).then_some(path));
    }

    /// Add the file shown to the recent files if it has been shown long enough. Returns how long is still to wait.
    pub(super) fn note_recent(&mut self) -> Option<Duration> {
        // Not before anything of it was read
        self.format?;
        self.recent.note();
        self.recent.wait()
    }

    /// Open the tab with the list as it is now.
    pub(super) fn open_recent_list(&mut self) {
        if !self.recent.enabled() {
            self.message = pick(
                "Recent files are off (recent_seconds in the config file)",
                "最近見たファイルは記録しない設定です（設定ファイルの recent_seconds）",
            )
            .to_owned();
            return;
        }
        let (list, problem) = self.recent.list(self.path.as_deref());
        if let Some(p) = problem {
            self.message = p;
        }
        self.recent_tab = RecentTab {
            list,
            focus_filter: true,
            scroll: true,
            ..RecentTab::default()
        };
        self.tab = LeftTab::Recent;
        self.show_left = true;
        self.pane = Pane::List;
    }

    /// Keys that work in the tab, also while typing in the filter field. true if handled.
    pub(super) fn recent_key(&mut self, key: Key, typing: bool) -> bool {
        // Leave it alone while typing in a field other than the filter (in-page search and so on)
        if self.tab != LeftTab::Recent || (typing && !self.recent_tab.filter_focused) {
            return false;
        }
        match key {
            Key::ArrowUp | Key::ArrowDown => {
                self.recent_tab
                    .list
                    .step(if key == Key::ArrowUp { -1 } else { 1 });
                self.recent_tab.scroll = true;
            }
            Key::Enter => self.open_chosen_recent(),
            Key::Escape => self.tab = LeftTab::Files,
            // Only when the field is empty, so as not to fight with Delete erasing filter text
            Key::Delete if !typing || self.recent_tab.list.filter.is_empty() => {
                self.remove_chosen_recent()
            }
            _ => return false,
        }
        true
    }

    /// Open the chosen file, with its folder in the file list, and move to the body.
    fn open_chosen_recent(&mut self) {
        let Some(path) = self.recent_tab.list.chosen() else {
            return;
        };
        if !path.is_file() {
            self.message = tr!("Not found: {}", "見つかりません: {}", path.display());
            return;
        }
        self.tab = LeftTab::Files;
        self.jump_line = None;
        self.pdf_jump = None;
        self.open_path(&path);
        self.pane = Pane::Body;
    }

    fn remove_chosen_recent(&mut self) {
        let Some(path) = self.recent_tab.list.chosen() else {
            return;
        };
        self.message = match self.recent.remove(&path) {
            Ok(()) => {
                self.recent_tab.list.items.retain(|f| f.path != path);
                tr!(
                    "Removed from the recent files: {}",
                    "最近見たファイルから外しました: {}",
                    path.display()
                )
            }
            Err(e) => tr!(
                "Cannot save the recent files: {e}",
                "最近見たファイルを保存できません: {e}"
            ),
        };
    }

    /// List of recent files in the left panel.
    pub(super) fn recent_list(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add_enabled_ui(self.recent_tab.list.chosen().is_some(), |ui| {
                if ui
                    .button(pick("Open", "開く"))
                    .on_hover_text(pick(
                        "Open (Enter or double-click)",
                        "開く (Enter かダブルクリック)",
                    ))
                    .clicked()
                {
                    self.open_chosen_recent();
                }
                if ui
                    .small_button(pick("Remove", "外す"))
                    .on_hover_text(pick(
                        "Remove from the list. The file itself is not deleted (Delete)",
                        "一覧から外す。ファイルそのものは消しません (Delete)",
                    ))
                    .clicked()
                {
                    self.remove_chosen_recent();
                }
            });
        });
        let tab = &mut self.recent_tab;
        let filter = ui.add(
            egui::TextEdit::singleline(&mut tab.list.filter)
                .id_salt("recent-filter")
                .hint_text(pick("Filter (name, path)", "絞り込み（名前・パス）"))
                .desired_width(f32::INFINITY),
        );
        if std::mem::take(&mut tab.focus_filter) {
            filter.request_focus();
        }
        if filter.changed() {
            tab.list.selected = 0;
        }
        tab.filter_focused = filter.has_focus();
        ui.add_space(4.0);

        let matches = tab.list.matches();
        if matches.is_empty() {
            ui.weak(if tab.list.items.is_empty() {
                tr!(
                    "No recent files.\nA file is listed once it has been shown for {} seconds.",
                    "最近見たファイルはありません。\n{} 秒以上続けて表示したファイルが載ります。",
                    crate::config::get().recent_seconds
                )
            } else {
                pick("No matches", "一致するものはありません").to_owned()
            });
            return;
        }
        let selected = tab.list.selected.min(matches.len() - 1);
        let scroll = std::mem::take(&mut tab.scroll);
        let mut clicked = None;
        let mut double = false;
        ScrollArea::vertical()
            .id_salt("recent")
            .auto_shrink(false)
            .show(ui, |ui| {
                for (row, f) in matches.iter().enumerate() {
                    // Invisible and direction-changing characters become visible symbols, marked with ! as in the file list
                    let raw = f.name();
                    let name = crate::width::sanitize(&raw, 1);
                    let suspicious = crate::sanitize::is_suspicious(&raw);
                    let mark = if suspicious { "! " } else { "" };
                    let mut text = if f.missing {
                        RichText::new(tr!(
                            "{mark}📄 {name} (not found)",
                            "{mark}📄 {name}（見つかりません）"
                        ))
                        .weak()
                    } else {
                        RichText::new(format!("{mark}📄 {name}"))
                    };
                    if suspicious {
                        text = text.color(ui.visuals().warn_fg_color);
                    }
                    let r = ui
                        .add(
                            egui::Button::selectable(row == selected, text)
                                .truncate()
                                .min_size(vec2(ui.available_width(), 0.0)),
                        )
                        .on_hover_text(crate::width::sanitize(&f.path.display().to_string(), 1));
                    // The folder under the name, as files in different folders often share a name
                    let folder = ui
                        .allocate_ui_with_layout(
                            vec2(ui.available_width(), 10.0),
                            Layout::left_to_right(Align::Min),
                            |ui| {
                                ui.add_space(24.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(crate::width::sanitize(&f.folder(), 1))
                                            .weak()
                                            .small(),
                                    )
                                    .truncate()
                                    .selectable(false)
                                    .sense(egui::Sense::click()),
                                )
                            },
                        )
                        .inner;
                    let r = r | folder;
                    if r.clicked() || r.double_clicked() {
                        clicked = Some(row);
                    }
                    double |= r.double_clicked();
                    if row == selected && scroll {
                        r.scroll_to_me(None);
                    }
                }
            });
        if let Some(row) = clicked {
            self.recent_tab.list.selected = row;
        }
        if double {
            self.open_chosen_recent();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recent::Recent;

    #[test]
    fn files_viewed_are_listed_and_enter_opens_the_one_before() {
        let dir = crate::tempdir::create("wviewer-test").unwrap();
        let dir = dir.canonicalize().unwrap();
        std::fs::write(dir.join("a.txt"), "a\n").unwrap();
        std::fs::write(dir.join("b.txt"), "b\n").unwrap();
        let ctx = egui::Context::default();
        let mut gui = Gui::new(&ctx, &dir, String::new());
        gui.recent = Recent::at(None, Some(Duration::ZERO));
        for name in ["a.txt", "b.txt"] {
            gui.open_path(&dir.join(name));
            assert_eq!(gui.note_recent(), None, "nothing read yet");
            for _ in 0..1000 {
                gui.poll();
                if gui.loading.is_none() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            gui.note_recent();
        }
        gui.open_recent_list();
        assert_eq!(gui.recent_tab.list.items.len(), 2);
        assert!(gui.recent_key(Key::Enter, false));
        assert_eq!(gui.path, Some(dir.join("a.txt")));
        assert!(gui.tab == LeftTab::Files && gui.pane == Pane::Body);

        // A file unpacked from an EPUB is gone after exit, so it is not timed
        gui.epub_dirs.push(dir.clone());
        gui.watch_recent(&dir.join("b.txt"));
        assert_eq!(gui.recent.wait(), None);
        gui.epub_dirs.clear();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
