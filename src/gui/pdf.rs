//! PDF をページの画像として描く（PDF リーダーのような表示）。
//!
//! 描画には pdfium を使う。pdfium は実行時に読み込み、見つからなければ文字だけの表示のままにする。
//! pdfium の呼び出しはすべて専用のスレッドで行い、描けたページから画面に渡す。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use pdfium_render::prelude::*;

/// 描くページの最大幅（ピクセル）。
const MAX_RENDER_WIDTH: u32 = 4000;

/// 一致した箇所。ページ番号と、ページの左上を (0, 0)、右下を (1, 1) とした矩形。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub page: usize,
    pub rect: [f32; 4],
}

/// 描いたページ。
pub struct PageImage {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}

enum Request {
    Open(u64, PathBuf),
    Render { doc: u64, page: usize, width: u32 },
    Search { doc: u64, query: String },
}

pub enum Response {
    /// pdfium を読み込めたか（読めなければ理由）
    Ready(Result<(), String>),
    /// ページの大きさ（ポイント）
    Opened(u64, Result<Vec<[f32; 2]>, String>),
    Page {
        doc: u64,
        page: usize,
        width: u32,
        image: Option<PageImage>,
    },
    Hits {
        doc: u64,
        query: String,
        hits: Vec<Hit>,
    },
}

pub struct Renderer {
    requests: Sender<Request>,
    responses: Receiver<Response>,
    next_doc: u64,
}

impl Renderer {
    /// 描画スレッドを起こす。`wake` は知らせを送った後に呼ぶ。
    pub fn new(wake: impl Fn() + Send + 'static) -> Self {
        let (requests, req_rx) = mpsc::channel();
        let (resp_tx, responses) = mpsc::channel();
        std::thread::Builder::new()
            .name("pdfium".into())
            .spawn(move || {
                let send = |r: Response| {
                    let ok = resp_tx.send(r).is_ok();
                    wake();
                    ok
                };
                let pdfium = match bind() {
                    Ok(p) => {
                        send(Response::Ready(Ok(())));
                        p
                    }
                    Err(e) => {
                        send(Response::Ready(Err(e)));
                        return;
                    }
                };
                serve(&pdfium, req_rx, &send);
            })
            .expect("PDF の描画スレッドを起動できません");
        Renderer {
            requests,
            responses,
            next_doc: 0,
        }
    }

    /// PDF を開く。戻り値はこの文書の番号で、以後の依頼と知らせに付く。
    pub fn open(&mut self, path: PathBuf) -> u64 {
        self.next_doc += 1;
        let _ = self.requests.send(Request::Open(self.next_doc, path));
        self.next_doc
    }

    pub fn render(&self, doc: u64, page: usize, width: u32) {
        let _ = self.requests.send(Request::Render {
            doc,
            page,
            width: width.clamp(16, MAX_RENDER_WIDTH),
        });
    }

    pub fn search(&self, doc: u64, query: String) {
        let _ = self.requests.send(Request::Search { doc, query });
    }

    pub fn try_recv(&self) -> Option<Response> {
        self.responses.try_recv().ok()
    }
}

/// pdfium を探して読み込む。
///
/// 1. 環境変数 `WVIEWER_PDFIUM`（ライブラリのファイルか、それを置いたディレクトリ）
/// 2. wviewer の実行ファイルと同じディレクトリ（と、その下の lib）
/// 3. 設定ファイルと同じディレクトリ
/// 4. システムのライブラリ
fn bind() -> Result<Pdfium, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(v) = std::env::var_os("WVIEWER_PDFIUM") {
        let p = PathBuf::from(v);
        if p.is_dir() {
            candidates.push(Pdfium::pdfium_platform_library_name_at_path(&p));
        } else {
            candidates.push(p);
        }
    }
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    {
        candidates.push(Pdfium::pdfium_platform_library_name_at_path(&dir));
        candidates.push(Pdfium::pdfium_platform_library_name_at_path(
            &dir.join("lib"),
        ));
    }
    if let Some(dir) = crate::config::path().and_then(|p| p.parent().map(Path::to_path_buf)) {
        candidates.push(Pdfium::pdfium_platform_library_name_at_path(&dir));
    }
    if let Some(path) = candidates.iter().find(|p| p.is_file()) {
        return Pdfium::bind_to_library(path)
            .map(Pdfium::new)
            .map_err(|e| format!("{} を読み込めません: {e}", path.display()));
    }
    Pdfium::bind_to_system_library()
        .map(Pdfium::new)
        .map_err(|_| "pdfium が見つかりません".to_owned())
}

fn serve(pdfium: &Pdfium, requests: Receiver<Request>, send: &dyn Fn(Response) -> bool) {
    let mut doc: Option<(u64, PdfDocument)> = None;
    while let Ok(first) = requests.recv() {
        // 溜まった依頼をまとめて受け取り、新しい文書を開いたら古い文書の依頼は捨てる
        let mut batch = vec![first];
        while let Ok(r) = requests.try_recv() {
            batch.push(r);
        }
        if let Some(i) = batch.iter().rposition(|r| matches!(r, Request::Open(..))) {
            batch.drain(..i);
        }
        // 同じページの描画は最後の依頼だけ、検索も最後の依頼だけ行う
        let mut renders: Vec<(usize, u32)> = Vec::new();
        let mut last_width: HashMap<usize, u32> = HashMap::new();
        let mut search = None;
        for r in batch {
            match r {
                Request::Open(id, path) => {
                    doc = None;
                    let opened = pdfium
                        .load_pdf_from_file(&path, None)
                        .map_err(|e| format!("PDF を開けません: {e}"));
                    let sizes = opened.as_ref().map_err(Clone::clone).map(|d| {
                        d.pages()
                            .iter()
                            .map(|p| [p.width().value, p.height().value])
                            .collect::<Vec<_>>()
                    });
                    if !send(Response::Opened(id, sizes)) {
                        return;
                    }
                    if let Ok(d) = opened {
                        doc = Some((id, d));
                    }
                }
                Request::Render {
                    doc: id,
                    page,
                    width,
                } if doc.as_ref().is_some_and(|(d, _)| *d == id) => {
                    if last_width.insert(page, width).is_none() {
                        renders.push((page, width));
                    }
                }
                Request::Search { doc: id, query }
                    if doc.as_ref().is_some_and(|(d, _)| *d == id) =>
                {
                    search = Some(query);
                }
                _ => {}
            }
        }
        let Some((id, d)) = &doc else {
            continue;
        };
        // 検索は描画より先に（一致箇所へすぐ移れるように）
        if let Some(query) = search {
            let hits = search_all(d, &query);
            if !send(Response::Hits {
                doc: *id,
                query,
                hits,
            }) {
                return;
            }
        }
        for (page, _) in renders {
            let width = last_width[&page];
            let image = render_page(d, page, width);
            if !send(Response::Page {
                doc: *id,
                page,
                width,
                image,
            }) {
                return;
            }
        }
    }
}

fn render_page(doc: &PdfDocument, page: usize, width: u32) -> Option<PageImage> {
    let page = doc.pages().get(page as PdfPageIndex).ok()?;
    let config = PdfRenderConfig::new()
        .set_target_width(width as Pixels)
        .render_form_data(true);
    let bitmap = page.render_with_config(&config).ok()?;
    Some(PageImage {
        size: [bitmap.width() as usize, bitmap.height() as usize],
        rgba: bitmap.as_rgba_bytes(),
    })
}

fn search_all(doc: &PdfDocument, query: &str) -> Vec<Hit> {
    let mut hits = Vec::new();
    if query.is_empty() {
        return hits;
    }
    let options = PdfSearchOptions::new();
    for (i, page) in doc.pages().iter().enumerate() {
        let (w, h) = (page.width().value, page.height().value);
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        let Ok(text) = page.text() else {
            continue;
        };
        let Ok(search) = text.search(query, &options) else {
            continue;
        };
        for segments in search.iter(PdfSearchDirection::SearchForward) {
            // 1つの一致が複数行にまたがれば、行ごとの矩形になる。まとめて1つの矩形にする
            let mut rect: Option<[f32; 4]> = None;
            for seg in segments.iter() {
                let b = seg.bounds();
                let r = [
                    b.left().value / w,
                    1.0 - b.top().value / h,
                    b.right().value / w,
                    1.0 - b.bottom().value / h,
                ];
                rect = Some(match rect {
                    None => r,
                    Some(a) => [
                        a[0].min(r[0]),
                        a[1].min(r[1]),
                        a[2].max(r[2]),
                        a[3].max(r[3]),
                    ],
                });
            }
            if let Some(rect) = rect {
                hits.push(Hit { page: i, rect });
            }
        }
    }
    hits
}
