//! プレビューの読み込みを裏のスレッドで行う。
//!
//! 大きなファイルでも画面が固まらないよう、読み込みと表示用の展開は専用のスレッドで行い、
//! 終わったものから受け取る。ページの多い PDF は読めたページから途中経過を送る。
//! ファイルの選択が変わると、古い読み込みは結果を捨てる（PDF はその場で止める）。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use crate::document::{Document, Rendered};
use crate::loader::{self, Format, LoadError};

/// 途中経過を送る間隔。描き直しの手間を抑えるため、ページごとには送らない。
const PARTIAL_INTERVAL: Duration = Duration::from_millis(200);

/// 読み込んで表示用に展開した文書。
pub struct Loaded {
    pub format: Format,
    pub rendered: Rendered,
    pub encoding: Option<&'static str>,
    pub images: Vec<Vec<u8>>,
}

/// 読み込みスレッドから届く知らせ。
pub enum Update {
    /// 途中まで読めた（ページ単位なら、読めたページ数と全ページ数つき）
    Partial(Loaded, Option<(usize, usize)>),
    /// 読み終えた、または失敗した
    Done(Result<Loaded, String>),
}

pub struct Loader {
    requests: Sender<(u64, PathBuf)>,
    updates: Receiver<(u64, Update)>,
    /// 最新の依頼の番号。読み込みスレッドはこれが変わったら今の作業を捨てる
    latest: Arc<AtomicU64>,
}

impl Loader {
    pub fn new() -> Self {
        let (requests, req_rx) = mpsc::channel();
        let (upd_tx, updates) = mpsc::channel();
        let latest = Arc::new(AtomicU64::new(0));
        let worker_latest = Arc::clone(&latest);
        std::thread::Builder::new()
            .name("loader".into())
            .spawn(move || worker(req_rx, upd_tx, worker_latest))
            .expect("読み込みスレッドを起動できません");
        Loader {
            requests,
            updates,
            latest,
        }
    }

    /// `path` の読み込みを頼む。それまでの依頼は取り消す。戻り値は依頼の番号。
    pub fn request(&self, path: PathBuf) -> u64 {
        let id = self.latest.fetch_add(1, Ordering::SeqCst) + 1;
        // スレッドが止まっていれば送れないが、その時は結果が来ないだけ
        let _ = self.requests.send((id, path));
        id
    }

    /// 進行中の依頼を取り消す（ディレクトリを選んだ時など）。
    pub fn cancel(&self) {
        self.latest.fetch_add(1, Ordering::SeqCst);
    }

    /// 最新の依頼についての知らせを、`timeout` まで待って1つ受け取る。古い依頼の知らせは捨てる。
    pub fn recv(&self, timeout: Duration) -> Option<Update> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.updates.recv_timeout(left) {
                Ok((id, update)) if id == self.latest.load(Ordering::SeqCst) => {
                    return Some(update);
                }
                Ok(_) => continue,
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return None,
            }
        }
    }
}

fn worker(
    requests: Receiver<(u64, PathBuf)>,
    updates: Sender<(u64, Update)>,
    latest: Arc<AtomicU64>,
) {
    while let Ok(mut job) = requests.recv() {
        // 溜まった依頼は最後のものだけやればよい（カーソルを素早く動かした時）
        while let Ok(newer) = requests.try_recv() {
            job = newer;
        }
        let (id, path) = job;
        let is_current = || latest.load(Ordering::SeqCst) == id;
        if !is_current() {
            continue;
        }
        let result = load(&path, &is_current, &mut |partial, pages| {
            let _ = updates.send((id, Update::Partial(partial, pages)));
        });
        let result = match result {
            Err(LoadError::Cancelled) => continue,
            other => other.map_err(|e| e.to_string()),
        };
        if updates.send((id, Update::Done(result))).is_err() {
            break;
        }
    }
}

/// 読み込んで表示用に展開する。途中経過は `partial` に渡し、`is_current` が false になればやめる。
fn load(
    path: &std::path::Path,
    is_current: &dyn Fn() -> bool,
    partial: &mut dyn FnMut(Loaded, Option<(usize, usize)>),
) -> Result<Loaded, LoadError> {
    let format = loader::detect(path)?;
    let mut last: Option<Instant> = None;
    let mut doc = loader::load_as(path, format, &mut |pages, progress| {
        if !is_current() {
            return false;
        }
        // 最初の途中経過はすぐ、その後は一定の間隔で見せる。最後のページは完成版で見せる
        let due = last.is_none_or(|t| t.elapsed() >= PARTIAL_INTERVAL);
        let finished = progress.is_some_and(|(done, total)| done == total);
        if !due || finished {
            return true;
        }
        last = Some(Instant::now());
        let doc = Document {
            pages: pages.to_vec(),
            ..Document::default()
        };
        partial(
            Loaded {
                format,
                rendered: doc.render(),
                encoding: None,
                images: Vec::new(),
            },
            progress,
        );
        true
    })?;
    let encoding = doc.encoding;
    let images = std::mem::take(&mut doc.images);
    Ok(Loaded {
        format,
        rendered: doc.into_rendered(),
        encoding,
        images,
    })
}
