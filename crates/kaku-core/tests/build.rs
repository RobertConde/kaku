//! Tests at the Build seam: a Plan, a source root and a Runner in; an output tree out.
//! Real tempdirs, fake Runner: no external tool is ever run.

use kaku_core::{plan, Config, NoMtimes};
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

    kaku_core::build(&p, src.path(), &kaku_core::NoRunner, out.path()).unwrap();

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
