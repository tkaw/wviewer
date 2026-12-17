//! Loading thread for the GUI. Loading and splitting into items happen in the background; the screen is woken when done.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use super::view::View;
use crate::document::Document;
use crate::loader::{self, Format, LoadError};

/// Interval between partial results.
const PARTIAL_INTERVAL: Duration = Duration::from_millis(200);

pub enum Update {
    /// Partly read (for paged formats, with pages read and total pages)
    Partial(Format, Arc<View>, Option<(usize, usize)>),
    /// Finished reading, or failed
    Done(Result<(Format, Arc<View>), String>),
}

pub struct Worker {
    requests: Sender<(u64, PathBuf)>,
    updates: Receiver<(u64, Update)>,
    latest: Arc<AtomicU64>,
}

impl Worker {
    /// `wake` is called after a message is sent (asks for a redraw).
    pub fn new(wake: impl Fn() + Send + 'static) -> Self {
        let (requests, req_rx) = mpsc::channel::<(u64, PathBuf)>();
        let (upd_tx, updates) = mpsc::channel();
        let latest = Arc::new(AtomicU64::new(0));
        let worker_latest = Arc::clone(&latest);
        std::thread::Builder::new()
            .name("gui-loader".into())
            .spawn(move || {
                while let Ok(mut job) = req_rx.recv() {
                    while let Ok(newer) = req_rx.try_recv() {
                        job = newer;
                    }
                    let (id, path) = job;
                    let is_current = || worker_latest.load(Ordering::SeqCst) == id;
                    if !is_current() {
                        continue;
                    }
                    let send = |u: Update| {
                        let ok = upd_tx.send((id, u)).is_ok();
                        wake();
                        ok
                    };
                    let result = load(&path, &is_current, &mut |f, v, p| {
                        send(Update::Partial(f, v, p));
                    });
                    let result = match result {
                        Err(LoadError::Cancelled) => continue,
                        other => other.map_err(|e| e.to_string()),
                    };
                    if !send(Update::Done(result)) {
                        break;
                    }
                }
            })
            .expect("cannot start the loading thread");
        Worker {
            requests,
            updates,
            latest,
        }
    }

    /// Ask for `path` to be loaded. Earlier requests are cancelled.
    pub fn request(&self, path: PathBuf) {
        let id = self.latest.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.requests.send((id, path));
    }

    /// Cancel the request in progress.
    pub fn cancel(&self) {
        self.latest.fetch_add(1, Ordering::SeqCst);
    }

    /// Receive one message about the latest request (does not wait).
    pub fn try_recv(&self) -> Option<Update> {
        while let Ok((id, update)) = self.updates.try_recv() {
            if id == self.latest.load(Ordering::SeqCst) {
                return Some(update);
            }
        }
        None
    }
}

fn load(
    path: &std::path::Path,
    is_current: &dyn Fn() -> bool,
    partial: &mut dyn FnMut(Format, Arc<View>, Option<(usize, usize)>),
) -> Result<(Format, Arc<View>), LoadError> {
    let format = loader::detect(path)?;
    let mut last: Option<Instant> = None;
    let doc = loader::load_as(path, format, &mut |pages, progress| {
        if !is_current() {
            return false;
        }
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
        partial(format, Arc::new(View::build(&doc, false)), progress);
        true
    })?;
    if !is_current() {
        return Err(LoadError::Cancelled);
    }
    Ok((format, Arc::new(View::build(&doc, true))))
}
