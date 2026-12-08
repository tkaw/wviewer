//! PDF をページの画像として描く（PDF リーダーのような表示）。
//!
//! 描画には pdfium を使う。pdfium は実行時に読み込み、見つからなければ文字だけの表示のままにする。
//! pdfium の呼び出しはすべて専用のスレッドで行い、描けたページから画面に渡す。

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
    Close(u64),
    Render {
        doc: u64,
        page: usize,
        width: u32,
        /// 先読みなら false（後回しにする）
        urgent: bool,
    },
    Search {
        doc: u64,
        query: String,
        /// このページを先に探して、先に知らせる
        first_page: Option<usize>,
    },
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
        /// false なら一部のページだけの結果（続きが後で届く）
        complete: bool,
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

    /// 開いた文書を閉じる。
    pub fn close(&self, doc: u64) {
        let _ = self.requests.send(Request::Close(doc));
    }

    pub fn render(&self, doc: u64, page: usize, width: u32, urgent: bool) {
        let _ = self.requests.send(Request::Render {
            doc,
            page,
            width: width.clamp(16, MAX_RENDER_WIDTH),
            urgent,
        });
    }

    pub fn search(&self, doc: u64, query: String, first_page: Option<usize>) {
        let _ = self.requests.send(Request::Search {
            doc,
            query,
            first_page,
        });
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

/// 全ページを検索する時に、一度に探すページ数。
const SEARCH_CHUNK: usize = 16;

/// 開いたままにしておく文書の数。
const OPEN_DOCS: usize = 8;

/// 後回しにした仕事（全ページの検索と先読み）。
enum Deferred {
    /// 文書、検索語、次に探すページ、ここまでの一致
    Search(u64, String, usize, Vec<Hit>),
    Render(u64, usize, u32),
}

fn serve(pdfium: &Pdfium, requests: Receiver<Request>, send: &dyn Fn(Response) -> bool) {
    // 開いた文書（最後に使ったものが末尾）
    let mut docs: Vec<(u64, PdfDocument)> = Vec::new();
    // 後回しにした仕事。新しい依頼がない時に1つずつ行う
    let mut deferred: std::collections::VecDeque<Deferred> = Default::default();
    loop {
        let mut batch = Vec::new();
        if deferred.is_empty() {
            match requests.recv() {
                Ok(r) => batch.push(r),
                Err(_) => return,
            }
        }
        while let Ok(r) = requests.try_recv() {
            batch.push(r);
        }
        // 開く依頼が続けて来たら（結果を次々に移った時）、最後のものだけ開く
        let last_open = batch.iter().rposition(|r| matches!(r, Request::Open(..)));
        let mut urgent: Vec<(u64, usize, u32)> = Vec::new();
        let mut searches: Vec<(u64, String, Option<usize>)> = Vec::new();
        for (i, r) in batch.into_iter().enumerate() {
            match r {
                Request::Open(id, path) => {
                    if Some(i) != last_open {
                        continue;
                    }
                    let opened = pdfium
                        .load_pdf_from_file(&path, None)
                        .map_err(|e| format!("PDF を開けません: {e}"));
                    let sizes = opened.as_ref().map_err(Clone::clone).map(|d| {
                        let pages = d.pages();
                        (0..pages.len())
                            .map(|p| {
                                pages
                                    .page_size(p)
                                    .map(|r| [r.width().value, r.height().value])
                                    .unwrap_or([612.0, 792.0])
                            })
                            .collect::<Vec<_>>()
                    });
                    if !send(Response::Opened(id, sizes)) {
                        return;
                    }
                    if let Ok(d) = opened {
                        docs.push((id, d));
                        if docs.len() > OPEN_DOCS {
                            docs.remove(0);
                        }
                    }
                }
                Request::Close(id) => {
                    docs.retain(|(d, _)| *d != id);
                    deferred.retain(|j| match j {
                        Deferred::Search(d, ..) | Deferred::Render(d, ..) => *d != id,
                    });
                }
                Request::Render {
                    doc,
                    page,
                    width,
                    urgent: u,
                } => {
                    // 同じページは最後の依頼だけ
                    urgent.retain(|&(d, p, _)| (d, p) != (doc, page));
                    deferred.retain(
                        |j| !matches!(j, Deferred::Render(d, p, _) if (*d, *p) == (doc, page)),
                    );
                    if u {
                        urgent.push((doc, page, width));
                    } else {
                        deferred.push_back(Deferred::Render(doc, page, width));
                    }
                }
                Request::Search {
                    doc,
                    query,
                    first_page,
                } => {
                    searches.retain(|(d, ..)| *d != doc);
                    deferred.retain(|j| !matches!(j, Deferred::Search(d, ..) if *d == doc));
                    searches.push((doc, query, first_page));
                }
            }
        }
        let find = |docs: &mut Vec<(u64, PdfDocument)>, id: u64| {
            let i = docs.iter().position(|(d, _)| *d == id)?;
            let entry = docs.remove(i);
            docs.push(entry);
            Some(docs.len() - 1)
        };
        // 見えているページを描き、飛び先のページだけ先に探す。全ページの検索は後回し
        for (doc, page, width) in urgent {
            let image = find(&mut docs, doc).and_then(|i| render_page(&docs[i].1, page, width));
            if !send(Response::Page {
                doc,
                page,
                width,
                image,
            }) {
                return;
            }
        }
        for (doc, query, first_page) in searches {
            let Some(i) = find(&mut docs, doc) else {
                continue;
            };
            if let Some(page) = first_page {
                let hits = search_pages(&docs[i].1, &query, page..page + 1);
                if !send(Response::Hits {
                    doc,
                    query: query.clone(),
                    hits,
                    complete: false,
                }) {
                    return;
                }
            }
            // 全体の検索は先読みより先に
            deferred.push_front(Deferred::Search(doc, query, 0, Vec::new()));
        }
        // 新しい依頼が来ていなければ、後回しにした仕事を1つだけ行う
        let Some(job) = deferred.pop_front() else {
            continue;
        };
        let ok = match job {
            // 全ページの検索は少しずつ行い、合間に新しい依頼（見えるページの描画）を受け付ける
            Deferred::Search(doc, query, from, mut hits) => match find(&mut docs, doc) {
                Some(i) => {
                    let count = docs[i].1.pages().len() as usize;
                    let to = (from + SEARCH_CHUNK).min(count);
                    hits.extend(search_pages(&docs[i].1, &query, from..to));
                    if to < count {
                        deferred.push_front(Deferred::Search(doc, query, to, hits));
                        true
                    } else {
                        send(Response::Hits {
                            doc,
                            query,
                            hits,
                            complete: true,
                        })
                    }
                }
                None => true,
            },
            Deferred::Render(doc, page, width) => match find(&mut docs, doc) {
                Some(i) => {
                    let image = render_page(&docs[i].1, page, width);
                    send(Response::Page {
                        doc,
                        page,
                        width,
                        image,
                    })
                }
                None => true,
            },
        };
        if !ok {
            return;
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

fn search_pages(doc: &PdfDocument, query: &str, range: std::ops::Range<usize>) -> Vec<Hit> {
    let mut hits = Vec::new();
    if query.is_empty() {
        return hits;
    }
    let options = PdfSearchOptions::new();
    let pages = doc.pages();
    let end = range.end.min(pages.len() as usize);
    for i in range.start..end {
        let Ok(page) = pages.get(i as PdfPageIndex) else {
            continue;
        };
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
