//! kaku-core: Plan, Build and Sync. See DESIGN.md.

use globset::Glob;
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
struct Rule {
    include: String,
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
    let mut destinations = Vec::new();
    for rule in &config.rules {
        let matcher = Glob::new(&rule.include)
            .map_err(|e| Error::Config(e.to_string()))?
            .compile_matcher();
        for path in listing {
            if matcher.is_match(path) {
                destinations.push(path.to_string());
            }
        }
    }
    Ok(Plan { destinations })
}
