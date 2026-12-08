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
