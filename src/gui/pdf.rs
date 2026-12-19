//! Draw PDFs as page images (a display like a PDF reader).
//!
//! Drawing uses pdfium. pdfium is loaded at run time; if it is not found, the text-only display stays.
//! All pdfium calls happen on a dedicated thread, and pages are handed to the screen as they are drawn.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use pdfium_render::prelude::*;

/// Maximum width of a drawn page (pixels).
const MAX_RENDER_WIDTH: u32 = 4000;

/// A match: page number and rectangle, with the page's top left at (0, 0) and bottom right at (1, 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub page: usize,
    pub rect: [f32; 4],
}

/// A drawn page.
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
        /// false for read-ahead (put off until later)
        urgent: bool,
    },
    Search {
        doc: u64,
        query: String,
        /// Search this page first and report it first
        first_page: Option<usize>,
    },
}

pub enum Response {
    /// Whether pdfium could be loaded (the reason if not)
    Ready(Result<(), String>),
    /// Page sizes (points)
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
        /// false if the results are for some pages only (the rest come later)
        complete: bool,
    },
}

pub struct Renderer {
    requests: Sender<Request>,
    responses: Receiver<Response>,
    next_doc: u64,
}

impl Renderer {
    /// Start the drawing thread. `wake` is called after a message is sent.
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
            .expect("cannot start the PDF drawing thread");
        Renderer {
            requests,
            responses,
            next_doc: 0,
        }
    }

    /// Open a PDF. Returns the number of this document, attached to later requests and messages.
    pub fn open(&mut self, path: PathBuf) -> u64 {
        self.next_doc += 1;
        let _ = self.requests.send(Request::Open(self.next_doc, path));
        self.next_doc
    }

    /// Close an open document.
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

/// Find and load pdfium.
///
/// 1. The `WVIEWER_PDFIUM` environment variable (the library file, or the directory holding it)
/// 2. The directory of the wviewer executable (and lib under it)
/// 3. The directory of the config file
/// 4. The system libraries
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
        return Pdfium::bind_to_library(path).map(Pdfium::new).map_err(|e| {
            tr!(
                "Cannot load {}: {e}",
                "{} を読み込めません: {e}",
                path.display()
            )
        });
    }
    Pdfium::bind_to_system_library()
        .map(Pdfium::new)
        .map_err(|_| tr!("pdfium not found", "pdfium が見つかりません"))
}

/// Pages searched at a time when searching all pages.
const SEARCH_CHUNK: usize = 16;

/// Number of documents kept open.
const OPEN_DOCS: usize = 8;

/// Work put off until later (searching all pages and reading ahead).
enum Deferred {
    /// Document, search term, next page to search, matches so far
    Search(u64, String, usize, Vec<Hit>),
    Render(u64, usize, u32),
}

fn serve(pdfium: &Pdfium, requests: Receiver<Request>, send: &dyn Fn(Response) -> bool) {
    // Open documents (the last used at the end)
    let mut docs: Vec<(u64, PdfDocument)> = Vec::new();
    // Work put off. Done one at a time when there are no new requests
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
        // When open requests come one after another (moving through results quickly), open only the last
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
                        .map_err(|e| tr!("Cannot open the PDF: {e}", "PDF を開けません: {e}"));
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
                    // Only the last request for the same page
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
        // Draw the visible pages and search only the jump target page first. Searching all pages is put off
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
            // The whole search before read-ahead
            deferred.push_front(Deferred::Search(doc, query, 0, Vec::new()));
        }
        // If no new request has arrived, do just one piece of the work put off
        let Some(job) = deferred.pop_front() else {
            continue;
        };
        let ok = match job {
            // Search all pages a little at a time, taking new requests (drawing visible pages) in between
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
            // A match spanning several lines comes as one rectangle per line; merge them into one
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
