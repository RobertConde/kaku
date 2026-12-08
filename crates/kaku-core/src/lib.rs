//! kaku-core: Plan, Build and Sync. See DESIGN.md.

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug)]
pub enum Error {
    Config(String),
}

#[derive(Debug, Deserialize)]
pub struct Config {
    #[serde(default)]
    transforms: HashMap<String, Transform>,
    rules: Vec<Rule>,
}

#[derive(Debug, Deserialize)]
struct Transform {
    run: String,
    out: String,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Rule {
    Include { include: Patterns },
    Exclude { exclude: Patterns },
    Apply(HashMap<String, Patterns>),
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Patterns {
    One(String),
    Many(Vec<String>),
}

impl Patterns {
    fn compile(&self) -> Result<GlobSet, Error> {
        let list: Vec<&String> = match self {
            Patterns::One(p) => vec![p],
            Patterns::Many(ps) => ps.iter().collect(),
        };
        let mut b = GlobSetBuilder::new();
        for p in list {
            b.add(
                GlobBuilder::new(p)
                    .literal_separator(true)
                    .build()
                    .map_err(|e| Error::Config(e.to_string()))?,
            );
        }
        b.build().map_err(|e| Error::Config(e.to_string()))
    }
}

impl Config {
    pub fn from_yaml(text: &str) -> Result<Config, Error> {
        serde_yaml::from_str(text).map_err(|e| Error::Config(e.to_string()))
    }
}

/// Source of last-commit times for `{mtime}`.
pub trait Mtimes {}

pub struct NoMtimes;
impl Mtimes for NoMtimes {}

/// One planned run of a transform. Path placeholders are already resolved;
/// execution-time ones (`{tmp}`, `{outdir}`, ...) are left for Build.
#[derive(Debug, Clone, PartialEq)]
pub struct Invocation {
    pub transform: String,
    pub input: String,
    pub output: String,
    pub run: String,
}

#[derive(Debug)]
struct Entry {
    /// What a transform reading this entry takes as input.
    input: String,
    dest: String,
}

#[derive(Debug)]
pub struct Plan {
    entries: Vec<Entry>,
    invocations: Vec<Invocation>,
}

impl Plan {
    pub fn destinations(&self) -> Vec<&str> {
        self.entries.iter().map(|e| e.dest.as_str()).collect()
    }

    pub fn invocations(&self) -> &[Invocation] {
        &self.invocations
    }
}

fn expand(template: &str, input: &str, output: &str) -> String {
    let path = Path::new(input);
    let dir = path.parent().and_then(|p| p.to_str()).unwrap_or("");
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let s = template
        .replace("{dir}", dir)
        .replace("{stem}", stem)
        .replace("{name}", name)
        .replace("{in}", input)
        .replace("{out}", output);
    // a top-level file has an empty {dir}: "{dir}/x" must not become "/x"
    s.strip_prefix('/')
        .filter(|_| dir.is_empty())
        .unwrap_or(&s)
        .to_string()
}

pub fn plan(config: &Config, listing: &[&str], _mtimes: &dyn Mtimes) -> Result<Plan, Error> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut invocations: Vec<Invocation> = Vec::new();
    for rule in &config.rules {
        match rule {
            Rule::Include { include } => {
                let matcher = include.compile()?;
                for path in listing {
                    if matcher.is_match(path) {
                        entries.push(Entry {
                            input: path.to_string(),
                            dest: path.to_string(),
                        });
                    }
                }
            }
            Rule::Exclude { exclude } => {
                let matcher = exclude.compile()?;
                entries.retain(|e| !matcher.is_match(&e.dest));
            }
            Rule::Apply(map) => {
                let (name, patterns) = map
                    .iter()
                    .next()
                    .ok_or_else(|| Error::Config("empty rule".into()))?;
                let transform = config
                    .transforms
                    .get(name)
                    .ok_or_else(|| Error::Config(format!("unknown transform `{name}`")))?;
                let matcher = patterns.compile()?;
                for entry in entries.iter_mut().filter(|e| matcher.is_match(&e.dest)) {
                    let output = expand(&transform.out, &entry.dest, "");
                    invocations.push(Invocation {
                        transform: name.clone(),
                        input: entry.input.clone(),
                        run: expand(&transform.run, &entry.input, &output),
                        output: output.clone(),
                    });
                    entry.input = output.clone();
                    entry.dest = output;
                }
            }
        }
    }
    Ok(Plan {
        entries,
        invocations,
    })
}
