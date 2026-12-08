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
/// 拡大率の刻み。
const ZOOM_STEPS: [f32; 9] = [0.5, 0.67, 0.8, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];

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
    pub current_hit: Option<usize>,
    /// 各ページの上端（最後に全体の高さ）
    pub tops: Vec<f32>,
    layout_key: Option<(u32, u32)>,
    /// 一致が届いたら、このページ以降の最初の一致へ移る
    pub hit_after: Option<usize>,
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
            current_hit: None,
            tops: Vec::new(),
            layout_key: None,
            hit_after: None,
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
        let doc = self.renderer.open(path.clone());
        self.pdf = Some(PdfState::new(doc, path));
        self.pdf_search();
    }

    /// ページ内検索の語を pdfium にも渡す。
    pub(super) fn pdf_search(&mut self) {
        let Some(p) = &mut self.pdf else {
            return;
        };
        p.hits.clear();
        p.current_hit = None;
        p.hits_query.clear();
        if !self.searched.is_empty() {
            self.renderer.search(p.doc, self.searched.clone());
        }
    }

    pub(super) fn poll_pdf(&mut self, ctx: &egui::Context) {
        while let Some(r) = self.renderer.try_recv() {
            match r {
                Response::Ready(result) => {
                    self.pdfium = Some(result);
                    self.open_pdf_if_needed();
                }
                Response::Opened(doc, result) => {
                    let Some(p) = self.pdf.as_mut().filter(|p| p.doc == doc) else {
                        continue;
                    };
                    match result {
                        Ok(sizes) => p.sizes = Some(sizes),
                        Err(e) => p.failed = Some(e),
                    }
                    // 文字の表示で見ていた位置（横断検索の飛び先など）をページ表示でも保つ
                    if self.pdf_active() && self.scroll_to_item.is_none() {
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
                    let Some(p) = self.pdf.as_mut().filter(|p| p.doc == doc) else {
                        continue;
                    };
                    p.pending.retain(|&(pg, _)| pg != page);
                    if let Some(img) = image {
                        let tex = ctx.load_texture(
                            format!("pdf-{doc}-{page}"),
                            egui::ColorImage::from_rgba_unmultiplied(img.size, &img.rgba),
                            TextureOptions::LINEAR,
                        );
                        p.textures.insert(page, (width, tex));
                    }
                }
                Response::Hits { doc, query, hits } => {
                    let Some(p) = self.pdf.as_mut().filter(|p| p.doc == doc) else {
                        continue;
                    };
                    if query != self.searched {
                        continue;
                    }
                    p.hits = hits;
                    p.hits_query = query;
                    p.current_hit = None;
                    if let Some(page) = p.hit_after.take()
                        && let Some(i) = p.hits.iter().position(|h| h.page >= page)
                    {
                        p.current_hit = Some(i);
                        self.pdf_scroll_to_hit = true;
                    }
                }
            }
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
        } else if let Some(item) = self.scroll_to_item.take() {
            let page = self.view.page_of(item).min(sizes.len() - 1);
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
                    renderer.render(p.doc, page, want);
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
                    renderer.render(p.doc, next, want);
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
