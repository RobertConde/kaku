//! Build: turn a Plan into an output tree.

use crate::{Error, Invocation, Plan};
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
/// `Sync` because invocations of a `parallel` transform may share one Runner.
pub trait Runner: Sync {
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

/// An invocation queued to run, with where its input lives.
struct Queued<'a> {
    inv: &'a Invocation,
    /// The input was produced by an earlier transform, so it is in staging.
    input_in_staging: bool,
}

pub fn build(
    plan: &Plan,
    source_root: &Path,
    runner: &dyn Runner,
    out_dir: &Path,
) -> Result<Report, Vec<Error>> {
    let staging = tempfile::tempdir().map_err(|e| vec![Error::Io(e.to_string())])?;
    let mut errors: Vec<Error> = Vec::new();

    // 1. Run transforms in plan order, writing outputs into staging.
    //    Consecutive `parallel` invocations form a batch that runs concurrently.
    //    A sequential transform, or a dependency on an earlier output, ends a batch.
    let mut produced: HashSet<&str> = HashSet::new();
    let mut batch: Vec<Queued> = Vec::new();
    for inv in plan.invocations() {
        let input_in_staging = produced.contains(inv.input.as_str());
        if !inv.parallel || input_in_staging {
            run_batch(&mut batch, source_root, staging.path(), runner, &mut errors);
        }
        batch.push(Queued {
            inv,
            input_in_staging,
        });
        produced.insert(inv.output.as_str());
        if !inv.parallel {
            run_batch(&mut batch, source_root, staging.path(), runner, &mut errors);
        }
    }
    run_batch(&mut batch, source_root, staging.path(), runner, &mut errors);

    // 2. Copy the entries no transform produced.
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

    // 3. Sync staging into the output tree.
    copy_tree(staging.path(), out_dir).map_err(|e| vec![Error::Io(e.to_string())])?;
    Ok(Report::default())
}

/// Run the queued invocations (concurrently if there are several) and append
/// their errors in plan order, whatever order they finished in.
fn run_batch(
    batch: &mut Vec<Queued>,
    source_root: &Path,
    staging: &Path,
    runner: &dyn Runner,
    errors: &mut Vec<Error>,
) {
    let results: Vec<Result<(), Error>> = std::thread::scope(|scope| {
        let handles: Vec<_> = batch
            .iter()
            .map(|q| scope.spawn(|| run_invocation(q, source_root, staging, runner)))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("transform thread panicked"))
            .collect()
    });
    errors.extend(results.into_iter().filter_map(Result::err));
    batch.clear();
}

fn run_invocation(
    q: &Queued,
    source_root: &Path,
    staging: &Path,
    runner: &dyn Runner,
) -> Result<(), Error> {
    let inv = q.inv;
    let fail = |detail: String| Error::Transform {
        transform: inv.transform.clone(),
        input: inv.input.clone(),
        detail,
    };
    let input = if q.input_in_staging {
        staging.join(&inv.input)
    } else {
        source_root.join(&inv.input)
    };
    let output = staging.join(&inv.output);
    let outdir = output.parent().unwrap_or(staging);
    std::fs::create_dir_all(outdir).map_err(|e| fail(e.to_string()))?;
    let tmp = tempfile::tempdir().map_err(|e| fail(e.to_string()))?;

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
        Err(e) => Err(fail(e)),
        Ok(result) if result.code != 0 => Err(fail(format!(
            "exited with status {}: {}",
            result.code,
            result.stderr.trim()
        ))),
        Ok(_) if !output.exists() => {
            Err(fail(format!("did not write its output `{}`", inv.output)))
        }
        Ok(_) => Ok(()),
    }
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
