//! Tests at the Sync seam: a staging tree and an output tree in; a minimal diff applied.

use kaku_core::sync;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn set_old_mtime(path: &Path) -> SystemTime {
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(old)
        .unwrap();
    old
}

#[test]
fn only_files_whose_bytes_differ_are_written() {
    let staging = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    write(staging.path(), "same.txt", "same");
    write(staging.path(), "changed.txt", "new");
    write(staging.path(), "docs/added.txt", "added");
    write(out.path(), "same.txt", "same");
    write(out.path(), "changed.txt", "old");
    let old = set_old_mtime(&out.path().join("same.txt"));

    let report = sync(staging.path(), out.path()).unwrap();

    assert_eq!(report.written, vec!["changed.txt", "docs/added.txt"]);
    assert_eq!(
        fs::read_to_string(out.path().join("changed.txt")).unwrap(),
        "new"
    );
    assert_eq!(
        fs::read_to_string(out.path().join("docs/added.txt")).unwrap(),
        "added"
    );
    let mtime = fs::metadata(out.path().join("same.txt"))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(mtime, old, "an unchanged file must not be rewritten");
}

#[test]
fn files_absent_from_staging_are_deleted_along_with_emptied_folders() {
    let staging = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    write(staging.path(), "keep.txt", "keep");
    write(out.path(), "keep.txt", "keep");
    write(out.path(), "stale.txt", "stale");
    write(out.path(), "old/dir/x.txt", "x");
    write(out.path(), "docs/still.txt", "still");
    write(staging.path(), "docs/still.txt", "still");

    let report = sync(staging.path(), out.path()).unwrap();

    assert_eq!(report.deleted, vec!["old/dir/x.txt", "stale.txt"]);
    assert!(!out.path().join("stale.txt").exists());
    assert!(
        !out.path().join("old").exists(),
        "emptied folders are removed"
    );
    assert!(out.path().join("keep.txt").exists());
    assert!(out.path().join("docs").exists(), "non-empty folders stay");
}

#[test]
fn a_git_directory_in_the_output_tree_is_never_touched() {
    let staging = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    write(staging.path(), "page.md", "page");
    write(out.path(), ".git/HEAD", "ref: refs/heads/main");
    fs::create_dir_all(out.path().join(".git/refs/heads")).unwrap();
    write(out.path(), "stale.md", "stale");

    let report = sync(staging.path(), out.path()).unwrap();

    assert_eq!(report.deleted, vec!["stale.md"]);
    assert_eq!(
        fs::read_to_string(out.path().join(".git/HEAD")).unwrap(),
        "ref: refs/heads/main"
    );
    assert!(
        out.path().join(".git/refs/heads").is_dir(),
        "empty dirs inside .git stay"
    );
}
