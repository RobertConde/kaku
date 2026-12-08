//! Tests at the Plan seam: config + source listing + mtimes in, Plan out.
//! Nothing here touches the filesystem or runs a command.

use kaku_core::{plan, Config, NoMtimes};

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
