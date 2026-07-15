//! Data types describing one directory level.

use std::path::PathBuf;
use std::time::SystemTime;

/// A single entry inside a directory: either a subdirectory or a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Dir(DirEntry),
    File(FileEntry),
}

impl Entry {
    /// The entry's display name (final path component).
    pub fn name(&self) -> &str {
        match self {
            Entry::Dir(d) => &d.name,
            Entry::File(f) => &f.name,
        }
    }

    pub fn is_dir(&self) -> bool {
        matches!(self, Entry::Dir(_))
    }
}

/// Metadata about a subdirectory. Its own contents are scanned lazily, on
/// demand, not eagerly here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    pub path: PathBuf,
    pub name: String,
}

/// Metadata about a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    /// Lower-cased extension without the dot, if any (e.g. "rs", "png").
    pub ext: Option<String>,
    pub modified: Option<SystemTime>,
}

/// The immediate children of one directory — the unit of a single lazy scan.
///
/// Children are ordered deterministically: directories first, then files, each
/// group sorted case-insensitively by name. This keeps layout stable across
/// runs and makes snapshot tests reliable.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DirNode {
    pub path: PathBuf,
    pub children: Vec<Entry>,
}

impl DirNode {
    pub fn dirs(&self) -> impl Iterator<Item = &DirEntry> {
        self.children.iter().filter_map(|e| match e {
            Entry::Dir(d) => Some(d),
            _ => None,
        })
    }

    pub fn files(&self) -> impl Iterator<Item = &FileEntry> {
        self.children.iter().filter_map(|e| match e {
            Entry::File(f) => Some(f),
            _ => None,
        })
    }

    pub fn dir_count(&self) -> usize {
        self.dirs().count()
    }

    pub fn file_count(&self) -> usize {
        self.files().count()
    }
}
