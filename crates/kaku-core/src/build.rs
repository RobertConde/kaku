//! Build: turn a Plan into an output tree.

use crate::{Error, Plan};
use std::collections::HashSet;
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
    runner: &dyn Runner,
    out_dir: &Path,
) -> Result<Report, Vec<Error>> {
    let io = |path: &Path, e: std::io::Error| Error::Io(format!("{}: {e}", path.display()));
    let staging = tempfile::tempdir().map_err(|e| vec![Error::Io(e.to_string())])?;
    let mut produced: HashSet<&str> = HashSet::new();
    let mut errors = Vec::new();

    // 1. run transforms in plan order, writing outputs into staging
    for inv in plan.invocations() {
        let input = if produced.contains(inv.input.as_str()) {
            staging.path().join(&inv.input)
        } else {
            source_root.join(&inv.input)
        };
        let output = staging.path().join(&inv.output);
        let tmp = tempfile::tempdir().map_err(|e| vec![Error::Io(e.to_string())])?;
        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent).map_err(|e| vec![io(parent, e)])?;
        }
        let outdir = output.parent().unwrap_or(staging.path());
        let script = inv
            .run
            .replace("{in}", &input.to_string_lossy())
            .replace("{out}", &output.to_string_lossy())
            .replace("{outdir}", &outdir.to_string_lossy())
            .replace("{tmp}", &tmp.path().to_string_lossy())
            .replace("{source_root}", &source_root.to_string_lossy());
        let spec = CommandSpec {
            script,
            env: inv.env.clone(),
            cwd: source_root.to_path_buf(),
        };
        match runner.run(&spec) {
            Ok(result) if result.code == 0 => {
                if !output.exists() {
                    errors.push(Error::Transform {
                        transform: inv.transform.clone(),
                        input: inv.input.clone(),
                        detail: format!("did not write its output `{}`", inv.output),
                    });
                }
            }
            Ok(result) => errors.push(Error::Transform {
                transform: inv.transform.clone(),
                input: inv.input.clone(),
                detail: format!(
                    "exited with status {}: {}",
                    result.code,
                    result.stderr.trim()
                ),
            }),
            Err(e) => errors.push(Error::Transform {
                transform: inv.transform.clone(),
                input: inv.input.clone(),
                detail: e,
            }),
        }
        produced.insert(inv.output.as_str());
    }

    // 2. copy the entries no transform produced
    for entry in plan.entries() {
        if produced.contains(entry.dest) {
            continue;
        }
        let from = source_root.join(entry.input);
        let to = staging.path().join(entry.dest);
        let copied = to
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::copy(&from, &to).map(|_| ()));
        if let Err(e) = copied {
            errors.push(Error::Io(format!("cannot copy `{}`: {e}", entry.input)));
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    // 3. sync staging into the output tree
    copy_tree(staging.path(), out_dir).map_err(|e| vec![Error::Io(e.to_string())])?;
    Ok(Report::default())
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}
