//! Background scanning worker: request directories, poll results, never block.

use std::path::PathBuf;
use std::thread::{self, JoinHandle};

use crossbeam_channel::{unbounded, Receiver, Sender, TryRecvError};

use crate::tree::{scan_tree, FsTree};

/// A request to scan a directory subtree for the TreeV view.
///
/// `generation` is a monotonic tag chosen by the caller. Results echo it back
/// so the consumer can discard scans it no longer cares about (the user
/// navigated elsewhere before this finished). `max_depth` and `dir_budget`
/// bound how much of the tree is walked (see [`scan_tree`]).
#[derive(Debug, Clone)]
pub struct ScanRequest {
    pub path: PathBuf,
    pub generation: u64,
    pub max_depth: usize,
    pub dir_budget: usize,
}

/// The outcome of a [`ScanRequest`].
#[derive(Debug, Clone)]
pub struct ScanResult {
    pub path: PathBuf,
    pub generation: u64,
    /// `Ok` with the scanned subtree, or `Err` with a human-readable reason.
    pub result: Result<FsTree, String>,
}

/// Owns a worker thread that scans directories off the caller's thread.
///
/// Dropping the `Scanner` closes the request channel, which ends the worker
/// loop and joins the thread.
pub struct Scanner {
    req_tx: Sender<ScanRequest>,
    res_rx: Receiver<ScanResult>,
    handle: Option<JoinHandle<()>>,
}

impl Scanner {
    /// Spawn the worker thread.
    pub fn new() -> Self {
        let (req_tx, req_rx) = unbounded::<ScanRequest>();
        let (res_tx, res_rx) = unbounded::<ScanResult>();

        let handle = thread::Builder::new()
            .name("fsn-scanner".into())
            .spawn(move || {
                // Ends when `req_tx` (and all clones) are dropped.
                while let Ok(mut req) = req_rx.recv() {
                    // Coalesce: if the user navigated several times while we were
                    // busy, only the most recent request still matters. Draining
                    // to the latest effectively cancels the superseded scans.
                    while let Ok(newer) = req_rx.try_recv() {
                        req = newer;
                    }

                    let result = scan_tree(&req.path, req.max_depth, req.dir_budget)
                        .map_err(|e| e.to_string());
                    let msg = ScanResult {
                        path: req.path,
                        generation: req.generation,
                        result,
                    };
                    // If the consumer hung up, there's nothing left to do.
                    if res_tx.send(msg).is_err() {
                        break;
                    }
                }
            })
            .expect("failed to spawn fsn-scanner thread");

        Self {
            req_tx,
            res_rx,
            handle: Some(handle),
        }
    }

    /// Enqueue a directory subtree for scanning. Never blocks.
    pub fn request(
        &self,
        path: impl Into<PathBuf>,
        generation: u64,
        max_depth: usize,
        dir_budget: usize,
    ) {
        // Send only fails if the worker died; ignore — a dead worker will
        // simply produce no results, which the caller already tolerates.
        let _ = self.req_tx.send(ScanRequest {
            path: path.into(),
            generation,
            max_depth,
            dir_budget,
        });
    }

    /// Return one finished result if available, else `None`. Never blocks.
    pub fn try_recv(&self) -> Option<ScanResult> {
        match self.res_rx.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => None,
        }
    }

    /// Drain all finished results. Never blocks. Intended to be called once per
    /// frame by the render loop.
    pub fn poll(&self) -> Vec<ScanResult> {
        let mut out = Vec::new();
        while let Some(r) = self.try_recv() {
            out.push(r);
        }
        out
    }
}

impl Default for Scanner {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Scanner {
    fn drop(&mut self) {
        // Close the request channel so the worker's `recv` returns Err and the
        // loop exits, then join to avoid a detached thread.
        //
        // Replacing the sender with a fresh, disconnected channel drops the
        // real `req_tx`, signalling shutdown.
        let (dead_tx, _) = unbounded();
        self.req_tx = dead_tx;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
