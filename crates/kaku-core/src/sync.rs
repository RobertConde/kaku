//! Sync: make an output tree match a staging tree with the smallest set of writes.

use std::collections::HashSet;
use std::io;
use std::path::Path;

#[derive(Debug, Default, PartialEq)]
pub struct SyncReport {
    /// Paths (relative, `/`-separated, sorted) whose bytes were written.
    pub written: Vec<String>,
    /// Stale paths (relative, sorted) removed from the output tree.
    pub deleted: Vec<String>,
}

pub fn sync(staging: &Path, out_dir: &Path) -> io::Result<SyncReport> {
    let mut report = SyncReport::default();
    std::fs::create_dir_all(out_dir)?;
    let mut files = Vec::new();
    list_files(staging, "", &mut files)?;
    files.sort();
    for rel in files {
        let from = staging.join(&rel);
        let to = out_dir.join(&rel);
        let new = std::fs::read(&from)?;
        if std::fs::read(&to).is_ok_and(|old| old == new) {
            continue;
        }
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&to, new)?;
        report.written.push(rel);
    }

    let keep: HashSet<String> = {
        let mut staged = Vec::new();
        list_files(staging, "", &mut staged)?;
        staged.into_iter().collect()
    };
    let mut existing = Vec::new();
    list_files(out_dir, "", &mut existing)?;
    existing.sort();
    for rel in existing {
        if !keep.contains(&rel) {
            std::fs::remove_file(out_dir.join(&rel))?;
            report.deleted.push(rel);
        }
    }
    remove_empty_dirs(out_dir)?;
    Ok(report)
}

/// Remove folders under `root` that hold nothing, deepest first. `root` itself stays.
fn remove_empty_dirs(root: &Path) -> io::Result<()> {
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_name() == ".git" {
            continue;
        }
        if entry.file_type()?.is_dir() {
            remove_empty_dirs(&entry.path())?;
            if std::fs::read_dir(entry.path())?.next().is_none() {
                std::fs::remove_dir(entry.path())?;
            }
        }
    }
    Ok(())
}

fn list_files(root: &Path, prefix: &str, out: &mut Vec<String>) -> io::Result<()> {
    for entry in std::fs::read_dir(root.join(prefix))? {
        let entry = entry?;
        if entry.file_name() == ".git" {
            continue;
        }
        let rel = if prefix.is_empty() {
            entry.file_name().to_string_lossy().into_owned()
        } else {
            format!("{prefix}/{}", entry.file_name().to_string_lossy())
        };
        if entry.file_type()?.is_dir() {
            list_files(root, &rel, out)?;
        } else {
            out.push(rel);
        }
    }
    Ok(())
}
