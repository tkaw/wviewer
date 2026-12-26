//! PDF page view in the GUI. Page images drawn by pdfium are stacked vertically,
//! one per row or two side by side (`pdf_layout.rs`).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use eframe::egui::{
    self, Color32, Rect, ScrollArea, Stroke, TextureHandle, TextureOptions, Ui, pos2, vec2,
};

use super::Gui;
use super::pdf::{self, Response};
use super::pdf_layout::{Arrangement, PAGE_GAP, PageLayout, Pairing};
use crate::lang::pick;
use crate::loader::Format;

/// Pages whose textures are kept even off screen (before and after each).
const KEEP_PAGES: usize = 4;
/// Time after a cross-file search result is selected before the next result is read ahead (nothing is read while moving quickly).
const PREFETCH_SETTLE: std::time::Duration = std::time::Duration::from_millis(150);
/// Zoom step.
const ZOOM_STEPS: [f32; 9] = [0.5, 0.67, 0.8, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];

/// Number of PDFs kept open (not counting the one being viewed). Less than the drawing thread's `OPEN_DOCS`.
const CACHED_PDFS: usize = 5;

/// Page view state of an open PDF.
pub(super) struct PdfState {
    pub doc: u64,
    pub path: PathBuf,
    /// Size of each page (points). None until opened
    pub sizes: Option<Vec<[f32; 2]>>,
    pub failed: Option<String>,
    textures: HashMap<usize, (u32, TextureHandle)>,
    pending: HashSet<(usize, u32)>,
    pub hits: Vec<pdf::Hit>,
    pub hits_query: String,
    /// false for search results covering only some pages
    hits_complete: bool,
    pub current_hit: Option<usize>,
    /// Which pages go side by side (made again when the arrangement changes)
    pairing: Option<Pairing>,
    pub layout: Option<PageLayout>,
    layout_key: Option<(u32, u32)>,
    /// Vertical position when last drawn
    shown_top: f32,
    /// Page and position the view was kept at when the pages were last laid out again. While the reader has not moved,
    /// this page is kept, so switching back and forth does not drift to the other page of a pair
    anchor: Option<(usize, f32, f32)>,
    /// When matches arrive, go to the first match on or after this page
    pub hit_after: Option<usize>,
    /// Position when moving to another file (shown from here when coming back)
    saved_top: Option<f32>,
}

impl PdfState {
    fn new(doc: u64, path: PathBuf) -> Self {
        PdfState {
            doc,
            path,
            sizes: None,
            failed: None,
            textures: HashMap::new(),
            pending: HashSet::new(),
            hits: Vec::new(),
            hits_query: String::new(),
            hits_complete: false,
            current_hit: None,
            pairing: None,
            layout: None,
            layout_key: None,
            shown_top: 0.0,
            anchor: None,
            hit_after: None,
            saved_top: None,
        }
    }

    pub fn page_count(&self) -> usize {
        self.sizes.as_ref().map_or(0, Vec::len)
    }

    /// Page at vertical position `y` (the earlier one of two side by side).
    pub fn page_at(&self, y: f32) -> usize {
        self.pages_at(y).start
    }

    /// Pages in the row at vertical position `y`.
    pub fn pages_at(&self, y: f32) -> std::ops::Range<usize> {
        self.layout
            .as_ref()
            .and_then(|l| l.rows.get(l.row_at(y)))
            .map_or(0..0, |r| r.first..r.first + r.count)
    }
}

impl Gui {
    /// Whether the PDF is shown as page images.
    pub(super) fn pdf_active(&self) -> bool {
        self.page_mode
            && matches!(self.pdfium, Some(Ok(())))
            && self.format == Some(Format::Pdf)
            && self
                .pdf
                .as_ref()
                .is_some_and(|p| Some(&p.path) == self.path.as_ref() && p.failed.is_none())
    }

    /// Keep the current PDF before opening another file.
    pub(super) fn stash_pdf(&mut self, next: &std::path::Path) {
        if self.pdf.as_ref().is_none_or(|p| p.path == next) {
            return;
        }
        let mut p = self.pdf.take().unwrap();
        // Ones not fully opened are not kept (the drawing thread too opens only the last of several opened in a row)
        if p.sizes.is_none() || p.failed.is_some() {
            self.renderer.close(p.doc);
            return;
        }
        // Only images of the pages around where we were are kept
        let top = p.page_at(self.view_top);
        p.textures
            .retain(|&page, _| page + 1 >= top && page <= top + 2);
        p.pending.clear();
        p.saved_top = Some(self.view_top);
        self.pdf_cache.push(p);
        if self.pdf_cache.len() > CACHED_PDFS {
            let old = self.pdf_cache.remove(0);
            self.renderer.close(old.doc);
        }
    }

    /// Drop the file's PDF state, when reopening and so on.
    pub(super) fn forget_pdf(&mut self, path: &std::path::Path) {
        if self.pdf.as_ref().is_some_and(|p| p.path == path) {
            let p = self.pdf.take().unwrap();
            self.renderer.close(p.doc);
        }
        if let Some(i) = self.pdf_cache.iter().position(|p| p.path == path) {
            let p = self.pdf_cache.remove(i);
            self.renderer.close(p.doc);
        }
    }

    /// If the file shown is a PDF, open it with pdfium too.
    pub(super) fn open_pdf_if_needed(&mut self) {
        if self.format != Some(Format::Pdf) || !matches!(self.pdfium, Some(Ok(()))) {
            return;
        }
        let Some(path) = self.path.clone() else {
            return;
        };
        if self.pdf.as_ref().is_some_and(|p| p.path == path) {
            return;
        }
        if let Some(i) = self.pdf_cache.iter().position(|p| p.path == path) {
            let mut p = self.pdf_cache.remove(i);
            if p.sizes.is_none() {
                // One half-opened for read-ahead. The drawing thread may have dropped it without opening, so open it again
                self.renderer.close(p.doc);
                return self.open_pdf_if_needed();
            }
            if self.pdf_jump.is_none() {
                self.scroll_to_y = p.saved_top.take();
            }
            let same_query = p.hits_query == self.searched && p.hits_complete;
            self.pdf = Some(p);
            if !same_query {
                self.pdf_search();
            }
            return;
        }
        super::trace(|| format!("pdf open {}", path.display()));
        let doc = self.renderer.open(path.clone());
        self.pdf = Some(PdfState::new(doc, path));
        self.pdf_search();
    }

    /// Pass the in-page search term to pdfium too.
    pub(super) fn pdf_search(&mut self) {
        let jump = self.pdf_jump.map(|(page, _)| page);
        let Some(p) = &mut self.pdf else {
            return;
        };
        p.hits.clear();
        p.current_hit = None;
        p.hits_query.clear();
        p.hits_complete = false;
        if !self.searched.is_empty() {
            self.renderer.search(p.doc, self.searched.clone(), jump);
        }
    }

    /// Find a document (the one being viewed, or a kept one).
    fn pdf_state_mut(&mut self, doc: u64) -> Option<&mut PdfState> {
        if self.pdf.as_ref().is_some_and(|p| p.doc == doc) {
            return self.pdf.as_mut();
        }
        self.pdf_cache.iter_mut().find(|p| p.doc == doc)
    }

    pub(super) fn poll_pdf(&mut self, ctx: &egui::Context) {
        while let Some(r) = self.renderer.try_recv() {
            match r {
                Response::Ready(result) => {
                    self.pdfium = Some(result);
                    self.open_pdf_if_needed();
                }
                Response::Opened(doc, result) => {
                    super::trace(|| format!("pdf opened {doc}"));
                    let Some(p) = self.pdf_state_mut(doc) else {
                        continue;
                    };
                    match result {
                        Ok(sizes) => p.sizes = Some(sizes),
                        Err(e) => p.failed = Some(e),
                    }
                    // Keep the position seen in text display in page view too (when there is no jump target)
                    if self.pdf_active() && self.pdf_jump.is_none() && self.scroll_to_item.is_none()
                    {
                        let item = self.top_text_item();
                        if item > 0 {
                            self.scroll_to_item = Some(item);
                        }
                    }
                }
                Response::Page {
                    doc,
                    page,
                    width,
                    image,
                } => {
                    let Some(p) = self.pdf_state_mut(doc) else {
                        continue;
                    };
                    p.pending.retain(|&(pg, _)| pg != page);
                    super::trace(|| format!("pdf page {doc}/{page} w{width}"));
                    if let Some(img) = image {
                        let tex = ctx.load_texture(
                            format!("pdf-{doc}-{page}"),
                            egui::ColorImage::from_rgba_unmultiplied(img.size, &img.rgba),
                            TextureOptions::LINEAR,
                        );
                        p.textures.insert(page, (width, tex));
                    }
                }
                Response::Hits {
                    doc,
                    query,
                    hits,
                    complete,
                } => {
                    super::trace(|| format!("pdf hits {doc} {} complete={complete}", hits.len()));
                    let searched = self.searched.clone();
                    let Some(p) = self.pdf_state_mut(doc) else {
                        continue;
                    };
                    if query != searched {
                        continue;
                    }
                    // Keep the selected match pointing at the same place when the full results arrive
                    let current = p.current_hit.map(|i| p.hits[i]);
                    p.hits = hits;
                    p.hits_query = query;
                    p.hits_complete = complete;
                    p.current_hit = current.and_then(|c| p.hits.iter().position(|h| *h == c));
                    let mut scroll = false;
                    if let Some(page) = p.hit_after
                        && let Some(i) = p.hits.iter().position(|h| h.page >= page)
                    {
                        p.hit_after = None;
                        p.current_hit = Some(i);
                        scroll = true;
                    }
                    if scroll && self.pdf.as_ref().is_some_and(|p| p.doc == doc) {
                        self.pdf_scroll_to_hit = true;
                    }
                }
            }
        }
    }

    /// After a cross-file search result has been selected for a moment, open and draw the next result's PDF ahead.
    pub(super) fn prefetch_next_hit(&mut self) {
        if self.tab != super::LeftTab::Grep || !matches!(self.pdfium, Some(Ok(()))) {
            return;
        }
        let Some(at) = self.hit_selected_at else {
            return;
        };
        if at.elapsed() < PREFETCH_SETTLE {
            return;
        }
        self.hit_selected_at = None;
        let width = self.pdf_render_width;
        let current = self.path.clone();
        let next = self.grep.selected + 1;
        let Some(hit) = self.grep.hits.get(next) else {
            return;
        };
        let path = self.grep.files[hit.file].clone();
        let page = hit.page;
        if Some(&path) == current.as_ref() {
            // For another page of the same file, draw that page ahead
            if let Some(p) = &mut self.pdf
                && p.sizes.as_ref().is_some_and(|s| page < s.len())
                && !p.textures.contains_key(&page)
                && width > 0
                && p.pending.insert((page, width))
            {
                self.renderer.render(p.doc, page, width, false);
            }
            return;
        }
        if crate::loader::detect(&path).ok() != Some(Format::Pdf) {
            return;
        }
        super::trace(|| format!("prefetch {} page {page}", path.display()));
        let doc = match self.pdf_cache.iter().position(|p| p.path == path) {
            Some(i) => {
                let p = &mut self.pdf_cache[i];
                if p.textures.contains_key(&page) {
                    return;
                }
                p.doc
            }
            None => {
                let doc = self.renderer.open(path.clone());
                let mut p = PdfState::new(doc, path);
                // Keep it as fully opened (the size arrives with Opened)
                p.saved_top = None;
                self.pdf_cache.push(p);
                if self.pdf_cache.len() > CACHED_PDFS {
                    let old = self.pdf_cache.remove(0);
                    self.renderer.close(old.doc);
                }
                doc
            }
        };
        if width > 0 {
            if let Some(p) = self.pdf_cache.iter_mut().find(|p| p.doc == doc) {
                p.pending.insert((page, width));
            }
            self.renderer.render(doc, page, width, false);
        }
        if !self.searched.is_empty() {
            self.renderer.search(doc, self.searched.clone(), Some(page));
        }
    }

    /// To the next (previous) match. Used in page view.
    pub(super) fn pdf_step(&mut self, forward: bool) {
        let top_page = self.pdf_top_page();
        let Some(p) = &mut self.pdf else {
            return;
        };
        let n = p.hits.len();
        if n == 0 {
            if p.hits_query == self.searched && !self.searched.is_empty() {
                self.message = tr!("\"{}\" not found", "「{}」は見つかりません", self.searched);
            }
            return;
        }
        let i = match p.current_hit {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None if forward => p.hits.iter().position(|h| h.page >= top_page).unwrap_or(0),
            None => p
                .hits
                .iter()
                .rposition(|h| h.page < top_page)
                .unwrap_or(n - 1),
        };
        p.current_hit = Some(i);
        self.pdf_scroll_to_hit = true;
        self.message.clear();
    }

    pub(super) fn pdf_top_page(&self) -> usize {
        self.pdf.as_ref().map_or(0, |p| p.page_at(self.view_top))
    }

    /// To the next (previous) page, or pair of pages.
    pub(super) fn pdf_jump_page(&mut self, forward: bool) {
        let Some(l) = self.pdf.as_ref().and_then(|p| p.layout.as_ref()) else {
            return;
        };
        let cur = l.row_at(self.view_top);
        let target = if forward {
            (cur + 1).min(l.rows.len().saturating_sub(1))
        } else if l.rows.get(cur).is_some_and(|r| self.view_top > r.top + 4.0) {
            cur
        } else {
            cur.saturating_sub(1)
        };
        if let Some(r) = l.rows.get(target) {
            self.scroll_to_y = Some(r.top);
        }
    }

    /// Whether two pages are side by side and all of them is seen, so one screen down means the next pair.
    pub(super) fn pdf_whole_spread(&self) -> bool {
        self.pdf_active()
            && self.pdf_pages.two_pages
            && self
                .pdf
                .as_ref()
                .and_then(|p| p.layout.as_ref())
                .and_then(|l| l.rows.get(l.row_at(self.view_top)))
                .is_some_and(|r| r.height <= self.view_height)
    }

    /// Whether PDF pages are side by side now, so the order and the cover can be changed.
    fn spread_only(&mut self) -> bool {
        if self.pdf_pages.two_pages {
            return true;
        }
        self.message = pick(
            "This works in the two-page view (D)",
            "見開き表示 (D) の時に使えます",
        )
        .to_owned();
        false
    }

    /// D: one page per row / two pages side by side.
    pub(super) fn pdf_toggle_spread(&mut self) {
        self.pdf_pages.two_pages = !self.pdf_pages.two_pages;
        self.message.clear();
    }

    /// X: swap the left and right pages.
    pub(super) fn pdf_swap_sides(&mut self) {
        if self.spread_only() {
            self.pdf_pages.right_to_left = !self.pdf_pages.right_to_left;
        }
    }

    /// C: show the first page alone, or paired with the second.
    pub(super) fn pdf_toggle_cover(&mut self) {
        if self.spread_only() {
            self.pdf_pages.cover_alone = !self.pdf_pages.cover_alone;
        }
    }

    /// Buttons for the two-page view (right to left: cover, swap, two pages).
    pub(super) fn pdf_spread_buttons(&mut self, ui: &mut Ui) {
        if self.pdf_pages.two_pages {
            if ui
                .selectable_label(self.pdf_pages.cover_alone, pick("Cover", "表紙"))
                .on_hover_text(pick(
                    "Show the first page alone, as a cover. Changes which pages go side by side (C)",
                    "先頭ページを表紙として1ページだけで表示する。組になるページが1つずれる (C)",
                ))
                .clicked()
            {
                self.pdf_toggle_cover();
            }
            if ui
                .selectable_label(self.pdf_pages.right_to_left, "⇄")
                .on_hover_text(pick(
                    "Swap left and right: the earlier page on the right, for vertical Japanese and manga (X)",
                    "左右を入れ替える。先のページを右に置く（縦書きの本や漫画など） (X)",
                ))
                .clicked()
            {
                self.pdf_swap_sides();
            }
        }
        if ui
            .selectable_label(self.pdf_pages.two_pages, pick("Two pages", "見開き"))
            .on_hover_text(pick(
                "Two pages side by side / one page (D)",
                "2ページを左右に並べる / 1ページずつ (D)",
            ))
            .clicked()
        {
            self.pdf_toggle_spread();
        }
    }

    pub(super) fn pdf_zoom_step(&mut self, larger: bool) {
        // When fitted to the window, start from the current visible zoom
        let current = self.pdf_zoom.unwrap_or(self.pdf_fit_zoom);
        if let Some(z) = super::next_zoom(&ZOOM_STEPS, current, larger) {
            self.pdf_zoom = Some(z);
        }
    }

    pub(super) fn pdf_preview(&mut self, ui: &mut Ui) {
        let scrollbar = ui.spacing().scroll.bar_width + ui.spacing().scroll.bar_outer_margin + 8.0;
        let avail = (ui.available_width() - scrollbar).max(100.0);
        let height = ui.available_height();
        let ppp = ui.ctx().pixels_per_point();
        let zoom = self.pdf_zoom;
        let Some(p) = self.pdf.as_mut() else {
            return;
        };
        let Some(sizes) = p.sizes.clone() else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(pick("Opening the PDF…", "PDF を開いています…"));
            });
            return;
        };
        if sizes.is_empty() {
            ui.label(pick("No pages", "ページがありません"));
            return;
        }
        // 1 point = 96/72 screen points (close to real size at 100%)
        const PT: f32 = 96.0 / 72.0;
        let how = self.pdf_pages;
        if p.pairing.as_ref().is_none_or(|g| g.how() != how) {
            p.pairing = Some(Pairing::new(&sizes, how));
            p.layout_key = None;
        }
        let pairing = p.pairing.as_ref().unwrap();
        let mut fit = (avail - 2.0 * PAGE_GAP) / (pairing.extent[0] * PT);
        if how.two_pages {
            // An open book is seen whole, not only as wide as the window
            fit = fit.min((height - PAGE_GAP).max(100.0) / (pairing.extent[1] * PT));
        }
        self.pdf_fit_zoom = fit;
        let scale = zoom.unwrap_or(fit) * PT;
        self.pdf_render_width = (pairing.page_width * scale * ppp).round() as u32;
        let key = (scale.to_bits(), avail.to_bits());
        let mut start_x = None;
        if p.layout_key != Some(key) {
            let new = pairing.place(&sizes, scale, avail);
            start_x = new.start_x(p.layout.as_ref());
            // Stay at the same place in the same page when the size or the pairs change
            if let Some(old) = &p.layout {
                let y = self.scroll_to_y.unwrap_or(p.shown_top);
                let (page, frac) = match p.anchor {
                    Some((page, frac, at)) if (at - y).abs() < 1.0 => (page, frac),
                    _ => old.position(y),
                };
                let y = new.offset(page, frac);
                let y = y.clamp(0.0, (new.height - height).max(0.0));
                p.anchor = Some((page, frac, y));
                self.scroll_to_y = Some(y);
            }
            p.layout = Some(new);
            p.layout_key = Some(key);
            // egui springs back to the range of the last frame, which would undo a move past the end of the old layout
            ui.spacing_mut().scroll.kinetic.rubber_band = false;
        }
        let layout = p.layout.as_ref().unwrap();
        let (total, content_w) = (layout.height, layout.width);
        let max_y = (total - height).max(0.0);

        let mut area = ScrollArea::both()
            .id_salt(("pdf", p.path.clone()))
            .auto_shrink(false);
        if let Some(x) = self.scroll_to_x.take().or(start_x) {
            area = area.horizontal_scroll_offset(x.clamp(0.0, (content_w - avail).max(0.0)));
        }
        // Scroll so that a match is seen
        let to_hit = |area: ScrollArea, hit: pdf::Hit| {
            // Two pages that fit in the window are shown whole, not cut to bring the match up
            let row = layout.rows[layout.row_of(hit.page)];
            if how.two_pages && content_w <= avail && row.height <= height {
                return area.vertical_scroll_offset(layout.offset(hit.page, 0.0).min(max_y));
            }
            let [left, top, w, h] = layout.pages[hit.page];
            let area = area.vertical_scroll_offset((top + hit.rect[1] * h - height * 0.3).max(0.0));
            if content_w <= avail {
                return area;
            }
            let x = left + hit.rect[0] * w;
            area.horizontal_scroll_offset(if x > avail * 0.8 {
                (x - avail * 0.3).min(content_w - avail)
            } else {
                0.0
            })
        };
        // Where to go: the match, then the item (position in text display), then the vertical position
        let hit_target = std::mem::take(&mut self.pdf_scroll_to_hit)
            .then(|| p.current_hit.map(|i| p.hits[i]))
            .flatten();
        if let Some(hit) = hit_target {
            self.scroll_to_y = None;
            area = to_hit(area, hit);
        } else if let Some((page, rank)) = self.pdf_jump.take() {
            // Opened from cross-file search results: to the given match on that page
            self.scroll_to_item = None;
            self.scroll_to_y = None;
            self.jump_line = None;
            let page = page.min(sizes.len() - 1);
            super::trace(|| format!("pdf jump to page {page}"));
            let on_page: Vec<usize> = (0..p.hits.len())
                .filter(|&i| p.hits[i].page == page)
                .collect();
            if let Some(&i) = on_page.get(rank).or(on_page.last()) {
                p.current_hit = Some(i);
                area = to_hit(area, p.hits[i]);
            } else {
                if !self.searched.is_empty() {
                    p.hit_after = Some(page);
                }
                area = area.vertical_scroll_offset(layout.offset(page, 0.0));
            }
        } else if let Some((page, frac)) =
            resume_page(&mut self.resume, &self.view, self.loading.is_some())
        {
            // To the earlier reading position
            self.scroll_to_item = None;
            self.scroll_to_y = None;
            area = area.vertical_scroll_offset(layout.offset(page, frac).clamp(0.0, max_y));
        } else if let Some(item) = self.scroll_to_item.take() {
            self.scroll_to_y = None;
            let page = self.view.page_of(item).min(sizes.len() - 1);
            super::trace(|| format!("pdf scroll to page {page}"));
            // If the page has matches, to the first one
            if let Some(i) = p.hits.iter().position(|h| h.page == page) {
                p.current_hit = Some(i);
                area = to_hit(area, p.hits[i]);
            } else {
                if !self.searched.is_empty() && p.hits_query != self.searched {
                    p.hit_after = Some(page);
                }
                area = area.vertical_scroll_offset(layout.offset(page, 0.0));
            }
        } else if let Some(y) = self.scroll_to_y.take() {
            area = area.vertical_scroll_offset(y.clamp(0.0, max_y));
        }

        let renderer = &self.renderer;
        let out = area.show_viewport(ui, |ui, viewport| {
            ui.set_min_size(vec2(content_w, total));
            let origin = ui.min_rect().min;
            let first_row = layout.row_at(viewport.min.y);
            let last_row = layout.rows[first_row..]
                .iter()
                .take_while(|r| r.top <= viewport.max.y)
                .count()
                .max(1)
                + first_row
                - 1;
            let first = layout.rows[first_row].first;
            let last = layout.rows[last_row].first + layout.rows[last_row].count - 1;
            let visuals = ui.visuals().clone();
            let rect_of = |page: usize| {
                let [x, y, w, h] = layout.pages[page];
                Rect::from_min_size(origin + vec2(x, y), vec2(w, h))
            };
            // Frames first, so the frame of one page does not cover the edge of the page beside it
            for page in first..=last {
                ui.painter().rect_filled(
                    rect_of(page).expand(1.0),
                    0.0,
                    visuals.widgets.noninteractive.bg_stroke.color,
                );
            }
            for page in first..=last {
                let rect = rect_of(page);
                let (w, h) = (rect.width(), rect.height());
                let painter = ui.painter();
                painter.rect_filled(rect, 0.0, Color32::WHITE);
                let want = ((w * ppp).round() as u32).max(16);
                let have = p.textures.get(&page).map(|(tw, _)| *tw);
                if let Some((_, tex)) = p.textures.get(&page) {
                    painter.image(
                        tex.id(),
                        rect,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    painter.text(
                        rect.center_top() + vec2(0.0, 40.0),
                        egui::Align2::CENTER_CENTER,
                        pick("Drawing…", "描画中…"),
                        egui::FontId::proportional(16.0),
                        Color32::GRAY,
                    );
                }
                // Draw again if the size differs by 10% or more
                let stale =
                    have.is_none_or(|tw| (tw as f32 - want as f32).abs() > want as f32 * 0.1);
                if stale && p.pending.insert((page, want)) {
                    renderer.render(p.doc, page, want, true);
                }
                // Matches
                for (i, hit) in p.hits.iter().enumerate().filter(|(_, h)| h.page == page) {
                    let r = Rect::from_min_max(
                        rect.min + vec2(hit.rect[0] * w, hit.rect[1] * h),
                        rect.min + vec2(hit.rect[2] * w, hit.rect[3] * h),
                    )
                    .expand(1.5);
                    let current = p.current_hit == Some(i);
                    let fill = if current {
                        Color32::from_rgba_unmultiplied(255, 120, 0, 110)
                    } else {
                        Color32::from_rgba_unmultiplied(255, 220, 0, 90)
                    };
                    painter.rect_filled(r, 2.0, fill);
                    if current {
                        painter.rect_stroke(
                            r,
                            2.0,
                            Stroke::new(1.5, Color32::from_rgb(230, 90, 0)),
                            egui::StrokeKind::Outside,
                        );
                    }
                }
            }
            // Draw the next row ahead too
            let ahead = layout.rows.get(last_row + 1);
            for next in ahead.map_or(0..0, |r| r.first..r.first + r.count) {
                if p.textures.contains_key(&next) {
                    continue;
                }
                let want = ((sizes[next][0] * scale * ppp).round() as u32).max(16);
                if p.pending.insert((next, want)) {
                    renderer.render(p.doc, next, want, false);
                }
            }
            // Drop images of pages far away
            p.textures
                .retain(|&page, _| page + KEEP_PAGES >= first && page <= last + KEEP_PAGES);
        });
        self.view_top = out.state.clamped_offset().y;
        self.view_height = out.inner_rect.height();
        self.view_left = out.state.clamped_offset().x;
        self.view_width = out.inner_rect.width();
        p.shown_top = self.view_top;
    }

    /// Item at the top in text display now.
    fn top_text_item(&self) -> usize {
        self.layout
            .tops
            .partition_point(|&t| t <= self.view_top + 1.0)
            .saturating_sub(1)
            .min(self.view.items.len().saturating_sub(1))
    }
}

/// The two-page view as set in the config file, at startup.
pub(super) fn configured_pages() -> Arrangement {
    let c = crate::config::get();
    Arrangement {
        two_pages: c.two_pages,
        right_to_left: c.right_to_left,
        cover_alone: c.cover_alone,
    }
}

/// Earlier reading position (page and how far down it). None if it cannot be decided yet.
fn resume_page(
    resume: &mut Option<crate::positions::Position>,
    view: &super::view::View,
    loading: bool,
) -> Option<(usize, f32)> {
    let r = (*resume)?;
    let found = match r.page {
        Some(pf) => Some(pf),
        None if r.line > 0 => {
            // Position remembered in text display: wait until that page has been read
            let reached = view.items.last().is_some_and(|i| i.line >= r.line);
            if !reached && loading {
                return None;
            }
            Some((view.page_of(view.item_at_line(r.line)), 0.0))
        }
        None => None,
    };
    *resume = None;
    found
}
