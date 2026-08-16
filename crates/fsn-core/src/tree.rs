//! Recursive, bounded directory scanning into an in-memory tree.
//!
//! Where [`crate::scan_dir`] reads a single level for the lazy navigation model,
//! [`scan_tree`] reads a whole subtree at once — the input the TreeV renderer
//! needs to draw the classic fsn "receding rows of pedestals" all in one shot.
//!
//! Two bounds keep it from ever walking an entire disk:
//! - `max_depth`: how many levels below the root to descend.
//! - `dir_budget`: a hard cap on the total number of directories scanned.
//!
//! We expand **breadth-first** so the budget is spent filling shallow levels
//! (the ones nearest the camera) before deep ones. A directory whose children
//! were cut off by either bound is flagged [`FsTree::truncated`] so the renderer
//! can show a "more below" affordance.

use std::collections::VecDeque;
use std::io;
use std::path::Path;

use crate::model::FileEntry;
use crate::scan::scan_dir;

/// A directory and the subtree beneath it, scanned eagerly up to a bound.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FsTree {
    pub path: std::path::PathBuf,
    pub name: String,
    /// Immediate files (not subdirectories), deterministically ordered.
    pub files: Vec<FileEntry>,
    /// Immediate subdirectories, each a fully-formed subtree.
    pub dirs: Vec<FsTree>,
    /// This directory has subdirectories that weren't descended into because a
    /// bound (depth or budget) was hit.
    pub truncated: bool,
}

impl FsTree {
    /// Total number of directory nodes in this subtree, including itself.
    pub fn total_dirs(&self) -> usize {
        1 + self.dirs.iter().map(FsTree::total_dirs).sum::<usize>()
    }

    /// Total number of files across the whole subtree.
    pub fn total_files(&self) -> usize {
        self.files.len() + self.dirs.iter().map(FsTree::total_files).sum::<usize>()
    }
}

/// A node in the flat build arena; assembled into nested [`FsTree`]s at the end.
struct Raw {
    path: std::path::PathBuf,
    name: String,
    files: Vec<FileEntry>,
    children: Vec<usize>,
    truncated: bool,
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// Scan `root` and up to `max_depth` levels of subdirectories beneath it,
/// stopping once `dir_budget` directories have been read.
///
/// Only a failure to read `root` itself is an error; unreadable subdirectories
/// are skipped (their parent is left without that child), matching
/// [`scan_dir`]'s per-entry tolerance.
pub fn scan_tree(root: &Path, max_depth: usize, dir_budget: usize) -> io::Result<FsTree> {
    // Read the root first — this is the one scan that's allowed to fail.
    let root_scan = scan_dir(root)?;

    let mut arena: Vec<Raw> = Vec::new();
    // Work items: (parent arena index, directory path+name, depth of the child).
    let mut queue: VecDeque<(usize, std::path::PathBuf, String, usize)> = VecDeque::new();

    arena.push(Raw {
        path: root.to_path_buf(),
        name: name_of(root),
        files: root_scan.files().cloned().collect(),
        children: Vec::new(),
        truncated: false,
    });
    let mut dirs_scanned = 1usize;
    for d in root_scan.dirs() {
        queue.push_back((0, d.path.clone(), d.name.clone(), 1));
    }

    while let Some((parent, path, name, depth)) = queue.pop_front() {
        // Past a bound: don't scan this directory; mark its parent as having
        // children we didn't show.
        if depth > max_depth || dirs_scanned >= dir_budget {
            arena[parent].truncated = true;
            continue;
        }
        let scan = match scan_dir(&path) {
            Ok(s) => s,
            Err(_) => continue, // unreadable subdir — skip, keep going
        };
        dirs_scanned += 1;

        let idx = arena.len();
        arena.push(Raw {
            path: path.clone(),
            name,
            files: scan.files().cloned().collect(),
            children: Vec::new(),
            truncated: false,
        });
        arena[parent].children.push(idx);

        for d in scan.dirs() {
            queue.push_back((idx, d.path.clone(), d.name.clone(), depth + 1));
        }
    }

    Ok(assemble(&mut arena, 0))
}

/// Recursively fold the flat arena into nested [`FsTree`]s. Each node is visited
/// once; `children` indices always point to already-pushed, not-yet-assembled
/// entries (BFS pushes parents before children), so a simple recursion suffices.
fn assemble(arena: &mut [Raw], idx: usize) -> FsTree {
    // Take the node's owned data out so we don't clone files.
    let children = std::mem::take(&mut arena[idx].children);
    let files = std::mem::take(&mut arena[idx].files);
    let path = std::mem::take(&mut arena[idx].path);
    let name = std::mem::take(&mut arena[idx].name);
    let truncated = arena[idx].truncated;

    let dirs = children.into_iter().map(|c| assemble(arena, c)).collect();
    FsTree {
        path,
        name,
        files,
        dirs,
        truncated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Build a temp dir tree:  root/{a.txt, sub1/{b.txt, deep/}, sub2/}
    fn fixture() -> tempdirlike::TempDir {
        let td = tempdirlike::TempDir::new();
        let root = td.path();
        fs::write(root.join("a.txt"), b"hello").unwrap();
        fs::create_dir(root.join("sub1")).unwrap();
        fs::write(root.join("sub1").join("b.txt"), b"hi").unwrap();
        fs::create_dir(root.join("sub1").join("deep")).unwrap();
        fs::create_dir(root.join("sub2")).unwrap();
        td
    }

    #[test]
    fn scans_full_tree_within_bounds() {
        let td = fixture();
        let tree = scan_tree(td.path(), 8, 1000).unwrap();
        assert_eq!(tree.dirs.len(), 2); // sub1, sub2
        assert_eq!(tree.files.len(), 1); // a.txt
        let sub1 = tree.dirs.iter().find(|d| d.name == "sub1").unwrap();
        assert_eq!(sub1.files.len(), 1); // b.txt
        assert_eq!(sub1.dirs.len(), 1); // deep
        assert!(!tree.truncated);
    }

    #[test]
    fn max_depth_truncates() {
        let td = fixture();
        // depth 1: root's children scanned, but their subdirs are not.
        let tree = scan_tree(td.path(), 1, 1000).unwrap();
        let sub1 = tree.dirs.iter().find(|d| d.name == "sub1").unwrap();
        assert!(sub1.dirs.is_empty());
        assert!(sub1.truncated, "sub1 should flag its un-scanned 'deep' child");
    }

    #[test]
    fn dir_budget_caps_total_nodes() {
        let td = fixture();
        // Budget of 2 dirs: root + one subdir, no more.
        let tree = scan_tree(td.path(), 8, 2).unwrap();
        assert_eq!(tree.total_dirs(), 2);
        assert!(tree.truncated || tree.dirs.iter().any(|d| d.truncated));
    }

    #[test]
    fn totals_count_whole_subtree() {
        let td = fixture();
        let tree = scan_tree(td.path(), 8, 1000).unwrap();
        assert_eq!(tree.total_dirs(), 4); // root, sub1, sub2, deep
        assert_eq!(tree.total_files(), 2); // a.txt, b.txt
    }
}

/// Minimal temp-directory helper for tests, so we don't pull in a dev-dependency.
#[cfg(test)]
mod tempdirlike {
    use std::path::{Path, PathBuf};

    pub struct TempDir(PathBuf);

    impl TempDir {
        pub fn new() -> Self {
            // Unique-ish path under the OS temp dir without external crates or
            // clock access: use a static atomic counter plus the process id.
            use std::sync::atomic::{AtomicU32, Ordering};
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let pid = std::process::id();
            let dir = std::env::temp_dir().join(format!("fsn-core-test-{pid}-{n}"));
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
