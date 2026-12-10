//! GUI での PDF のページ表示。pdfium で描いたページの画像を縦に並べる。

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use eframe::egui::{
    self, Color32, Rect, ScrollArea, Stroke, TextureHandle, TextureOptions, Ui, pos2, vec2,
};

use super::Gui;
use super::pdf::{self, Response};
use crate::loader::Format;

/// ページの間の空き。
const PAGE_GAP: f32 = 12.0;
/// 画面の外でもテクスチャを残しておくページ数（前後それぞれ）。
const KEEP_PAGES: usize = 4;
/// 横断検索の結果を選んでから、次の結果を先読みするまでの時間（素早く移っている間は読まない）。
const PREFETCH_SETTLE: std::time::Duration = std::time::Duration::from_millis(150);
/// 拡大率の刻み。
const ZOOM_STEPS: [f32; 9] = [0.5, 0.67, 0.8, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];

/// 開いておく PDF の数（いま見ているものを除く）。描画スレッドの `OPEN_DOCS` より少なくする。
const CACHED_PDFS: usize = 5;

/// 開いている PDF のページ表示の状態。
pub(super) struct PdfState {
    pub doc: u64,
    pub path: PathBuf,
    /// 各ページの大きさ（ポイント）。開き終えるまでは None
    pub sizes: Option<Vec<[f32; 2]>>,
    pub failed: Option<String>,
    textures: HashMap<usize, (u32, TextureHandle)>,
    pending: HashSet<(usize, u32)>,
    pub hits: Vec<pdf::Hit>,
    pub hits_query: String,
    /// 一部のページだけの検索結果なら false
    hits_complete: bool,
    pub current_hit: Option<usize>,
    /// 各ページの上端（最後に全体の高さ）
    pub tops: Vec<f32>,
    layout_key: Option<(u32, u32)>,
    /// 一致が届いたら、このページ以降の最初の一致へ移る
    pub hit_after: Option<usize>,
    /// 別のファイルに移った時の位置（戻ってきたら、ここから見せる）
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
            tops: Vec::new(),
            layout_key: None,
            hit_after: None,
            saved_top: None,
        }
    }

    pub fn page_count(&self) -> usize {
        self.sizes.as_ref().map_or(0, Vec::len)
    }

    /// 縦位置 `y` にあるページ。
    pub fn page_at(&self, y: f32) -> usize {
        self.tops
            .partition_point(|&t| t <= y + 1.0)
            .saturating_sub(1)
            .min(self.page_count().saturating_sub(1))
    }
}

impl Gui {
    /// PDF をページの画像で表示しているか。
    pub(super) fn pdf_active(&self) -> bool {
        self.page_mode
            && matches!(self.pdfium, Some(Ok(())))
            && self.format == Some(Format::Pdf)
            && self
                .pdf
                .as_ref()
                .is_some_and(|p| Some(&p.path) == self.path.as_ref() && p.failed.is_none())
    }

    /// 別のファイルを開く前に、いまの PDF を取っておく。
    pub(super) fn stash_pdf(&mut self, next: &std::path::Path) {
        if self.pdf.as_ref().is_none_or(|p| p.path == next) {
            return;
        }
        let mut p = self.pdf.take().unwrap();
        // 開き終えていないものは取っておかない（描画スレッドも、続けて開いた時は最後のものしか開かない）
        if p.sizes.is_none() || p.failed.is_some() {
            self.renderer.close(p.doc);
            return;
        }
        // 取っておくのは、見ていたあたりのページの画像だけ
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

    /// 開き直す時などに、ファイルの PDF の状態を捨てる。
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

    /// 表示中のファイルが PDF なら、pdfium でも開く。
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
                // 先読みで開きかけたもの。描画スレッドが開かずに捨てたかもしれないので開き直す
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

    /// ページ内検索の語を pdfium にも渡す。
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

    /// 文書を探す（いま見ているものか、取っておいたもの）。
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
                    // 文字の表示で見ていた位置をページ表示でも保つ（飛び先がない時）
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
                    // 選んでいた一致は、全体の結果が届いても同じ箇所を指すようにする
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

    /// 横断検索の結果を選んだまま少し経ったら、次の結果の PDF を先に開いて描いておく。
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
            // 同じファイルの別のページなら、そのページを描いておく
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
                // 開き終えたものとして取っておく（大きさは Opened で届く）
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

    /// 次（前）の一致へ。ページ表示の時に使う。
    pub(super) fn pdf_step(&mut self, forward: bool) {
        let top_page = self.pdf_top_page();
        let Some(p) = &mut self.pdf else {
            return;
        };
        let n = p.hits.len();
        if n == 0 {
            if p.hits_query == self.searched && !self.searched.is_empty() {
                self.message = format!("「{}」は見つかりません", self.searched);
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

    pub(super) fn pdf_jump_page(&mut self, forward: bool) {
        let Some(p) = &self.pdf else {
            return;
        };
        let cur = p.page_at(self.view_top);
        let target = if forward {
            (cur + 1).min(p.page_count().saturating_sub(1))
        } else if p.tops.get(cur).is_some_and(|&t| self.view_top > t + 4.0) {
            cur
        } else {
            cur.saturating_sub(1)
        };
        if let Some(&t) = p.tops.get(target) {
            self.scroll_to_y = Some(t);
        }
    }

    pub(super) fn pdf_zoom_step(&mut self, larger: bool) {
        // 幅に合わせている時は、いまの見た目の倍率から始める
        let current = self.pdf_zoom.unwrap_or(self.pdf_fit_zoom);
        let next = if larger {
            ZOOM_STEPS.iter().copied().find(|&z| z > current * 1.01)
        } else {
            ZOOM_STEPS
                .iter()
                .rev()
                .copied()
                .find(|&z| z < current * 0.99)
        };
        if let Some(z) = next {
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
                ui.label("PDF を開いています…");
            });
            return;
        };
        if sizes.is_empty() {
            ui.label("ページがありません");
            return;
        }
        // 1ポイント = 96/72 画面ポイント（100% の時に実寸に近い大きさ）
        const PT: f32 = 96.0 / 72.0;
        let max_w = sizes.iter().map(|s| s[0]).fold(1.0, f32::max);
        let fit = (avail - 2.0 * PAGE_GAP) / (max_w * PT);
        self.pdf_fit_zoom = fit;
        let scale = zoom.unwrap_or(fit) * PT;
        self.pdf_render_width = (max_w * scale * ppp).round() as u32;
        let key = (scale.to_bits(), avail.to_bits());
        if p.layout_key != Some(key) {
            let mut y = PAGE_GAP;
            p.tops.clear();
            for s in &sizes {
                p.tops.push(y);
                y += s[1] * scale + PAGE_GAP;
            }
            p.tops.push(y);
            p.layout_key = Some(key);
        }
        let total = *p.tops.last().unwrap();
        let content_w = (max_w * scale + 2.0 * PAGE_GAP).max(avail);

        let mut area = ScrollArea::both()
            .id_salt(("pdf", p.path.clone()))
            .auto_shrink(false);
        // 移る先：一致した箇所、項目（文字表示での位置）、縦位置の順
        let hit_target = std::mem::take(&mut self.pdf_scroll_to_hit)
            .then(|| p.current_hit.map(|i| p.hits[i]))
            .flatten();
        if let Some(hit) = hit_target {
            let y = p.tops[hit.page] + hit.rect[1] * sizes[hit.page][1] * scale;
            area = area.vertical_scroll_offset((y - height * 0.3).max(0.0));
            let x = PAGE_GAP + hit.rect[0] * sizes[hit.page][0] * scale;
            if x > avail * 0.8 {
                area = area.horizontal_scroll_offset(x - avail * 0.3);
            }
        } else if let Some((page, rank)) = self.pdf_jump.take() {
            // 横断検索の結果から開いた：そのページの、何番目かの一致へ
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
                let hit = p.hits[i];
                let y = p.tops[page] + hit.rect[1] * sizes[page][1] * scale;
                area = area.vertical_scroll_offset((y - height * 0.3).max(0.0));
            } else {
                if !self.searched.is_empty() {
                    p.hit_after = Some(page);
                }
                area = area.vertical_scroll_offset(p.tops[page] - PAGE_GAP);
            }
        } else if let Some(y) = resume_pdf_offset(
            &mut self.resume,
            &self.view,
            self.loading.is_some(),
            &p.tops,
        ) {
            // 前に読んでいた位置へ
            self.scroll_to_item = None;
            self.scroll_to_y = None;
            area = area.vertical_scroll_offset(y.clamp(0.0, (total - height).max(0.0)));
        } else if let Some(item) = self.scroll_to_item.take() {
            let page = self.view.page_of(item).min(sizes.len() - 1);
            super::trace(|| format!("pdf scroll to page {page}"));
            // そのページに一致があれば、最初の一致へ
            if let Some(i) = p.hits.iter().position(|h| h.page == page) {
                p.current_hit = Some(i);
                let hit = p.hits[i];
                let y = p.tops[page] + hit.rect[1] * sizes[page][1] * scale;
                area = area.vertical_scroll_offset((y - height * 0.3).max(0.0));
            } else {
                if !self.searched.is_empty() && p.hits_query != self.searched {
                    p.hit_after = Some(page);
                }
                area = area.vertical_scroll_offset(p.tops[page] - PAGE_GAP);
            }
        } else if let Some(y) = self.scroll_to_y.take() {
            area = area.vertical_scroll_offset(y.clamp(0.0, (total - height).max(0.0)));
        }

        let renderer = &self.renderer;
        let out = area.show_viewport(ui, |ui, viewport| {
            ui.set_min_size(vec2(content_w, total));
            let origin = ui.min_rect().min;
            let first = p.page_at(viewport.min.y);
            let mut last = first;
            let visuals = ui.visuals().clone();
            for (page, size) in sizes.iter().enumerate().skip(first) {
                let top = p.tops[page];
                if top > viewport.max.y {
                    break;
                }
                last = page;
                let w = size[0] * scale;
                let h = size[1] * scale;
                let x = ((content_w - w) / 2.0).max(PAGE_GAP);
                let rect = Rect::from_min_size(origin + vec2(x, top), vec2(w, h));
                let painter = ui.painter();
                painter.rect_filled(
                    rect.expand(1.0),
                    0.0,
                    visuals.widgets.noninteractive.bg_stroke.color,
                );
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
                        "描画中…",
                        egui::FontId::proportional(16.0),
                        Color32::GRAY,
                    );
                }
                // 大きさが1割以上違えば描き直す
                let stale =
                    have.is_none_or(|tw| (tw as f32 - want as f32).abs() > want as f32 * 0.1);
                if stale && p.pending.insert((page, want)) {
                    renderer.render(p.doc, page, want, true);
                }
                // 一致した箇所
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
            // 次のページも先に描いておく
            let next = last + 1;
            if next < sizes.len() && !p.textures.contains_key(&next) {
                let want = ((sizes[next][0] * scale * ppp).round() as u32).max(16);
                if p.pending.insert((next, want)) {
                    renderer.render(p.doc, next, want, false);
                }
            }
            // 遠く離れたページの画像は捨てる
            p.textures
                .retain(|&page, _| page + KEEP_PAGES >= first && page <= last + KEEP_PAGES);
        });
        self.view_top = out.state.clamped_offset().y;
        self.view_height = out.inner_rect.height();
    }

    /// 文字の表示でいま上端にある項目。
    fn top_text_item(&self) -> usize {
        self.layout
            .tops
            .partition_point(|&t| t <= self.view_top + 1.0)
            .saturating_sub(1)
            .min(self.view.items.len().saturating_sub(1))
    }
}

/// 前に読んでいた位置（縦位置）。まだ決められなければ None。
fn resume_pdf_offset(
    resume: &mut Option<crate::positions::Position>,
    view: &super::view::View,
    loading: bool,
    tops: &[f32],
) -> Option<f32> {
    let r = (*resume)?;
    let pages = tops.len().checked_sub(1).filter(|&n| n > 0)?;
    let (page, frac) = match r.page {
        Some(pf) => pf,
        None if r.line > 0 => {
            // 文字の表示で覚えた位置：そのページが読めるまで待つ
            let reached = view.items.last().is_some_and(|i| i.line >= r.line);
            if !reached && loading {
                return None;
            }
            (view.page_of(view.item_at_line(r.line)), 0.0)
        }
        None => {
            *resume = None;
            return None;
        }
    };
    *resume = None;
    let page = page.min(pages - 1);
    let (top, bottom) = (tops[page], tops[page + 1]);
    Some(if frac > 0.0 {
        top + frac * (bottom - top)
    } else {
        top - PAGE_GAP
    })
}
