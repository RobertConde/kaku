# kaku design

Status: Plan, Build, Sync and the `build` / `check` CLI are implemented and tested (`cargo test`). Language: Rust. License: AGPL-3.0.

kaku reads a source tree and writes an output tree, driven by one top-level yaml file. See `GLOSSARY.md` for terms and `kaku.example.yaml` for a full example.

## Rule model

- One ordered rule list applied top to bottom to a **working set** of files.
- `include` and `exclude` are the only rules that introduce or remove files. Transforms create new files from files already in the set, replacing their inputs; they never bring in a file the set lacks.
- Transforms are defined in the yaml: kaku has no built-in knowledge of typst, soffice, zip or any other tool. A transform has a command template (`run`), an output pattern (`out`), and optionally `requires` (tools that must exist, checked up front), `input: dir` (consume the working-set files under a folder) and `env`. `run` may be a single command, a list, or a multi-line block; commands run in order and the first failure stops the transform (a multi-line block runs under `sh -e`). Placeholders are substituted everywhere in the text, so a script must not contain a literal `{1}`, `{stem}` and so on; Perl's `${1}` is the usual trap, write `$1."..."` instead. Anything a transform needs to do around a tool (checking a version, normalizing its output) is written inline in `run`, not built into kaku.
- The working set holds **entries**: a source path, a current destination path, and the rules that touched it. Globs in later rules match the entry's *current destination*, so transform outputs and `to:` mappings can be targeted by later rules. `check --explain` shows source and destination.
- A transform's command must write exactly `{out}`. After each run kaku verifies that `{out}` exists and fails the transform otherwise. A tool that writes elsewhere (soffice's `--outdir`) needs an inline step to move its output to `{out}`.
- Transforms run sequentially in rule order by default. A transform may set `parallel: true`: its invocations may then run concurrently with each other and with other parallel transforms, while sequential transforms act as barriers. Each invocation gets its own fresh `{tmp}`. Errors are reported in plan order regardless of completion order.
- A rule's `to:` overrides the transform's `out` (or maps an `include`'s destination).
- Globs are strict and anchored: `*` stays within a folder, `**` crosses folders.
- Two outputs resolving to the same path is an error naming both sources, unless the rule sets `overwrite: true`.

## Placeholders

`{in}`, `{out}`, `{dir}`, `{stem}`, `{name}`, `{outdir}`, `{tmp}`, `{source_root}`, `{mtime}` (last git-commit time of the input file; kaku errors outside git instead of falling back to file mtime, which differs between checkouts; needs full git history, since a shallow clone stamps every file with the latest commit), `{1}`, `{2}` (text captured by each `*` or `**`, in order), `{rest}` (the part matched by a trailing `**`).

Plan resolves the name-like placeholders (`{dir}`, `{stem}`, `{name}`, `{1}`, `{rest}`, `{mtime}`) and leaves `{in}`, `{out}`, `{outdir}`, `{tmp}` and `{source_root}` for Build, which alone knows the absolute paths: `{out}` is under a staging directory, and each invocation gets a fresh `{tmp}`.

Transforms read their dependencies from the source tree on disk, even if those files are excluded from the output; `{source_root}` is passed as an argument. `input: dir` hands the tool a private folder holding only the working-set files under that folder, with every timestamp set to 1980-01-01T00:00:00Z (the earliest time a zip archive can store).

## Idempotent builds

- No dependency tracking and no build record. kaku reruns every transform each time, and the same input must produce the same bytes. `{mtime}` and `env:` exist so commands can be made reproducible (for example typst's `--creation-timestamp`, or `SOURCE_DATE_EPOCH` for tools that honor it).
- Making a tool's output reproducible is the config author's job, written inline in `run`. kaku does one thing by default: every command runs with `TZ=UTC`, since tools read the local zone (zip stores local time, so the same archive differed between Tokyo and UTC). A transform's own `env: { TZ: ... }` overrides it. Guidance that fell out of testing:
  - A tool that stamps the wall clock (LibreOffice's PDF export ignores `SOURCE_DATE_EPOCH`) needs a normalizing step after it, and that step should fail the build if the fields it expects are missing, so a tool upgrade breaks loudly instead of silently reintroducing churn. `kaku.example.yaml` has a tested one for LibreOffice 26.8: it overwrites, with same-length values derived from `{mtime}`, the Info `CreationDate`, the three XMP dates, the document `/ID` and the trailer's `/DocChecksum`, which keeps the PDF's byte offsets valid. Typst needed only `--creation-timestamp` and `--ignore-system-fonts`.
  - Tools that list a directory (zip) store entries in traversal order, which differs between filesystems: sort the names.
  - A tool that warns and falls back (typst substitutes another font when one is missing) needs a guard that fails on the warning.
  - Pin tool versions, fonts and platform, ideally in one container image, and publish from one place only. Output can embed the CPU architecture and installed fonts.
- Build in a staging directory, then sync into the output tree: write only files whose bytes differ, delete stale files, never touch `.git`. If any transform fails, nothing in the output tree changes; kaku reports every error and exits non-zero.
- kaku never runs git. Publishing the output tree is outside the tool.

## CLI

```
kaku build [--config kaku.yaml] [--out DIR] [--dry-run]
kaku check [--config kaku.yaml] [--explain <path>]
```

`--dry-run` prints the plan (source, rule, destination) and writes nothing. `check` validates the config, warns about patterns that match nothing, and with `--explain` shows every rule that touched a path and which one decided it.

## Modules and seams

A `kaku-core` library plus a thin `kaku` binary (CLI and the git adapter).

- **Plan**: `plan(config, source_listing, mtimes) -> Result<Plan, Vec<Error>>`. Pure. Holds glob matching, rule folding, placeholder expansion, collision detection, `requires` and the "matches nothing" warnings. Because `out` is a pattern, the whole plan, including chained transforms, is known without running anything. Each entry carries its provenance trail. `build --dry-run` renders a Plan, `check` is a Plan without a Build, and `check --explain` reads the trail.
- **Build**: `build(plan, runner, out_dir) -> Result<Report, Vec<Error>>`. Stages, runs transforms (honoring `parallel`), verifies each `{out}`, and is all-or-nothing.
- **Sync**: `sync(staging, out_dir)`. Writes only changed bytes, deletes stale files, never touches `.git`. Tested with tempdirs.
- **Seams** (each has two adapters, so each is real): the *Runner* (process, recording fake) and the *mtime source* (git, in-memory map). No seam for the filesystem or for globs.

## CLI behaviour

- The source root is the folder holding the config file; `output:` is relative to it, and `--out` overrides it. The source tree is every file under the root except `.git`.
- `build --dry-run` prints one line per entry, `source -> destination  [rule N: text]`, and writes nothing.
- `check` prints a warning for each rule that matched nothing. `check --explain <path>` lists every rule that touched the path, removed paths included, and the rule that decided it.
- `build` checks every `requires` of the transforms the plan actually invokes before running anything, and reports all missing tools together.
- `{mtime}` comes from `git log -1` in the source root, and errors for a file with no commit or outside a git repository.

## Open questions



- Cross-machine byte-identity is checked by `scripts/repro-check.sh`, which builds a fixture twice from different directories under different time zones and requires identical trees. `tests/repro` (POSIX tools and zip) is compared across the Linux and macOS CI runners, and they agreed. `tests/repro-real` runs real typst and LibreOffice; those builds are identical on one machine across directories and time zones, but cross-machine identity is only reported, not required, because LibreOffice writes its version and CPU architecture into the PDF. Typst output was identical in every comparison, including between a Linux x86_64 CI runner and a macOS arm64 machine (both typst 0.15.1). The two LibreOffice builds differed (26.2.7 on CI, 26.8.3 locally), as expected. The real-tool CI job runs on Linux only, and the macOS real-tool run was done by hand.
