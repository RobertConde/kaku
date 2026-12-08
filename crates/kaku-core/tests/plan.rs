//! Tests at the Plan seam: config + source listing + mtimes in, Plan out.
//! Nothing here touches the filesystem or runs a command.

use kaku_core::{plan, Config, Mtimes, NoMtimes};

#[test]
fn include_everything_maps_each_source_to_the_same_destination() {
    let config = Config::from_yaml(
        r#"
version: 1
output: ../published
rules:
  - include: "**"
"#,
    )
    .unwrap();

    let listing = ["README.md", "docs/a.typ", "private/key.txt"];
    let p = plan(&config, &listing, &NoMtimes).unwrap();

    assert_eq!(
        p.destinations(),
        vec!["README.md", "docs/a.typ", "private/key.txt"]
    );
}

#[test]
fn exclude_removes_matching_entries_from_the_working_set() {
    let config = Config::from_yaml(
        r#"
version: 1
output: ../published
rules:
  - include: "**"
  - exclude: ["private/**", "**/_archive/**"]
"#,
    )
    .unwrap();

    let listing = [
        "README.md",
        "private/key.txt",
        "docs/_archive/old.txt",
        "docs/a.typ",
    ];
    let p = plan(&config, &listing, &NoMtimes).unwrap();

    assert_eq!(p.destinations(), vec!["README.md", "docs/a.typ"]);
}

#[test]
fn star_stays_within_a_folder_and_double_star_crosses_folders() {
    let config = Config::from_yaml(
        r#"
version: 1
output: ../published
rules:
  - include: ["docs/*.md", "src/**/*.rs"]
"#,
    )
    .unwrap();

    let listing = [
        "docs/a.md",
        "docs/sub/b.md",
        "src/main.rs",
        "src/deep/er/lib.rs",
        "other/c.rs",
    ];
    let p = plan(&config, &listing, &NoMtimes).unwrap();

    assert_eq!(
        p.destinations(),
        vec!["docs/a.md", "src/main.rs", "src/deep/er/lib.rs"]
    );
}

#[test]
fn transform_rule_replaces_its_inputs_with_its_output_and_records_the_invocation() {
    let config = Config::from_yaml(
        r#"
version: 1
output: ../published
transforms:
  typst:
    run: typst compile "{in}" "{out}" --cache "{tmp}"
    out: "{dir}/{stem}.pdf"
rules:
  - include: "**"
  - typst: "docs/**/*.typ"
"#,
    )
    .unwrap();

    let listing = ["README.md", "docs/a.typ", "docs/sub/b.typ"];
    let p = plan(&config, &listing, &NoMtimes).unwrap();

    assert_eq!(
        p.destinations(),
        vec!["README.md", "docs/a.pdf", "docs/sub/b.pdf"]
    );

    let inv = p.invocations();
    assert_eq!(inv.len(), 2);
    assert_eq!(inv[0].transform, "typst");
    assert_eq!(inv[0].input, "docs/a.typ");
    assert_eq!(inv[0].output, "docs/a.pdf");
    // Plan resolves name-like placeholders; {in}, {out} and {tmp} are left for Build,
    // which alone knows the absolute paths
    assert_eq!(
        inv[0].run,
        vec![r#"typst compile "{in}" "{out}" --cache "{tmp}""#]
    );
}

#[test]
fn include_to_maps_the_destination_using_rest_and_numbered_captures() {
    let config = Config::from_yaml(
        r#"
version: 1
output: ../published
rules:
  - include: "staging/**"
    to: "{rest}"
  - include: "notes/*/*.md"
    to: "all/{2}-from-{1}.md"
"#,
    )
    .unwrap();

    let listing = [
        "staging/a.txt",
        "staging/sub/b.txt",
        "notes/alice/x.md",
        "other.txt",
    ];
    let p = plan(&config, &listing, &NoMtimes).unwrap();

    assert_eq!(
        p.destinations(),
        vec!["a.txt", "sub/b.txt", "all/x-from-alice.md"]
    );
}

#[test]
fn two_entries_resolving_to_one_destination_is_an_error_naming_both_sources() {
    let config = Config::from_yaml(
        r#"
version: 1
output: ../published
rules:
  - include: "**"
  - include: "staging/**"
    to: "{rest}"
"#,
    )
    .unwrap();

    let listing = ["page.md", "staging/page.md"];
    let errors = plan(&config, &listing, &NoMtimes).unwrap_err();
    assert_eq!(errors.len(), 1);
    let err = errors[0].to_string();

    assert!(err.contains("`page.md`"), "{err}");
    assert!(err.contains("`staging/page.md`"), "{err}");
    assert!(err.contains("collision"), "{err}");
}

#[test]
fn re_including_the_same_source_at_the_same_destination_is_a_no_op() {
    let config = Config::from_yaml(
        r#"
version: 1
output: ../published
rules:
  - include: "**"
  - include: "docs/**"
"#,
    )
    .unwrap();

    let listing = ["README.md", "docs/a.md"];
    let p = plan(&config, &listing, &NoMtimes).unwrap();

    assert_eq!(p.destinations(), vec!["README.md", "docs/a.md"]);
}

#[test]
fn overwrite_true_lets_a_later_rule_replace_the_entry_at_a_destination() {
    let config = Config::from_yaml(
        r#"
version: 1
output: ../published
rules:
  - include: "**"
  - include: "staging/**"
    to: "{rest}"
    overwrite: true
"#,
    )
    .unwrap();

    let listing = ["page.md", "staging/page.md"];
    let p = plan(&config, &listing, &NoMtimes).unwrap();

    assert_eq!(p.destinations(), vec!["staging/page.md", "page.md"]);
    assert_eq!(p.source_of("page.md"), Some("staging/page.md"));
    assert_eq!(p.source_of("staging/page.md"), Some("staging/page.md"));
}

struct FixedMtimes(Vec<(&'static str, i64)>);

impl Mtimes for FixedMtimes {
    fn mtime(&self, source: &str) -> Result<i64, String> {
        self.0
            .iter()
            .find(|(p, _)| *p == source)
            .map(|(_, t)| *t)
            .ok_or_else(|| format!("no commit time for {source}"))
    }
}

#[test]
fn mtime_placeholder_is_the_commit_time_of_the_source_file() {
    let config = Config::from_yaml(
        r#"
version: 1
output: ../published
transforms:
  typst:
    run: typst compile --creation-timestamp {mtime} "{in}" "{out}"
    out: "{dir}/{stem}.pdf"
rules:
  - include: "**"
  - typst: "docs/*.typ"
"#,
    )
    .unwrap();

    let mtimes = FixedMtimes(vec![("docs/a.typ", 1_700_000_000)]);
    let p = plan(&config, &["docs/a.typ"], &mtimes).unwrap();

    assert_eq!(
        p.invocations()[0].run,
        vec![r#"typst compile --creation-timestamp 1700000000 "{in}" "{out}""#]
    );
}

#[test]
fn the_example_config_plans_as_documented() {
    let config = Config::from_yaml(include_str!("../../../kaku.example.yaml")).unwrap();

    let listing = [
        "README.md",
        "docs/guide.typ",
        "docs/_archive/old.typ",
        "private/notes.txt",
        "report.docx",
        "data/sheet.xlsx",
        "assets/large-folder/a.bin",
        "assets/large-folder/b.bin",
        "staging/hello.md",
    ];
    let mtimes = FixedMtimes(vec![
        ("docs/guide.typ", 1_700_000_000),
        ("report.docx", 1_700_000_000),
        ("data/sheet.xlsx", 1_700_000_000),
    ]);
    let p = plan(&config, &listing, &mtimes).unwrap();

    assert_eq!(
        p.destinations(),
        vec![
            "README.md",
            "docs/guide.pdf",
            "report.pdf",
            "data/sheet.pdf",
            "assets/large-folder.zip",
            "hello.md",
        ]
    );

    let zip = p
        .invocations()
        .iter()
        .find(|i| i.transform == "zip")
        .unwrap();
    assert_eq!(zip.input, "assets/large-folder");
    assert_eq!(zip.output, "assets/large-folder.zip");
}

#[test]
fn explain_lists_every_rule_that_touched_a_path_including_removed_ones() {
    use kaku_core::{Effect, Step};

    let config = Config::from_yaml(
        r#"
version: 1
output: ../published
transforms:
  typst:
    run: typst compile "{in}" "{out}"
    out: "{dir}/{stem}.pdf"
rules:
  - include: "**"
  - exclude: "private/**"
  - typst: "docs/*.typ"
"#,
    )
    .unwrap();
    let p = plan(&config, &["docs/a.typ", "private/key.txt"], &NoMtimes).unwrap();

    let step = |rule, text: &str, effect| Step {
        rule,
        rule_text: text.to_string(),
        effect,
    };

    // a removed path: added by rule 1, removed by rule 2
    assert_eq!(
        p.explain("private/key.txt"),
        vec![
            step(
                1,
                "include **",
                Effect::Added {
                    dest: "private/key.txt".into()
                }
            ),
            step(
                2,
                "exclude private/**",
                Effect::Removed {
                    dest: "private/key.txt".into()
                }
            ),
        ]
    );
    // a transformed path is explained by its source and by its output alike
    let expected = vec![
        step(
            1,
            "include **",
            Effect::Added {
                dest: "docs/a.typ".into(),
            },
        ),
        step(
            3,
            "typst docs/*.typ",
            Effect::Transformed {
                from: "docs/a.typ".into(),
                to: "docs/a.pdf".into(),
            },
        ),
    ];
    assert_eq!(p.explain("docs/a.typ"), expected);
    assert_eq!(p.explain("docs/a.pdf"), expected);
    assert_eq!(p.explain("never/seen.txt"), vec![]);
}

#[test]
fn rules_that_matched_nothing_are_reported_as_warnings() {
    let config = Config::from_yaml(
        r#"
version: 1
output: ../published
transforms:
  typst:
    run: typst compile "{in}" "{out}"
    out: "{dir}/{stem}.pdf"
rules:
  - include: "**"
  - exclude: "privte/**"
  - typst: "docs/*.typ"
"#,
    )
    .unwrap();
    let p = plan(&config, &["README.md", "docs/a.md"], &NoMtimes).unwrap();

    assert_eq!(
        p.warnings(),
        vec![
            "rule 2 (exclude privte/**) matched nothing".to_string(),
            "rule 3 (typst docs/*.typ) matched nothing".to_string(),
        ]
    );
}

#[test]
fn required_tools_are_those_of_the_transforms_the_plan_actually_invokes() {
    let config = Config::from_yaml(
        r#"
version: 1
output: ../published
transforms:
  typst:
    requires: typst
    run: typst compile "{in}" "{out}"
    out: "{dir}/{stem}.pdf"
  pack:
    requires: [zip, tar]
    run: pack "{in}" "{out}"
    out: "{dir}/{name}.zip"
  unused:
    requires: never-needed
    run: x
    out: "{dir}/{stem}.x"
rules:
  - include: "**"
  - typst: "docs/*.typ"
  - typst: "more/*.typ"
"#,
    )
    .unwrap();
    let p = plan(&config, &["docs/a.typ", "more/b.typ"], &NoMtimes).unwrap();

    assert_eq!(p.required_tools(), vec!["typst".to_string()]);
}

#[test]
fn run_may_be_a_list_of_commands_resolved_one_by_one() {
    let config = Config::from_yaml(
        r#"
version: 1
output: ../published
transforms:
  two:
    run:
      - check-version
      - tool "{in}" --name {stem} "{out}"
    out: "{dir}/{stem}.o"
rules:
  - include: "**"
  - two: "*.i"
"#,
    )
    .unwrap();
    let p = plan(&config, &["a.i"], &NoMtimes).unwrap();

    assert_eq!(
        p.invocations()[0].run,
        vec![
            "check-version".to_string(),
            r#"tool "{in}" --name a "{out}""#.to_string()
        ]
    );
}

#[test]
fn every_config_error_is_reported_together() {
    let config = Config::from_yaml(
        r#"
version: 1
output: ../published
rules:
  - include: "**"
  - nosuch: "*.a"
  - alsomissing: "*.b"
"#,
    )
    .unwrap();

    let errors = plan(&config, &["x.a"], &NoMtimes).unwrap_err();

    let text: Vec<String> = errors.iter().map(|e| e.to_string()).collect();
    assert_eq!(text.len(), 2, "{text:?}");
    assert!(text[0].contains("nosuch"), "{text:?}");
    assert!(text[1].contains("alsomissing"), "{text:?}");
}

#[test]
fn transform_rule_to_overrides_the_transforms_out_whatever_the_key_order() {
    for rule in [
        r#"{ typst: "A/**/docs/*.typ", to: "A/{1}/{stem}.pdf" }"#,
        r#"{ to: "A/{1}/{stem}.pdf", typst: "A/**/docs/*.typ" }"#,
    ] {
        let config = Config::from_yaml(&format!(
            r#"
version: 1
transforms:
  typst:
    run: "typst compile {{in}} {{out}}"
    out: "{{dir}}/{{stem}}.pdf"
rules:
  - include: "**"
  - {rule}
"#
        ))
        .unwrap();
        let p = plan(&config, &["A/one/docs/x.typ"], &NoMtimes).unwrap();
        assert_eq!(p.destinations(), vec!["A/one/x.pdf"], "rule: {rule}");
    }
}

#[test]
fn a_rule_naming_two_transforms_is_an_error() {
    let config = Config::from_yaml(
        r#"
version: 1
transforms:
  a: { run: "true", out: "{stem}.a" }
  b: { run: "true", out: "{stem}.b" }
rules:
  - include: "**"
  - { a: "*.x", b: "*.x" }
"#,
    )
    .unwrap();
    assert!(plan(&config, &["f.x"], &NoMtimes).is_err());
}
