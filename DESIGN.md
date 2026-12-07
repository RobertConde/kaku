# kaku design

Status: design settled, not yet implemented. Language: Rust. License: AGPL-3.0.

kaku reads a source tree and writes an output tree, driven by one top-level yaml file. See `GLOSSARY.md` for terms and `kaku.example.yaml` for a full example.

## Rule model

- One ordered rule list applied top to bottom to a **working set** of files.
- `include` and `exclude` are the only rules that introduce or remove files. Transforms create new files from files already in the set, replacing their inputs; they never bring in a file the set lacks.
- Transforms are defined in the yaml: kaku has no built-in knowledge of typst, soffice, zip or any other tool. A transform has a command template (`run`), an output pattern (`out`), and optionally `requires` (a tool that must exist, checked up front), `input: dir` (consume the working-set files under a folder) and `env`.
- A rule's `to:` overrides the transform's `out` (or maps an `include`'s destination).
- Globs are strict and anchored: `*` stays within a folder, `**` crosses folders.
- Two outputs resolving to the same path is an error naming both sources, unless the rule sets `overwrite: true`.

## Placeholders

`{in}`, `{out}`, `{dir}`, `{stem}`, `{name}`, `{outdir}`, `{tmp}`, `{source_root}`, `{mtime}` (last git-commit time of the input, or file mtime outside git), `{1}`, `{2}` (text captured by each `*`), `{rest}` (the part matched by a trailing `**`).

Transforms read their dependencies from the source tree on disk, even if those files are excluded from the output; `{source_root}` is passed as an argument. `input: dir` stages only working-set files, with timestamps normalized.

## Idempotent builds

- No dependency tracking and no build record. kaku reruns every transform each time, and the same input must produce the same bytes. `{mtime}` and `env:` exist so commands can be made reproducible (for example typst's `--creation-timestamp`, or `SOURCE_DATE_EPOCH`).
- Build in a staging directory, then sync into the output tree: write only files whose bytes differ, delete stale files, never touch `.git`. If any transform fails, nothing in the output tree changes; kaku reports every error and exits non-zero.
- kaku never runs git. Publishing the output tree is outside the tool.

## CLI

```
kaku build [--config kaku.yaml] [--out DIR] [--dry-run]
kaku check [--config kaku.yaml] [--explain <path>]
```

`--dry-run` prints the plan (source, rule, destination) and writes nothing. `check` validates the config, warns about patterns that match nothing, and with `--explain` shows every rule that touched a path and which one decided it.

## Open questions

- Whether LibreOffice PDF export can be made byte-reproducible (otherwise those outputs churn on every run).
- Whether typst output is byte-identical across machines (fonts, typst version) and what CI must pin.
- Rust crate structure and module seams.
