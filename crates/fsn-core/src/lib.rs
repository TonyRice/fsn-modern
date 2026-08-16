//! `fsn-core` — filesystem model and streamed, lazy scanning.
//!
//! This crate is intentionally engine-agnostic: it knows nothing about Bevy or
//! rendering. It models a single directory level and streams scan results back
//! to a consumer over a channel. Keeping it separate means the interesting
//! logic is unit-testable without spinning up a window.
//!
//! ## Laziness
//! We never walk the whole tree. [`scan_dir`] reads exactly one directory's
//! immediate children (`max_depth(1)`); subdirectories are represented by a
//! lightweight [`DirEntry`] and only scanned when the user navigates into them.
//!
//! ## Streaming
//! [`Scanner`] owns a background worker thread. Call [`Scanner::request`] to
//! enqueue a directory, then [`Scanner::poll`] each frame to drain finished
//! results without ever blocking the caller (e.g. Bevy's render loop). Each
//! request carries a monotonic `generation`; the consumer discards results
//! whose generation is stale (the user navigated away), which is our
//! cancellation story until true mid-scan cancellation arrives in the
//! efficiency pass.

mod model;
mod scan;
mod scanner;
mod tree;

pub use model::{DirEntry, DirNode, Entry, FileEntry};
pub use scan::scan_dir;
pub use scanner::{ScanRequest, ScanResult, Scanner};
pub use tree::{scan_tree, FsTree};
