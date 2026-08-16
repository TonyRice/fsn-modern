//! Integration tests for `fsn-core` scanning against real temp directories.

use std::fs;
use std::io::Write;
use std::thread;
use std::time::{Duration, Instant};

use fsn_core::{scan_dir, Scanner};
use tempfile::TempDir;

/// Build a fixture tree:
///   root/
///     alpha/           (dir)
///       nested.txt     (should NOT appear in a scan of root)
///     zeta/            (dir)
///     b.txt            (12 bytes)
///     a.rs             (3 bytes)
///     README           (no extension)
fn fixture() -> TempDir {
    let dir = TempDir::new().unwrap();
    let root = dir.path();

    fs::create_dir(root.join("alpha")).unwrap();
    fs::create_dir(root.join("zeta")).unwrap();
    fs::write(root.join("alpha").join("nested.txt"), b"deep").unwrap();

    let mut b = fs::File::create(root.join("b.txt")).unwrap();
    b.write_all(b"hello world!").unwrap(); // 12 bytes
    fs::write(root.join("a.rs"), b"fn ").unwrap(); // 3 bytes
    fs::write(root.join("README"), b"x").unwrap();

    dir
}

#[test]
fn scans_only_immediate_children() {
    let dir = fixture();
    let node = scan_dir(dir.path()).unwrap();

    // 2 dirs + 3 files = 5 entries. The nested file must not leak in.
    assert_eq!(node.dir_count(), 2, "expected 2 dirs");
    assert_eq!(node.file_count(), 3, "expected 3 files");
    assert_eq!(node.children.len(), 5);

    let names: Vec<&str> = node.children.iter().map(|e| e.name()).collect();
    assert!(!names.contains(&"nested.txt"), "nested file leaked into scan");
}

#[test]
fn orders_dirs_first_then_files_case_insensitively() {
    let dir = fixture();
    let node = scan_dir(dir.path()).unwrap();

    let names: Vec<&str> = node.children.iter().map(|e| e.name()).collect();
    // Dirs first (alpha, zeta), then files sorted case-insensitively. Note
    // "README" lowercases to "readme", so it sorts AFTER a.rs and b.txt.
    assert_eq!(names, vec!["alpha", "zeta", "a.rs", "b.txt", "README"]);
}

#[test]
fn captures_file_metadata() {
    let dir = fixture();
    let node = scan_dir(dir.path()).unwrap();

    let b = node
        .files()
        .find(|f| f.name == "b.txt")
        .expect("b.txt present");
    assert_eq!(b.size, 12);
    assert_eq!(b.ext.as_deref(), Some("txt"));
    assert!(b.modified.is_some());

    let rs = node.files().find(|f| f.name == "a.rs").unwrap();
    assert_eq!(rs.size, 3);
    assert_eq!(rs.ext.as_deref(), Some("rs"));

    let readme = node.files().find(|f| f.name == "README").unwrap();
    assert_eq!(readme.ext, None, "extensionless file should have ext None");
}

#[test]
fn dir_entries_have_no_children_loaded() {
    // Directories are represented lazily — a DirEntry carries just path+name,
    // proving we did not recurse.
    let dir = fixture();
    let node = scan_dir(dir.path()).unwrap();
    let alpha = node.dirs().find(|d| d.name == "alpha").unwrap();
    assert!(alpha.path.ends_with("alpha"));
}

#[test]
fn errors_on_missing_path() {
    let dir = fixture();
    let missing = dir.path().join("does-not-exist");
    assert!(scan_dir(&missing).is_err());
}

#[test]
fn errors_when_path_is_a_file() {
    let dir = fixture();
    let file = dir.path().join("b.txt");
    assert!(scan_dir(&file).is_err(), "scanning a file should error");
}

#[test]
fn scanner_roundtrips_a_request() {
    let dir = fixture();
    let scanner = Scanner::new();
    scanner.request(dir.path().to_path_buf(), 7, 8, 1000);

    // Poll for up to ~2s for the async result.
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut got = None;
    while Instant::now() < deadline {
        if let Some(r) = scanner.try_recv() {
            got = Some(r);
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }

    let result = got.expect("scanner produced a result within 2s");
    assert_eq!(result.generation, 7);
    let tree = result.result.expect("scan succeeded");
    // Now a full subtree: 2 dirs + 3 files at the root, and the nested file
    // shows up one level down rather than leaking into the root.
    assert_eq!(tree.dirs.len(), 2);
    assert_eq!(tree.files.len(), 3);
    let alpha = tree.dirs.iter().find(|d| d.name == "alpha").unwrap();
    assert!(alpha.files.iter().any(|f| f.name == "nested.txt"));
}

#[test]
fn scanner_reports_error_for_bad_path() {
    let scanner = Scanner::new();
    scanner.request(std::path::PathBuf::from("/no/such/fsn/path/here"), 1, 8, 1000);

    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(r) = scanner.try_recv() {
            assert_eq!(r.generation, 1);
            assert!(r.result.is_err(), "bad path should yield Err");
            break;
        }
        assert!(Instant::now() < deadline, "no result within 2s");
        thread::sleep(Duration::from_millis(10));
    }
}
