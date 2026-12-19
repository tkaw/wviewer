//! EPUB in the GUI. The EPUB is unpacked to a temporary folder and chapter XHTML is shown in a WebView.
//!
//! A bar with "previous chapter / contents / next chapter" sits above the chapter. Links in a chapter can lead to other chapters.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use eframe::egui::{self, Ui};

use super::Gui;
use crate::lang::pick;
use crate::loader::{self, Book};

/// The open EPUB.
pub(super) struct EpubState {
    /// The EPUB file
    pub file: PathBuf,
    /// Where it was unpacked
    pub dir: PathBuf,
    book: Arc<OnceLock<Result<Book, String>>>,
    /// Chapter being shown
    pub chapter: usize,
    /// Chapter, and place within it, to go to once the book is unpacked
    want: Option<(usize, Option<String>)>,
}

impl EpubState {
    pub fn book(&self) -> Option<&Book> {
        self.book.get().and_then(|b| b.as_ref().ok())
    }

    fn failed(&self) -> Option<&str> {
        self.book
            .get()
            .and_then(|b| b.as_ref().err())
            .map(String::as_str)
    }

    /// File of the chapter being shown.
    pub fn chapter_path(&self) -> Option<PathBuf> {
        let book = self.book()?;
        let name = book.chapters.get(self.chapter)?;
        Some(loader::chapter_path(&self.dir, name))
    }

    /// Which chapter the unpacked file `path` is.
    fn chapter_of(&self, path: &Path) -> Option<usize> {
        let book = self.book()?;
        book.chapters
            .iter()
            .position(|c| loader::chapter_path(&self.dir, c) == path)
    }
}

/// Whether a file is an EPUB (by extension).
pub(super) fn is_epub(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("epub"))
}

impl Gui {
    /// Whether the current file is an EPUB shown as rendered chapters.
    pub(super) fn epub_active(&self) -> bool {
        self.html_active() && self.path.as_deref().is_some_and(is_epub)
    }

    /// Open an EPUB (unpacking happens on a background thread). Does nothing if it is already open.
    fn epub_open(&mut self, ctx: &egui::Context) {
        let Some(path) = self.path.clone() else {
            return;
        };
        if self.epub.as_ref().is_some_and(|e| e.file == path) {
            return;
        }
        let book = Arc::new(OnceLock::new());
        // Unpack into a new folder of our own, made on every open (so other users cannot get there first)
        let dir = match crate::tempdir::create("wviewer-epub") {
            Ok(dir) => dir,
            Err(e) => {
                let _ = book.set(Err(tr!(
                    "Cannot create a temporary folder: {e}",
                    "一時フォルダを作れません: {e}"
                )));
                PathBuf::new()
            }
        };
        if !dir.as_os_str().is_empty() {
            let (book, path, dir, ctx) =
                (Arc::clone(&book), path.clone(), dir.clone(), ctx.clone());
            std::thread::Builder::new()
                .name("epub".into())
                .spawn(move || {
                    let r = loader::extract_epub(&path, &dir).map_err(|e| e.to_string());
                    let _ = book.set(r);
                    ctx.request_repaint();
                })
                .expect("thread");
        }
        if !dir.as_os_str().is_empty() && !self.epub_dirs.contains(&dir) {
            self.epub_dirs.push(dir.clone());
        }
        // Go to the chapter and scroll position read earlier
        let resume = self.resume.take();
        let chapter = resume.and_then(|r| r.page).map_or(0, |(c, _)| c);
        let want = (chapter, None);
        self.epub = Some(EpubState {
            file: path,
            dir,
            book,
            chapter: want.0,
            want: Some(want),
        });
        self.epub_resume_y = resume.and_then(|r| r.html_y);
    }

    /// Once the book is unpacked, decide which chapter to go to.
    fn epub_settle(&mut self) {
        let Some(e) = &mut self.epub else {
            return;
        };
        let Some(book) = e.book.get().and_then(|b| b.as_ref().ok()) else {
            return;
        };
        let Some((chapter, fragment)) = e.want.take() else {
            return;
        };
        let last = book.chapters.len().saturating_sub(1);
        e.chapter = chapter.min(last);
        let target = loader::chapter_path(&e.dir, &book.chapters[e.chapter]);
        if let Some(f) = fragment {
            self.html.open_fragment(&target, f);
        } else if let Some(y) = self.epub_resume_y.take() {
            self.html.restore_scroll(&target, y);
        }
    }

    /// Go to the `fragment` place in chapter `chapter`.
    pub(super) fn epub_goto(&mut self, chapter: usize, fragment: Option<String>) {
        if let Some(e) = &mut self.epub {
            e.want = Some((chapter, fragment));
        }
        self.epub_resume_y = None;
        self.epub_settle();
    }

    /// To the previous or next chapter.
    pub(super) fn epub_step(&mut self, forward: bool) {
        let Some(e) = &self.epub else {
            return;
        };
        let Some(book) = e.book() else {
            return;
        };
        let target = if forward {
            (e.chapter + 1).min(book.chapters.len().saturating_sub(1))
        } else {
            e.chapter.saturating_sub(1)
        };
        if target != e.chapter {
            self.epub_goto(target, None);
        }
    }

    /// If it is a link into the unpacked book, go to that chapter and return true.
    pub(super) fn epub_follow(&mut self, path: &Path, fragment: Option<String>) -> bool {
        let Some(e) = &self.epub else {
            return false;
        };
        if !path.starts_with(&e.dir) {
            return false;
        }
        match e.chapter_of(path) {
            Some(i) => self.epub_goto(i, fragment),
            None => {
                self.message = tr!(
                    "This link is to a file in the book that is not a chapter",
                    "本の中の、章ではないファイルへのリンクです"
                )
            }
        }
        true
    }

    /// File of the chapter being shown (what goes into the WebView). None if not ready yet.
    pub(super) fn epub_target(&self) -> Option<PathBuf> {
        self.epub
            .as_ref()
            .filter(|e| Some(&e.file) == self.path.as_ref())
            .and_then(EpubState::chapter_path)
    }

    /// Build the area that shows an EPUB chapter (the chapter bar, and the place the WebView is laid over).
    pub(super) fn epub_preview(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.epub_open(&ctx);
        // The WebView goes back to the earlier position when it opens the chapter
        self.resume = None;
        if let Some((c, f)) = self.epub_jump.take() {
            self.epub_goto(c, f);
        }
        self.epub_settle();
        let Some(e) = &self.epub else {
            return;
        };
        if let Some(err) = e.failed() {
            let err = err.to_owned();
            ui.colored_label(ui.visuals().error_fg_color, err);
            ui.label(pick(
                "P switches to text display",
                "P で文字の表示に切り替えられます",
            ));
            return;
        }
        let Some(book) = e.book() else {
            ui.centered_and_justified(|ui| {
                ui.spinner();
            });
            return;
        };
        let (chapter, count) = (e.chapter, book.chapters.len());
        let mut goto = None;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    chapter > 0,
                    egui::Button::new(pick("◀ Previous chapter", "◀ 前の章")),
                )
                .on_hover_text(pick("Previous chapter ([)", "前の章 ([)"))
                .clicked()
            {
                goto = Some((chapter - 1, None));
            }
            let current = crate::width::sanitize(&book.chapter_title(chapter), 1);
            egui::ComboBox::from_id_salt("epub-toc")
                .selected_text(&current)
                .width(ui.available_width().min(420.0) - 120.0)
                .height(500.0)
                .show_ui(ui, |ui| {
                    if book.toc.is_empty() {
                        for i in 0..count {
                            if ui
                                .selectable_label(
                                    i == chapter,
                                    crate::width::sanitize(&book.chapter_title(i), 1),
                                )
                                .clicked()
                            {
                                goto = Some((i, None));
                            }
                        }
                    }
                    for t in &book.toc {
                        let label = format!(
                            "{}{}",
                            "\u{3000}".repeat(t.depth),
                            crate::width::sanitize(&t.title, 1)
                        );
                        let here = t.chapter == chapter && t.fragment.is_none();
                        if ui.selectable_label(here, label).clicked() {
                            goto = Some((t.chapter, t.fragment.clone()));
                        }
                    }
                });
            if ui
                .add_enabled(
                    chapter + 1 < count,
                    egui::Button::new(pick("Next chapter ▶", "次の章 ▶")),
                )
                .on_hover_text(pick("Next chapter (])", "次の章 (])"))
                .clicked()
            {
                goto = Some((chapter + 1, None));
            }
            ui.weak(tr!("Chapter {}/{count}", "{}/{count} 章", chapter + 1));
        });
        if let Some((c, f)) = goto {
            self.epub_goto(c, f);
        }
        // In a narrow window the chapter bar is wider than the area and the area grows with it.
        // egui cuts off what does not fit, but the WebView is a window of its own, so keep it inside.
        let rect = ui.available_rect_before_wrap().intersect(ui.clip_rect());
        ui.allocate_rect(rect, egui::Sense::hover());
        self.html_rect = Some(rect);
    }

    /// Remove the unpacked folder on exit.
    pub(super) fn epub_cleanup(&mut self) {
        for dir in self.epub_dirs.drain(..) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
