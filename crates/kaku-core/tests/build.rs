//! Tests at the Build seam: a Plan, a source root and a Runner in; an output tree out.
//! Real tempdirs, fake Runner: no external tool is ever run.

use kaku_core::{build, plan, CommandOutput, CommandSpec, Config, NoMtimes, Runner};
use std::fs;
use std::path::Path;

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

#[test]
fn a_plan_without_transforms_copies_selected_files_to_their_destinations() {
    let src = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    write(src.path(), "README.md", "hello");
    write(src.path(), "docs/a.md", "doc a");
    write(src.path(), "private/key.txt", "secret");

    let config = Config::from_yaml(
        r#"
version: 1
output: ../published
rules:
  - include: "**"
  - exclude: "private/**"
"#,
    )
    .unwrap();
    let listing = ["README.md", "docs/a.md", "private/key.txt"];
    let p = plan(&config, &listing, &NoMtimes).unwrap();

    build(&p, src.path(), &kaku_core::NoRunner, out.path()).unwrap();

    assert_eq!(
        fs::read_to_string(out.path().join("README.md")).unwrap(),
        "hello"
    );
    assert_eq!(
        fs::read_to_string(out.path().join("docs/a.md")).unwrap(),
        "doc a"
    );
    assert!(!out.path().join("private").exists());
}

/// A fake tool: understands scripts of the form `upper "<in>" "<out>"`,
/// writes the uppercased input to the output, and records every script it saw.
struct FakeRunner {
    seen: std::sync::Mutex<Vec<CommandSpec>>,
}

impl FakeRunner {
    fn new() -> Self {
        FakeRunner {
            seen: Default::default(),
        }
    }
}

impl Runner for FakeRunner {
    fn run(&self, spec: &CommandSpec) -> Result<CommandOutput, String> {
        self.seen.lock().unwrap().push(spec.clone());
        let args: Vec<&str> = spec.script.split('"').collect();
        // `upper "<in>" "<out>"` splits as ["upper ", in, " ", out, ""]
        let (input, output) = (args[1], args[3]);
        let text = fs::read_to_string(input).map_err(|e| e.to_string())?;
        fs::write(output, text.to_uppercase()).map_err(|e| e.to_string())?;
        Ok(CommandOutput {
            code: 0,
            stdout: String::new(),
            stderr: String::new(),
        })
    }
}

#[test]
fn a_transform_runs_through_the_runner_and_replaces_its_input_in_the_output_tree() {
    let src = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    write(src.path(), "README.md", "keep me");
    write(src.path(), "docs/a.txt", "hello");

    let config = Config::from_yaml(
        r#"
version: 1
output: ../published
transforms:
  upper:
    run: upper "{in}" "{out}"
    out: "{dir}/{stem}.up"
rules:
  - include: "**"
  - upper: "docs/*.txt"
"#,
    )
    .unwrap();
    let p = plan(&config, &["README.md", "docs/a.txt"], &NoMtimes).unwrap();

    let runner = FakeRunner::new();
    build(&p, src.path(), &runner, out.path()).unwrap();

    assert_eq!(
        fs::read_to_string(out.path().join("docs/a.up")).unwrap(),
        "HELLO"
    );
    assert_eq!(
        fs::read_to_string(out.path().join("README.md")).unwrap(),
        "keep me"
    );
    assert!(!out.path().join("docs/a.txt").exists());
    assert_eq!(runner.seen.lock().unwrap().len(), 1);
}

/// A tool that always exits with a failure status and complains on stderr.
struct FailingRunner;

impl Runner for FailingRunner {
    fn run(&self, _spec: &CommandSpec) -> Result<CommandOutput, String> {
        Ok(CommandOutput {
            code: 1,
            stdout: String::new(),
            stderr: "unknown font family".into(),
        })
    }
}

#[test]
fn a_nonzero_exit_fails_the_build_and_leaves_the_output_tree_untouched() {
    let src = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    write(src.path(), "README.md", "keep me");
    write(src.path(), "docs/a.txt", "hello");

    let config = Config::from_yaml(
        r#"
version: 1
output: ../published
transforms:
  upper:
    run: upper "{in}" "{out}"
    out: "{dir}/{stem}.up"
rules:
  - include: "**"
  - upper: "docs/*.txt"
"#,
    )
    .unwrap();
    let p = plan(&config, &["README.md", "docs/a.txt"], &NoMtimes).unwrap();

    let errors = build(&p, src.path(), &FailingRunner, out.path()).unwrap_err();

    let text: Vec<String> = errors.iter().map(|e| e.to_string()).collect();
    assert_eq!(errors.len(), 1, "{text:?}");
    assert!(text[0].contains("upper"), "{text:?}");
    assert!(text[0].contains("unknown font family"), "{text:?}");
    assert_eq!(fs::read_dir(out.path()).unwrap().count(), 0);
}

/// A tool that claims success but writes nothing.
struct NoopRunner;

impl Runner for NoopRunner {
    fn run(&self, _spec: &CommandSpec) -> Result<CommandOutput, String> {
        Ok(CommandOutput {
            code: 0,
            stdout: String::new(),
            stderr: String::new(),
        })
    }
}

const UPPER_CONFIG: &str = r#"
version: 1
output: ../published
transforms:
  upper:
    run: upper "{in}" "{out}"
    out: "{dir}/{stem}.up"
rules:
  - include: "**"
  - upper: "docs/*.txt"
"#;

#[test]
fn a_transform_that_does_not_write_its_output_fails_the_build() {
    let src = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    write(src.path(), "docs/a.txt", "hello");
    let config = Config::from_yaml(UPPER_CONFIG).unwrap();
    let p = plan(&config, &["docs/a.txt"], &NoMtimes).unwrap();

    let errors = build(&p, src.path(), &NoopRunner, out.path()).unwrap_err();

    let msg = errors[0].to_string();
    assert!(msg.contains("docs/a.up"), "{msg}");
    assert!(msg.contains("did not write"), "{msg}");
    assert_eq!(fs::read_dir(out.path()).unwrap().count(), 0);
}

#[test]
fn every_error_is_reported_together_whatever_stage_it_came_from() {
    let src = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    write(src.path(), "docs/a.txt", "hello");
    write(src.path(), "docs/b.txt", "world");
    // listed in the plan below but absent on disk
    let config = Config::from_yaml(UPPER_CONFIG).unwrap();
    let p = plan(
        &config,
        &["docs/a.txt", "docs/b.txt", "missing.md"],
        &NoMtimes,
    )
    .unwrap();

    let errors = build(&p, src.path(), &FailingRunner, out.path()).unwrap_err();

    let all: Vec<String> = errors.iter().map(|e| e.to_string()).collect();
    assert_eq!(errors.len(), 3, "{all:?}");
    assert!(all.iter().any(|e| e.contains("docs/a.txt")), "{all:?}");
    assert!(all.iter().any(|e| e.contains("docs/b.txt")), "{all:?}");
    assert!(all.iter().any(|e| e.contains("missing.md")), "{all:?}");
    assert_eq!(fs::read_dir(out.path()).unwrap().count(), 0);
}

#[test]
fn transform_env_is_passed_to_the_runner_sorted_by_name() {
    let src = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    write(src.path(), "docs/a.txt", "hello");
    let config = Config::from_yaml(
        r#"
version: 1
output: ../published
transforms:
  upper:
    run: upper "{in}" "{out}"
    out: "{dir}/{stem}.up"
    env: { TZ: UTC, LC_ALL: C }
rules:
  - include: "**"
  - upper: "docs/*.txt"
"#,
    )
    .unwrap();
    let p = plan(&config, &["docs/a.txt"], &NoMtimes).unwrap();

    let runner = FakeRunner::new();
    build(&p, src.path(), &runner, out.path()).unwrap();

    assert_eq!(
        runner.seen.lock().unwrap()[0].env,
        vec![
            ("LC_ALL".to_string(), "C".to_string()),
            ("TZ".to_string(), "UTC".to_string())
        ]
    );
}

/// Records the highest number of commands in flight at the same moment.
struct ConcurrencyProbe {
    active: std::sync::atomic::AtomicUsize,
    peak: std::sync::atomic::AtomicUsize,
}

impl Runner for ConcurrencyProbe {
    fn run(&self, spec: &CommandSpec) -> Result<CommandOutput, String> {
        use std::sync::atomic::Ordering::SeqCst;
        let now = self.active.fetch_add(1, SeqCst) + 1;
        self.peak.fetch_max(now, SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(150));
        self.active.fetch_sub(1, SeqCst);
        let args: Vec<&str> = spec.script.split('"').collect();
        fs::write(args[3], "x").map_err(|e| e.to_string())?;
        Ok(CommandOutput {
            code: 0,
            stdout: String::new(),
            stderr: String::new(),
        })
    }
}

fn peak_concurrency(parallel_line: &str) -> usize {
    let src = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    for f in ["docs/a.txt", "docs/b.txt", "docs/c.txt"] {
        write(src.path(), f, "x");
    }
    let config = Config::from_yaml(&format!(
        r#"
version: 1
output: ../published
transforms:
  upper:
    {parallel_line}
    run: upper "{{in}}" "{{out}}"
    out: "{{dir}}/{{stem}}.up"
rules:
  - include: "**"
  - upper: "docs/*.txt"
"#
    ))
    .unwrap();
    let p = plan(
        &config,
        &["docs/a.txt", "docs/b.txt", "docs/c.txt"],
        &NoMtimes,
    )
    .unwrap();
    let probe = ConcurrencyProbe {
        active: 0.into(),
        peak: 0.into(),
    };
    build(&p, src.path(), &probe, out.path()).unwrap();
    probe.peak.load(std::sync::atomic::Ordering::SeqCst)
}

#[test]
fn parallel_transforms_run_concurrently() {
    assert!(peak_concurrency("parallel: true") >= 2);
}

#[test]
fn transforms_are_sequential_unless_marked_parallel() {
    assert_eq!(peak_concurrency("parallel: false"), 1);
}
