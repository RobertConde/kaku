//! kaku-core: Plan, Build and Sync. See DESIGN.md.

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use serde::Deserialize;

#[derive(Debug)]
pub enum Error {
    Config(String),
}

#[derive(Debug, Deserialize)]
pub struct Config {
    rules: Vec<Rule>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Rule {
    Include { include: Patterns },
    Exclude { exclude: Patterns },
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

#[derive(Debug)]
pub struct Plan {
    destinations: Vec<String>,
}

impl Plan {
    pub fn destinations(&self) -> Vec<&str> {
        self.destinations.iter().map(String::as_str).collect()
    }
}

pub fn plan(config: &Config, listing: &[&str], _mtimes: &dyn Mtimes) -> Result<Plan, Error> {
    let mut destinations: Vec<String> = Vec::new();
    for rule in &config.rules {
        match rule {
            Rule::Include { include } => {
                let matcher = include.compile()?;
                for path in listing {
                    if matcher.is_match(path) {
                        destinations.push(path.to_string());
                    }
                }
            }
            Rule::Exclude { exclude } => {
                let matcher = exclude.compile()?;
                destinations.retain(|d| !matcher.is_match(d));
            }
        }
    }
    Ok(Plan { destinations })
}
