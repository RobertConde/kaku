//! The kaku command line: argument parsing, the process Runner and the
//! source-tree lister. Everything else lives in kaku-core.

use clap::{Parser, Subcommand};
use kaku_core::{build, plan, CommandOutput, CommandSpec, Config, Effect, Mtimes, Runner};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Runs each script with `sh -e -c`, so the first failing command stops the transform.
struct ProcessRunner;

impl Runner for ProcessRunner {
    fn run(&self, spec: &CommandSpec) -> Result<CommandOutput, String> {
        let output = std::process::Command::new("sh")
            .args(["-e", "-c"])
            .arg(&spec.script)
            .envs(spec.env.iter().map(|(k, v)| (k, v)))
            .current_dir(&spec.cwd)
            .output()
            .map_err(|e| format!("cannot start sh: {e}"))?;
        Ok(CommandOutput {
            code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

/// `{mtime}` from git: the time of the last commit touching a file.
/// Errors, instead of falling back to file mtime, outside git or for uncommitted files.
struct GitMtimes {
    root: PathBuf,
}

impl Mtimes for GitMtimes {
    fn mtime(&self, source: &str) -> Result<i64, String> {
        let output = std::process::Command::new("git")
            .args(["log", "-1", "--format=%ct", "--", source])
            .current_dir(&self.root)
            .output()
            .map_err(|e| format!("cannot run git: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "not a git repository, so there is no commit time for {source}"
            ));
        }
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse()
            .map_err(|_| format!("{source} has no commit yet"))
    }
}

/// Is `tool` an executable on PATH (or an explicit path)?
fn tool_exists(tool: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let is_exe = |p: &Path| {
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if tool.contains('/') {
        return is_exe(Path::new(tool));
    }
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| is_exe(&dir.join(tool))))
}

/// Every file under `root`, as sorted `/`-separated relative paths, skipping `.git`.
fn list_source(root: &Path) -> std::io::Result<Vec<String>> {
    fn walk(root: &Path, prefix: &str, out: &mut Vec<String>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(root.join(prefix))? {
            let entry = entry?;
            if entry.file_name() == ".git" {
                continue;
            }
            let rel = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if entry.file_type()?.is_dir() {
                walk(root, &format!("{rel}/"), out)?;
            } else {
                out.push(rel);
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(root, "", &mut files)?;
    files.sort();
    Ok(files)
}

#[derive(Parser)]
#[command(
    name = "kaku",
    version,
    about = "Build an output tree from a source tree and one yaml rule file"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the transforms and sync the result into the output tree
    Build {
        /// Rule file; its folder is the source root
        #[arg(long, default_value = "kaku.yaml")]
        config: PathBuf,
        /// Output tree (overrides `output:` in the config)
        #[arg(long)]
        out: Option<PathBuf>,
        /// Print the plan and write nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Validate the config and warn about rules that match nothing
    Check {
        /// Rule file; its folder is the source root
        #[arg(long, default_value = "kaku.yaml")]
        config: PathBuf,
        /// Show every rule that touched this path
        #[arg(long, value_name = "PATH")]
        explain: Option<String>,
    },
}

struct Args {
    command: &'static str,
    config: PathBuf,
    out: Option<PathBuf>,
    dry_run: bool,
    explain: Option<String>,
}

fn parse_args() -> Args {
    let cli = Cli::parse();
    match cli.command {
        Command::Build {
            config,
            out,
            dry_run,
        } => Args {
            command: "build",
            config,
            out,
            dry_run,
            explain: None,
        },
        Command::Check { config, explain } => Args {
            command: "check",
            config,
            out: None,
            dry_run: false,
            explain,
        },
    }
}

fn run(args: Args) -> Result<(), Vec<String>> {
    let text = std::fs::read_to_string(&args.config)
        .map_err(|e| vec![format!("cannot read {}: {e}", args.config.display())])?;
    let config = Config::from_yaml(&text).map_err(|e| vec![e.to_string()])?;
    let source_root = args
        .config
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let listing = list_source(source_root).map_err(|e| vec![e.to_string()])?;
    let listing_refs: Vec<&str> = listing.iter().map(String::as_str).collect();
    let plan = plan(
        &config,
        &listing_refs,
        &GitMtimes {
            root: source_root.to_path_buf(),
        },
    )
    .map_err(|errors| errors.iter().map(|e| e.to_string()).collect::<Vec<_>>())?;
    match args.command {
        "check" if args.explain.is_some() => {
            let path = args.explain.unwrap_or_default();
            let steps = plan.explain(&path);
            if steps.is_empty() {
                println!("no rule touched `{path}`");
            }
            for step in &steps {
                let what = match &step.effect {
                    Effect::Added { dest } => format!("added `{dest}`"),
                    Effect::Removed { dest } => format!("removed `{dest}`"),
                    Effect::Transformed { from, to } => format!("turned `{from}` into `{to}`"),
                };
                println!("rule {} ({}): {what}", step.rule, step.rule_text);
            }
            if let Some(last) = steps.last() {
                println!("decided by rule {}", last.rule);
            }
            Ok(())
        }
        "check" => {
            for warning in plan.warnings() {
                eprintln!("kaku: warning: {warning}");
            }
            for tool in plan.required_tools().iter().filter(|t| !tool_exists(t)) {
                eprintln!("kaku: warning: required tool `{tool}` not found on PATH");
            }
            Ok(())
        }
        "build" if args.dry_run => {
            for entry in plan.entries() {
                let step = plan.explain(entry.dest).pop();
                let by = step.map_or(String::new(), |s| {
                    format!("  [rule {}: {}]", s.rule, s.rule_text)
                });
                println!("{} -> {}{by}", entry.source, entry.dest);
            }
            Ok(())
        }
        "build" => {
            let missing: Vec<String> = plan
                .required_tools()
                .into_iter()
                .filter(|t| !tool_exists(t))
                .map(|t| format!("required tool `{t}` not found on PATH"))
                .collect();
            if !missing.is_empty() {
                return Err(missing);
            }
            let out = match (&args.out, config.output()) {
                (Some(out), _) => out.clone(),
                (None, Some(rel)) => source_root.join(rel),
                (None, None) => return Err(vec!["no output: pass --out or set `output:`".into()]),
            };
            build(&plan, source_root, &ProcessRunner, &out)
                .map(|_| ())
                .map_err(|errors| errors.iter().map(|e| e.to_string()).collect())
        }
        _ => unreachable!("clap only yields build or check"),
    }
}

fn main() -> ExitCode {
    match run(parse_args()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(errors) => {
            for e in errors {
                eprintln!("kaku: {e}");
            }
            ExitCode::FAILURE
        }
    }
}
