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
    /// Outputs of earlier transforms: these live in staging, everything else in the source tree.
    staged: HashSet<String>,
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
        let reads_staged = produced.contains(inv.input.as_str())
            || inv
                .members
                .iter()
                .any(|m| produced.contains(m.from.as_str()));
        if !inv.parallel || reads_staged {
            run_batch(&mut batch, source_root, staging.path(), runner, &mut errors);
        }
        batch.push(Queued {
            inv,
            staged: produced.iter().map(|p| p.to_string()).collect(),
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
    crate::sync(staging.path(), out_dir).map_err(|e| vec![Error::Io(e.to_string())])?;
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

/// 1980-01-01T00:00:00Z: the earliest time a zip archive can store.
const NORMALIZED_MTIME: u64 = 315_532_800;

fn set_mtime(path: &Path, unix_secs: u64) -> std::io::Result<()> {
    let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(unix_secs);
    std::fs::File::options()
        .write(true)
        .open(path)?
        .set_modified(time)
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
    let locate = |path: &str| {
        if q.staged.contains(path) {
            staging.join(path)
        } else {
            source_root.join(path)
        }
    };
    // an `input: dir` transform gets a private folder holding only its members
    let members_dir = if inv.members.is_empty() {
        None
    } else {
        Some(tempfile::tempdir().map_err(|e| fail(e.to_string()))?)
    };
    if let Some(dir) = &members_dir {
        for m in &inv.members {
            let to = dir.path().join(&m.rel);
            std::fs::create_dir_all(to.parent().unwrap_or(dir.path()))
                .and_then(|()| std::fs::copy(locate(&m.from), &to).map(|_| ()))
                .and_then(|()| set_mtime(&to, NORMALIZED_MTIME))
                .map_err(|e| fail(format!("cannot stage `{}`: {e}", m.from)))?;
        }
    }
    let input = members_dir
        .as_ref()
        .map_or_else(|| locate(&inv.input), |d| d.path().to_path_buf());
    let output = staging.join(&inv.output);
    let outdir = output.parent().unwrap_or(staging);
    std::fs::create_dir_all(outdir).map_err(|e| fail(e.to_string()))?;
    let tmp = tempfile::tempdir().map_err(|e| fail(e.to_string()))?;

    let resolve = |command: &str| {
        command
            .replace("{in}", &input.to_string_lossy())
            .replace("{out}", &output.to_string_lossy())
            .replace("{outdir}", &outdir.to_string_lossy())
            .replace("{tmp}", &tmp.path().to_string_lossy())
            .replace("{source_root}", &source_root.to_string_lossy())
    };

    // Tools read the local time zone, so default it to UTC: output must not depend
    // on the machine. A transform's own `TZ` wins.
    let mut env = inv.env.clone();
    if !env.iter().any(|(k, _)| k == "TZ") {
        env.push(("TZ".to_string(), "UTC".to_string()));
        env.sort();
    }

    // commands run in order; the first failure stops the transform
    for command in &inv.run {
        let spec = CommandSpec {
            script: resolve(command),
            env: env.clone(),
            cwd: source_root.to_path_buf(),
        };
        match runner.run(&spec) {
            Err(e) => return Err(fail(e)),
            Ok(result) if result.code != 0 => {
                return Err(fail(format!(
                    "exited with status {}: {}",
                    result.code,
                    result.stderr.trim()
                )))
            }
            Ok(_) => {}
        }
    }
    if !output.exists() {
        return Err(fail(format!("did not write its output `{}`", inv.output)));
    }
    Ok(())
}
