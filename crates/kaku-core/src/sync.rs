//! Sync: make an output tree match a staging tree with the smallest set of writes.

use std::io;
use std::path::Path;

#[derive(Debug, Default, PartialEq)]
pub struct SyncReport {
    /// Paths (relative, `/`-separated, sorted) whose bytes were written.
    pub written: Vec<String>,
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
    Ok(report)
}

fn list_files(root: &Path, prefix: &str, out: &mut Vec<String>) -> io::Result<()> {
    for entry in std::fs::read_dir(root.join(prefix))? {
        let entry = entry?;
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
