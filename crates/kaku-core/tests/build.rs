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
    seen: std::cell::RefCell<Vec<CommandSpec>>,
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
        self.seen.borrow_mut().push(spec.clone());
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
    assert_eq!(runner.seen.borrow().len(), 1);
}
