//! Build: turn a Plan into an output tree.

use crate::{Error, Plan};
use std::path::{Path, PathBuf};

/// One shell script for a Runner to execute.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandSpec {
    pub script: String,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommandOutput {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// The seam through which Build executes transform commands.
pub trait Runner {
    fn run(&self, spec: &CommandSpec) -> Result<CommandOutput, String>;
}

/// A Runner for plans that have no transforms: refuses to run anything.
pub struct NoRunner;

impl Runner for NoRunner {
    fn run(&self, _spec: &CommandSpec) -> Result<CommandOutput, String> {
        Err("no runner configured".into())
    }
}

#[derive(Debug, Default)]
pub struct Report {}

pub fn build(
    plan: &Plan,
    source_root: &Path,
    _runner: &dyn Runner,
    out_dir: &Path,
) -> Result<Report, Vec<Error>> {
    for entry in plan.entries() {
        let from = source_root.join(entry.input);
        let to = out_dir.join(entry.dest);
        let io = |e: std::io::Error| vec![Error::Io(format!("{}: {e}", to.display()))];
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        std::fs::copy(&from, &to).map_err(io)?;
    }
    Ok(Report::default())
}
