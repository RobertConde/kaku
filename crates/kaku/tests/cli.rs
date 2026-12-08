//! End-to-end tests: run the real `kaku` binary against a temp source tree
//! with trivial shell transforms (no typst, soffice or zip needed).

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn kaku(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kaku"))
        .args(args)
        .output()
        .unwrap()
}

const CONFIG: &str = r#"
version: 1
output: ../published
transforms:
  shout:
    run: tr a-z A-Z < "{in}" > "{out}"
    out: "{dir}/{stem}.up"
rules:
  - include: "**"
  - exclude: "private/**"
  - shout: "docs/*.txt"
"#;

#[test]
fn build_writes_the_output_tree_selected_and_transformed_by_the_rules() {
    let src = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    write(src.path(), "kaku.yaml", CONFIG);
    write(src.path(), "README.md", "read me");
    write(src.path(), "docs/a.txt", "hello");
    write(src.path(), "private/key.txt", "secret");

    let result = kaku(&[
        "build",
        "--config",
        src.path().join("kaku.yaml").to_str().unwrap(),
        "--out",
        out.path().to_str().unwrap(),
    ]);

    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        fs::read_to_string(out.path().join("README.md")).unwrap(),
        "read me"
    );
    assert_eq!(
        fs::read_to_string(out.path().join("docs/a.up")).unwrap(),
        "HELLO"
    );
    assert!(!out.path().join("private").exists());
    assert!(!out.path().join("docs/a.txt").exists());
}

#[test]
fn without_out_the_config_output_key_is_relative_to_the_config_folder() {
    let base = tempfile::tempdir().unwrap();
    let src = base.path().join("src");
    write(&src, "kaku.yaml", CONFIG);
    write(&src, "README.md", "read me");

    let result = kaku(&["build", "--config", src.join("kaku.yaml").to_str().unwrap()]);

    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        fs::read_to_string(base.path().join("published/README.md")).unwrap(),
        "read me"
    );
}

#[test]
fn dry_run_prints_source_rule_and_destination_and_writes_nothing() {
    let base = tempfile::tempdir().unwrap();
    let src = base.path().join("src");
    write(&src, "kaku.yaml", CONFIG);
    write(&src, "README.md", "read me");
    write(&src, "docs/a.txt", "hello");
    write(&src, "private/key.txt", "secret");

    let result = kaku(&[
        "build",
        "--dry-run",
        "--config",
        src.join("kaku.yaml").to_str().unwrap(),
    ]);

    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let stdout = String::from_utf8(result.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        vec![
            "README.md -> README.md  [rule 1: include **]",
            "docs/a.txt -> docs/a.up  [rule 3: shout docs/*.txt]",
            "kaku.yaml -> kaku.yaml  [rule 1: include **]",
        ]
    );
    assert!(!base.path().join("published").exists());
}

#[test]
fn check_warns_about_rules_that_match_nothing_and_still_succeeds() {
    let src = tempfile::tempdir().unwrap();
    write(
        src.path(),
        "kaku.yaml",
        "version: 1\noutput: ../out\nrules:\n  - include: \"**\"\n  - exclude: \"privte/**\"\n",
    );
    write(src.path(), "README.md", "x");

    let result = kaku(&[
        "check",
        "--config",
        src.path().join("kaku.yaml").to_str().unwrap(),
    ]);

    assert!(result.status.success());
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert!(
        stderr.contains("warning: rule 2 (exclude privte/**) matched nothing"),
        "{stderr}"
    );
}

#[test]
fn check_fails_on_an_invalid_config() {
    let src = tempfile::tempdir().unwrap();
    write(
        src.path(),
        "kaku.yaml",
        "version: 1\noutput: ../out\nrules:\n  - nosuch: \"**\"\n",
    );

    let result = kaku(&[
        "check",
        "--config",
        src.path().join("kaku.yaml").to_str().unwrap(),
    ]);

    assert!(!result.status.success());
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert!(stderr.contains("unknown transform `nosuch`"), "{stderr}");
}

#[test]
fn check_explain_shows_every_rule_that_touched_a_path_and_which_decided_it() {
    let src = tempfile::tempdir().unwrap();
    write(src.path(), "kaku.yaml", CONFIG);
    write(src.path(), "private/key.txt", "secret");

    let result = kaku(&[
        "check",
        "--config",
        src.path().join("kaku.yaml").to_str().unwrap(),
        "--explain",
        "private/key.txt",
    ]);

    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let stdout = String::from_utf8(result.stdout).unwrap();
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "rule 1 (include **): added `private/key.txt`",
            "rule 2 (exclude private/**): removed `private/key.txt`",
            "decided by rule 2",
        ]
    );
}

const MTIME_CONFIG: &str = r#"
version: 1
output: ../published
transforms:
  stamp:
    run: echo {mtime} > "{out}"
    out: "{dir}/{stem}.stamp"
rules:
  - include: "**"
  - stamp: "*.txt"
"#;

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .current_dir(dir)
        // 2023-11-14T22:13:20Z
        .env("GIT_AUTHOR_DATE", "1700000000 +0000")
        .env("GIT_COMMITTER_DATE", "1700000000 +0000")
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?} failed");
}

#[test]
fn mtime_is_the_last_commit_time_of_the_input_file() {
    let base = tempfile::tempdir().unwrap();
    let src = base.path().join("src");
    write(&src, "kaku.yaml", MTIME_CONFIG);
    write(&src, "note.txt", "hi");
    git(&src, &["init", "-q"]);
    git(&src, &["add", "."]);
    git(&src, &["commit", "-q", "-m", "init"]);
    // touching the file later must not change its commit time
    std::thread::sleep(std::time::Duration::from_millis(1100));
    write(&src, "note.txt", "hi");

    let result = kaku(&["build", "--config", src.join("kaku.yaml").to_str().unwrap()]);

    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        fs::read_to_string(base.path().join("published/note.stamp"))
            .unwrap()
            .trim(),
        "1700000000"
    );
}

#[test]
fn mtime_outside_git_is_an_error_not_a_fallback_to_file_time() {
    let base = tempfile::tempdir().unwrap();
    let src = base.path().join("src");
    write(&src, "kaku.yaml", MTIME_CONFIG);
    write(&src, "note.txt", "hi");

    let result = kaku(&["build", "--config", src.join("kaku.yaml").to_str().unwrap()]);

    assert!(!result.status.success());
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert!(stderr.contains("not a git repository"), "{stderr}");
    assert!(!base.path().join("published").exists());
}

#[test]
fn build_fails_up_front_naming_every_missing_required_tool() {
    let base = tempfile::tempdir().unwrap();
    let src = base.path().join("src");
    write(
        &src,
        "kaku.yaml",
        r#"
version: 1
output: ../published
transforms:
  a:
    requires: kaku-no-such-tool
    run: echo ran > "{out}"
    out: "{dir}/{stem}.a"
  b:
    requires: [sh, kaku-also-missing]
    run: echo ran > "{out}"
    out: "{dir}/{stem}.b"
rules:
  - include: "**"
  - a: "*.x"
  - b: "*.y"
"#,
    );
    write(&src, "one.x", "1");
    write(&src, "two.y", "2");

    let result = kaku(&["build", "--config", src.join("kaku.yaml").to_str().unwrap()]);

    assert!(!result.status.success());
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert!(
        stderr.contains("required tool `kaku-no-such-tool` not found"),
        "{stderr}"
    );
    assert!(
        stderr.contains("required tool `kaku-also-missing` not found"),
        "{stderr}"
    );
    assert!(!stderr.contains("`sh` not found"), "{stderr}");
    assert!(
        !base.path().join("published").exists(),
        "nothing may run or be written"
    );
}

#[test]
fn check_warns_about_missing_required_tools_without_failing() {
    let src = tempfile::tempdir().unwrap();
    write(
        src.path(),
        "kaku.yaml",
        r#"
version: 1
output: ../out
transforms:
  a:
    requires: kaku-no-such-tool
    run: "true"
    out: "{dir}/{stem}.a"
rules:
  - include: "**"
  - a: "*.x"
"#,
    );
    write(src.path(), "one.x", "1");

    let result = kaku(&[
        "check",
        "--config",
        src.path().join("kaku.yaml").to_str().unwrap(),
    ]);

    assert!(result.status.success());
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert!(
        stderr.contains("warning: required tool `kaku-no-such-tool` not found on PATH"),
        "{stderr}"
    );
}

#[test]
fn a_failing_command_in_the_middle_of_a_block_fails_the_transform() {
    let src = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    write(
        src.path(),
        "kaku.yaml",
        r#"
version: 1
transforms:
  t:
    run: |
      cp "{in}" "{out}"
      false
      echo still-running
    out: "{stem}.out"
rules:
  - include: "**"
  - t: "*.txt"
"#,
    );
    write(src.path(), "a.txt", "x");

    let result = kaku(&[
        "build",
        "--config",
        src.path().join("kaku.yaml").to_str().unwrap(),
        "--out",
        out.path().to_str().unwrap(),
    ]);

    assert!(!result.status.success(), "the build must fail");
    assert!(!out.path().join("a.out").exists(), "nothing is published");
}
