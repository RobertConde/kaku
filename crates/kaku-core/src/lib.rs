//! kaku-core: Plan, Build and Sync. See DESIGN.md.

mod build;
mod sync;
pub use build::{build, CommandOutput, CommandSpec, NoRunner, Report, Runner};
pub use sync::{sync, SyncReport};

use regex::Regex;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

#[derive(Debug)]
pub enum Error {
    Config(String),
    Io(String),
    Transform {
        transform: String,
        input: String,
        detail: String,
    },
    Collision {
        dest: String,
        sources: Vec<String>,
    },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Config(msg) => write!(f, "config error: {msg}"),
            Error::Io(msg) => write!(f, "io error: {msg}"),
            Error::Transform {
                transform,
                input,
                detail,
            } => write!(f, "transform `{transform}` failed on `{input}`: {detail}"),
            Error::Collision { dest, sources } => {
                let list: Vec<String> = sources.iter().map(|s| format!("`{s}`")).collect();
                write!(f, "collision at `{dest}`: from {}", list.join(" and "))
            }
        }
    }
}

impl std::error::Error for Error {}

#[derive(Debug, Deserialize)]
pub struct Config {
    #[serde(default)]
    output: Option<String>,
    #[serde(default)]
    transforms: HashMap<String, Transform>,
    rules: Vec<Rule>,
}

#[derive(Debug, Deserialize)]
struct Transform {
    /// `dir`: consume the working-set files under a folder as one input.
    #[serde(default)]
    input: Option<String>,
    #[serde(default)]
    env: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    parallel: bool,
    /// Tools that must exist on the machine; a name or a list of names.
    #[serde(default)]
    requires: Option<Patterns>,
    /// One command, a block, or a list of commands run in order.
    run: Patterns,
    out: String,
}

impl Transform {
    fn requires_list(&self) -> Vec<String> {
        match &self.requires {
            None => Vec::new(),
            Some(Patterns::One(t)) => vec![t.clone()],
            Some(Patterns::Many(ts)) => ts.clone(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Rule {
    Include {
        include: Patterns,
        #[serde(default)]
        to: Option<String>,
        #[serde(default)]
        overwrite: bool,
    },
    Exclude {
        exclude: Patterns,
    },
    Apply {
        #[serde(default)]
        to: Option<String>,
        #[serde(flatten)]
        transforms: BTreeMap<String, Patterns>,
    },
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Patterns {
    One(String),
    Many(Vec<String>),
}

/// A strict, anchored glob: `*` stays within a folder, `**` crosses folders.
/// Remembers what each wildcard matched, for `{1}`, `{2}` and `{rest}`.
struct Glob {
    re: Regex,
    ends_with_double_star: bool,
}

struct Captures {
    groups: Vec<String>,
    rest: String,
}

impl Glob {
    fn new(pattern: &str) -> Result<Glob, Error> {
        let mut re = String::from("^");
        let chars: Vec<char> = pattern.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            match chars[i] {
                '*' if chars.get(i + 1) == Some(&'*') => {
                    if chars.get(i + 2) == Some(&'/') {
                        re.push_str("(?:(.*)/)?");
                        i += 3;
                    } else {
                        re.push_str("(.*)");
                        i += 2;
                    }
                    continue;
                }
                '*' => re.push_str("([^/]*)"),
                '?' => re.push_str("[^/]"),
                c => re.push_str(&regex::escape(&c.to_string())),
            }
            i += 1;
        }
        re.push('$');
        Ok(Glob {
            re: Regex::new(&re).map_err(|e| Error::Config(e.to_string()))?,
            ends_with_double_star: pattern.ends_with("**"),
        })
    }

    fn captures(&self, path: &str) -> Option<Captures> {
        let caps = self.re.captures(path)?;
        let groups: Vec<String> = caps
            .iter()
            .skip(1)
            .map(|m| m.map_or("", |m| m.as_str()).to_string())
            .collect();
        let rest = if self.ends_with_double_star {
            groups.last().cloned().unwrap_or_default()
        } else {
            String::new()
        };
        Some(Captures { groups, rest })
    }
}

struct Matcher(Vec<Glob>);

impl Matcher {
    fn captures(&self, path: &str) -> Option<Captures> {
        self.0.iter().find_map(|g| g.captures(path))
    }
    fn is_match(&self, path: &str) -> bool {
        self.captures(path).is_some()
    }
}

impl Patterns {
    fn compile(&self) -> Result<Matcher, Error> {
        let list: Vec<&String> = match self {
            Patterns::One(p) => vec![p],
            Patterns::Many(ps) => ps.iter().collect(),
        };
        list.into_iter()
            .map(|p| Glob::new(p))
            .collect::<Result<_, _>>()
            .map(Matcher)
    }
}

impl Config {
    /// The `output:` key: where the output tree goes, relative to the config's folder.
    pub fn output(&self) -> Option<&str> {
        self.output.as_deref()
    }

    pub fn from_yaml(text: &str) -> Result<Config, Error> {
        serde_yaml::from_str(text).map_err(|e| Error::Config(e.to_string()))
    }
}

/// Source of last-commit times for `{mtime}`.
pub trait Mtimes {
    /// Unix time of the last commit touching `source`.
    fn mtime(&self, source: &str) -> Result<i64, String>;
}

pub struct NoMtimes;
impl Mtimes for NoMtimes {
    fn mtime(&self, source: &str) -> Result<i64, String> {
        Err(format!("no commit time available for {source}"))
    }
}

/// One planned run of a transform. Path placeholders are already resolved;
/// execution-time ones (`{tmp}`, `{outdir}`, ...) are left for Build.
#[derive(Debug, Clone, PartialEq)]
pub struct Invocation {
    pub transform: String,
    pub input: String,
    pub output: String,
    pub run: Vec<String>,
    /// Environment variables for the command, sorted by name.
    pub env: Vec<(String, String)>,
    /// May run concurrently with neighbouring parallel invocations.
    pub parallel: bool,
    /// For `input: dir` transforms: the working-set files that make up the input folder.
    pub members: Vec<Member>,
    /// Tools the transform declared with `requires`.
    pub requires: Vec<String>,
}

/// One file of an `input: dir` folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    /// Where to read it from: a source-tree path, or an earlier transform's output.
    pub from: String,
    /// Its path inside the folder.
    pub rel: String,
}

/// A read-only view of one planned entry.
pub struct PlannedEntry<'a> {
    pub source: &'a str,
    pub input: &'a str,
    pub dest: &'a str,
}

/// What one rule did to one entry.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Added { dest: String },
    Removed { dest: String },
    Transformed { from: String, to: String },
}

/// One rule's effect on a path, for `check --explain` and `--dry-run`.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// 1-based position in the rule list.
    pub rule: usize,
    pub rule_text: String,
    pub effect: Effect,
}

#[derive(Debug)]
struct Entry {
    /// Stable identity across transforms; indexes `Plan::sources`.
    id: usize,
    /// The source-tree file this entry descends from.
    source: String,
    /// What a transform reading this entry takes as input.
    input: String,
    dest: String,
}

#[derive(Debug)]
pub struct Plan {
    entries: Vec<Entry>,
    invocations: Vec<Invocation>,
    /// Source path of each entry id.
    sources: Vec<String>,
    /// Every rule effect, tagged with the entry id it applied to, in rule order.
    log: Vec<(usize, Step)>,
    warnings: Vec<String>,
}

impl Plan {
    /// Tools needed by the transforms this plan invokes, sorted and de-duplicated.
    pub fn required_tools(&self) -> Vec<String> {
        let mut tools: Vec<String> = self
            .invocations
            .iter()
            .flat_map(|i| i.requires.iter().cloned())
            .collect();
        tools.sort();
        tools.dedup();
        tools
    }

    /// Problems that do not stop a build, such as rules that matched nothing.
    pub fn warnings(&self) -> Vec<String> {
        self.warnings.clone()
    }

    pub fn destinations(&self) -> Vec<&str> {
        self.entries.iter().map(|e| e.dest.as_str()).collect()
    }

    /// The source-tree file the entry at `dest` descends from.
    pub fn source_of(&self, dest: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|e| e.dest == dest)
            .map(|e| e.source.as_str())
    }

    pub fn entries(&self) -> impl Iterator<Item = PlannedEntry<'_>> {
        self.entries.iter().map(|e| PlannedEntry {
            source: &e.source,
            input: &e.input,
            dest: &e.dest,
        })
    }

    pub fn invocations(&self) -> &[Invocation] {
        &self.invocations
    }

    /// Every rule that touched `path`, whether it names the entry's source or
    /// any destination it had, in rule order. Removed entries are included.
    pub fn explain(&self, path: &str) -> Vec<Step> {
        let touches = |step: &Step| match &step.effect {
            Effect::Added { dest } | Effect::Removed { dest } => dest == path,
            Effect::Transformed { from, to } => from == path || to == path,
        };
        let ids: Vec<usize> = (0..self.sources.len())
            .filter(|&id| {
                self.sources[id] == path
                    || self.log.iter().any(|(i, step)| *i == id && touches(step))
            })
            .collect();
        self.log
            .iter()
            .filter(|(id, _)| ids.contains(id))
            .map(|(_, step)| step.clone())
            .collect()
    }
}

impl Patterns {
    fn list(&self) -> Vec<String> {
        match self {
            Patterns::One(p) => vec![p.clone()],
            Patterns::Many(ps) => ps.clone(),
        }
    }

    fn text(&self) -> String {
        match self {
            Patterns::One(p) => p.clone(),
            Patterns::Many(ps) => ps.join(", "),
        }
    }
}

impl Rule {
    fn describe(&self) -> String {
        match self {
            Rule::Include { include, to, .. } => match to {
                Some(to) => format!("include {} to {to}", include.text()),
                None => format!("include {}", include.text()),
            },
            Rule::Exclude { exclude } => format!("exclude {}", exclude.text()),
            Rule::Apply { to, transforms } => {
                let named = transforms
                    .iter()
                    .map(|(name, p)| format!("{name} {}", p.text()))
                    .collect::<Vec<_>>()
                    .join(", ");
                match to {
                    Some(to) => format!("{named}, to {to}"),
                    None => named,
                }
            }
        }
    }
}

fn expand(template: &str, input: &str, caps: Option<&Captures>) -> String {
    let path = Path::new(input);
    let dir = path.parent().and_then(|p| p.to_str()).unwrap_or("");
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let mut template = template.to_string();
    if let Some(caps) = caps {
        template = template.replace("{rest}", &caps.rest);
        for (n, g) in caps.groups.iter().enumerate() {
            template = template.replace(&format!("{{{}}}", n + 1), g);
        }
    }
    let s = template
        .replace("{dir}", dir)
        .replace("{stem}", stem)
        .replace("{name}", name);
    // a top-level file has an empty {dir}: "{dir}/x" must not become "/x"
    s.strip_prefix('/')
        .filter(|_| dir.is_empty())
        .unwrap_or(&s)
        .to_string()
}

pub fn plan(config: &Config, listing: &[&str], mtimes: &dyn Mtimes) -> Result<Plan, Vec<Error>> {
    let mut errors: Vec<Error> = Vec::new();
    // record a rule-level error and move on to the next rule (or entry)
    macro_rules! tri {
        ($e:expr) => {
            match $e {
                Ok(v) => v,
                Err(e) => {
                    errors.push(e);
                    continue;
                }
            }
        };
    }
    let mut entries: Vec<Entry> = Vec::new();
    let mut invocations: Vec<Invocation> = Vec::new();
    let mut sources: Vec<String> = Vec::new();
    let mut log: Vec<(usize, Step)> = Vec::new();
    for (index, rule) in config.rules.iter().enumerate() {
        let mut record = |id: usize, effect: Effect| {
            log.push((
                id,
                Step {
                    rule: index + 1,
                    rule_text: rule.describe(),
                    effect,
                },
            ));
        };
        match rule {
            Rule::Include {
                include,
                to,
                overwrite,
            } => {
                let matcher = tri!(include.compile());
                for path in listing {
                    if let Some(caps) = matcher.captures(path) {
                        let dest = match to {
                            Some(to) => expand(to, path, Some(&caps)),
                            None => path.to_string(),
                        };
                        if entries.iter().any(|e| e.source == *path && e.dest == dest) {
                            continue;
                        }
                        if *overwrite {
                            entries.retain(|e| {
                                let replaced = e.dest == dest;
                                if replaced {
                                    record(
                                        e.id,
                                        Effect::Removed {
                                            dest: e.dest.clone(),
                                        },
                                    );
                                }
                                !replaced
                            });
                        }
                        let id = sources.len();
                        sources.push(path.to_string());
                        record(id, Effect::Added { dest: dest.clone() });
                        entries.push(Entry {
                            id,
                            source: path.to_string(),
                            input: path.to_string(),
                            dest,
                        });
                    }
                }
            }
            Rule::Exclude { exclude } => {
                let matcher = tri!(exclude.compile());
                entries.retain(|e| {
                    let hit = matcher.is_match(&e.dest);
                    if hit {
                        record(
                            e.id,
                            Effect::Removed {
                                dest: e.dest.clone(),
                            },
                        );
                    }
                    !hit
                });
            }
            Rule::Apply { to, transforms } => {
                if transforms.len() != 1 {
                    tri!(Err(Error::Config(format!(
                        "rule {} must name exactly one transform, found {}",
                        index + 1,
                        transforms.len()
                    ))));
                }
                let (name, patterns) = transforms.iter().next().expect("length checked");
                let out_template = to.as_ref();
                let transform = tri!(config
                    .transforms
                    .get(name)
                    .ok_or_else(|| Error::Config(format!("unknown transform `{name}`"))));
                let matcher = tri!(patterns.compile());
                if transform.input.as_deref() == Some("dir") {
                    // each folder named by the patterns becomes one invocation
                    let folders: Vec<&str> = match patterns {
                        Patterns::One(p) => vec![p.as_str()],
                        Patterns::Many(ps) => ps.iter().map(String::as_str).collect(),
                    };
                    for folder in folders {
                        let prefix = format!("{folder}/");
                        let Some(first) = entries.iter().position(|e| e.dest.starts_with(&prefix))
                        else {
                            continue;
                        };
                        let source = entries[first].source.clone();
                        let id = entries[first].id;
                        let output = expand(out_template.unwrap_or(&transform.out), folder, None);
                        for e in entries.iter().filter(|e| e.dest.starts_with(&prefix)) {
                            record(
                                e.id,
                                Effect::Transformed {
                                    from: e.dest.clone(),
                                    to: output.clone(),
                                },
                            );
                        }
                        invocations.push(Invocation {
                            transform: name.clone(),
                            input: folder.to_string(),
                            run: transform
                                .run
                                .list()
                                .iter()
                                .map(|c| expand(c, folder, None))
                                .collect(),
                            env: transform.env.clone().into_iter().collect(),
                            parallel: transform.parallel,
                            members: Vec::new(),
                            requires: transform.requires_list(),
                            output: output.clone(),
                        });
                        let members = entries
                            .iter()
                            .filter(|e| e.dest.starts_with(&prefix))
                            .map(|e| Member {
                                from: e.input.clone(),
                                rel: e.dest[prefix.len()..].to_string(),
                            })
                            .collect();
                        invocations.last_mut().expect("just pushed").members = members;
                        entries.retain(|e| !e.dest.starts_with(&prefix));
                        entries.insert(
                            first.min(entries.len()),
                            Entry {
                                id,
                                source,
                                input: output.clone(),
                                dest: output,
                            },
                        );
                    }
                    continue;
                }
                for entry in entries.iter_mut() {
                    let Some(caps) = matcher.captures(&entry.dest) else {
                        continue;
                    };
                    let output = expand(
                        out_template.unwrap_or(&transform.out),
                        &entry.dest,
                        Some(&caps),
                    );
                    let mut run = transform.run.list();
                    if run.iter().any(|c| c.contains("{mtime}")) {
                        let t = tri!(mtimes
                            .mtime(&entry.source)
                            .map_err(|e| Error::Config(format!("{{mtime}}: {e}"))));
                        for c in &mut run {
                            *c = c.replace("{mtime}", &t.to_string());
                        }
                    }
                    invocations.push(Invocation {
                        transform: name.clone(),
                        input: entry.input.clone(),
                        run: run
                            .iter()
                            .map(|c| expand(c, &entry.input, Some(&caps)))
                            .collect(),
                        env: transform.env.clone().into_iter().collect(),
                        parallel: transform.parallel,
                        members: Vec::new(),
                        requires: transform.requires_list(),
                        output: output.clone(),
                    });
                    record(
                        entry.id,
                        Effect::Transformed {
                            from: entry.dest.clone(),
                            to: output.clone(),
                        },
                    );
                    entry.input = output.clone();
                    entry.dest = output;
                }
            }
        }
    }
    let mut seen: HashMap<&str, &Entry> = HashMap::new();
    for entry in &entries {
        if let Some(first) = seen.insert(entry.dest.as_str(), entry) {
            errors.push(Error::Collision {
                dest: entry.dest.clone(),
                sources: vec![first.source.clone(), entry.source.clone()],
            });
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let warnings = config
        .rules
        .iter()
        .enumerate()
        .filter(|(i, _)| !log.iter().any(|(_, step)| step.rule == i + 1))
        .map(|(i, rule)| format!("rule {} ({}) matched nothing", i + 1, rule.describe()))
        .collect();
    Ok(Plan {
        entries,
        invocations,
        sources,
        log,
        warnings,
    })
}
