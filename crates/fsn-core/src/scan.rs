//! Single-level directory scanning.

use std::fs;
use std::io;
use std::path::Path;

use jwalk::WalkDir;

use crate::model::{DirEntry, DirNode, Entry, FileEntry};

/// Read exactly one directory's immediate children (no recursion).
///
/// Uses `jwalk` with `max_depth(1)` so large directories benefit from its
/// parallel read machinery. Individual entries that error (e.g. a file we lack
/// permission to `stat`) are skipped rather than failing the whole scan; only a
/// failure to open `path` itself is returned as an error.
///
/// The returned [`DirNode`] is deterministically ordered: directories first,
/// then files, each group sorted case-insensitively by name.
pub fn scan_dir(path: &Path) -> io::Result<DirNode> {
    let meta = fs::metadata(path)?;
    if !meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a directory", path.display()),
        ));
    }

    let mut children = Vec::new();
    for entry in WalkDir::new(path)
        .max_depth(1)
        .skip_hidden(false)
        .into_iter()
    {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        // Depth 0 is `path` itself; we only want its children.
        if entry.depth() == 0 {
            continue;
        }

        let name = entry.file_name().to_string_lossy().into_owned();
        let epath = entry.path();

        if entry.file_type().is_dir() {
            children.push(Entry::Dir(DirEntry {
                path: epath,
                name,
            }));
        } else {
            let entry_meta = entry.metadata().ok();
            let size = entry_meta.as_ref().map(|m| m.len()).unwrap_or(0);
            let modified = entry_meta.as_ref().and_then(|m| m.modified().ok());
            let ext = epath
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase());
            children.push(Entry::File(FileEntry {
                path: epath,
                name,
                size,
                ext,
                modified,
            }));
        }
    }

    // Deterministic order: dirs before files, each sorted case-insensitively.
    children.sort_by(|a, b| {
        let key = |e: &Entry| (!e.is_dir(), e.name().to_lowercase());
        key(a).cmp(&key(b))
    });

    Ok(DirNode {
        path: path.to_path_buf(),
        children,
    })
}
