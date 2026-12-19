//! Load the preview on a background thread.
//!
//! So the screen does not freeze on large files, loading and laying out for display happen on a dedicated thread,
//! and results are taken as they finish. PDFs with many pages send progress as pages are read.
//! When the selected file changes, old loads throw their results away (PDFs stop on the spot).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use crate::document::{Document, Rendered};
use crate::loader::{self, Format, LoadError};

/// Interval between progress updates. Not sent per page, to limit redraw work.
const PARTIAL_INTERVAL: Duration = Duration::from_millis(200);

/// A document loaded and laid out for display.
pub struct Loaded {
    pub format: Format,
    pub rendered: Rendered,
    pub encoding: Option<&'static str>,
    pub images: Vec<Vec<u8>>,
}

/// Messages from the loading thread.
pub enum Update {
    /// Partly read (for paged formats, with pages read and total pages)
    Partial(Loaded, Option<(usize, usize)>),
    /// Finished reading, or failed
    Done(Result<Loaded, String>),
}

pub struct Loader {
    requests: Sender<(u64, PathBuf)>,
    updates: Receiver<(u64, Update)>,
    /// Number of the latest request. The loading thread drops its current work when this changes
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
            .expect("cannot start the loading thread");
        Loader {
            requests,
            updates,
            latest,
        }
    }

    /// Ask for `path` to be loaded. Earlier requests are cancelled. Returns the request number.
    pub fn request(&self, path: PathBuf) -> u64 {
        let id = self.latest.fetch_add(1, Ordering::SeqCst) + 1;
        // If the thread has stopped this cannot be sent, but then no result arrives, that is all
        let _ = self.requests.send((id, path));
        id
    }

    /// Cancel the request in progress (when a directory is selected and so on).
    pub fn cancel(&self) {
        self.latest.fetch_add(1, Ordering::SeqCst);
    }

    /// Wait up to `timeout` and receive one message about the latest request. Messages about old requests are dropped.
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
        // Of queued requests only the last needs doing (when the cursor moved quickly)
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

/// Load and lay out for display. Progress goes to `partial`; stop when `is_current` turns false.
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
        // Show the first progress at once, then at a fixed interval. The last page is shown in its finished form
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
