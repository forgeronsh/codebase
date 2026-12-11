<p align="center">
  <img src="assets/banner.svg" alt="codebase" width="100%" />
</p>

<p align="center">
  <strong>Run the tasks of any repository with one command</strong><br />
  <sub>For repositories worked by people and AI agents in parallel: one command line, any tool behind it, results an agent can read.</sub>
</p>

<p align="center">
  <a href="https://github.com/forgeronsh/codebase/actions/workflows/ci.yml"><img src="https://github.com/forgeronsh/codebase/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://github.com/forgeronsh/codebase/releases"><img src="https://img.shields.io/github/v/release/forgeronsh/codebase?style=flat-square&labelColor=0a0a0a&color=2e2e2e&label=version" alt="Version" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/forgeronsh/codebase?style=flat-square&labelColor=0a0a0a&color=2e2e2e" alt="License" /></a>
  <a href="https://scorecard.dev/viewer/?uri=github.com/forgeronsh/codebase"><img src="https://img.shields.io/ossf-scorecard/github.com/forgeronsh/codebase?style=flat-square&labelColor=0a0a0a&color=2e2e2e&label=openssf+scorecard" alt="OpenSSF Scorecard" /></a>
</p>

<p align="center">
  <a href="CONTRIBUTING.md">Contributing</a> ·
  <a href="SECURITY.md">Security</a>
</p>

## About

Codebase is the one command a repository's work goes through: `codebase install`, `codebase lint`, `codebase format`, `codebase secrets`, `codebase workflow`, `codebase release`. It runs no tool itself. Each intention goes to an interchangeable provider (Prettier or Biome, proto or mise, Copier, turbo or moon, Renovate…) through an adapter that declares what it can and cannot do, and every result comes back in one shape, for a person in the terminal and as JSON for an agent. Hooks are plain executables that intercept inputs and results; the generic files live in `.codebase/`. The forge is treated as infrastructure, so that a repository can move off GitHub. Codebase is built for teams of agents working in parallel, where the time spent preparing worktrees, installing tools and redoing the same checks in several places is the cost to remove. It is an engine, not a set of tools: its own tools may come later as providers, and become defaults once validated.

Status: design. The product, the architecture and the plan are in Linear, team `CB`: this repository holds only code.

## Getting started

```bash
./scripts/setup   # the tools of .prototools (proto) and the git hooks (pre-commit)
./scripts/check   # what the CI checks
```

Prerequisites, conventions and the full check are in [CONTRIBUTING.md](CONTRIBUTING.md).

## Check and fix the format

`codebase format --check` routes the repository's files to the adapter that `.codebase/` names for `format` (by file type, as for [lint](docs/routing.md)), runs it, and reports each file the provider would change, without changing any. The first adapter is rustfmt for Rust files, which reads the edition and the style from the repository's `rustfmt.toml`. Given files, rustfmt does not read the edition of `Cargo.toml` as `cargo fmt` does: without `edition` in `rustfmt.toml` (or `--edition` among the adapter's arguments) it formats at edition 2015, and its verdict can differ from `cargo fmt --check`:

```toml
# .codebase/config.toml
[intentions.format.default]
rust = "rustfmt"

# .codebase/adapters/rustfmt.toml
name = "rustfmt"
provider = "rustfmt"
executable = "rustfmt"

[intentions.format]
output = "rustfmt-diff"
capabilities = ["check", "fix", "files", "position"]
scope = "files"
check = ["--check", "-v", "--color", "never", "--", "{files}"]
fix = ["--"]
languages = ["rust"]
```

The result has the shape of `codebase lint` (`codebase.diagnostics/v1`, in the terminal or with `--json`), and so do the exit codes: `0` when no file would change, `1` when at least one would, `2` when Codebase could not give the full result (rustfmt cannot be found, did not end normally, skipped a file it could not parse, or printed what cannot be read in full), with nothing on stdout when there is no result at all. A file that asks rustfmt to skip it (`#![rustfmt::skip]`) is not one of those: rustfmt would change nothing in it, so it is not reported, and the other files' results stand. A format finding is one file, however many places in it would change: its rule is `format`, its severity is `error` (a file that is not formatted fails the check), and its location is the file and the line of its first change, with no column. rustfmt gives no machine output, so Codebase reads the diff it prints.

`codebase format --fix` has the provider rewrite the files routed to it, then runs the check again and reports what is still not formatted: the result and the exit codes are those of `--check`, taken after the fix, so `0` says the repository is now formatted. Files that were already formatted are not rewritten. One of `--check` and `--fix` is required, never both. A fix only changes layout, so it needs no safety level. It writes only files of the selection routed to the adapter, and refuses to run, with exit code `2`, before any provider starts and with nothing written, when it cannot promise that:

- an adapter that does not declare the capability `fix` (and `check`, for the run that follows) for `format`;
- an adapter whose scope is `workspace`, which gets no file list and would rewrite files the selection leaves out;
- a file-scoped adapter whose `fix` does not end with `--`: Codebase puts the routed files after the `fix` arguments, and the `--` keeps a file named like an option from being read as one;
- a provider that would also change a file outside the selection. rustfmt follows the `mod` declarations of the files it is given, so a selected `src/lib.rs` that declares a module git ignores would have rustfmt rewrite that module. Codebase runs the check on the routed files first, and if a file outside them would change, it stops and names the file. This rests on the provider's `check` seeing the same files as its `fix` writes (rustfmt's two modes share the module walk): a formatter adapter must have that property.

When that first check gives no result (rustfmt cannot parse a selected file, or a file declares a module by a path with `..` or outside the root), the adapter is not fixed at all: its valid unformatted files stay as they are and the run exits `2`, with the failure reported by the check that follows.

A fix that does not end with exit code 0 is recorded in the result as a failed provider (exit code `2`), and the other adapters still run.

### Only the staged files

`codebase format --staged --check` and `codebase format --staged --fix` run on the files staged in git's index, among those git does not ignore, and on nothing else: a hook that formats what is about to be committed does not touch the rest of the repository. With nothing staged the run exits `0` and starts no provider. Like `--fix`, it refuses with exit code `2`, before anything is set aside, an adapter whose scope is `workspace`: it would read what is not staged too. A staged symbolic link or submodule is not a file to run on and is left out, whatever the working tree holds at that path.

A file can be staged and also have changes that are not. The run is then about what the commit will hold, as with pre-commit and lint-staged: Codebase sets the unstaged part aside (it copies the working-tree file into `codebase-staged/worktree/` in git's directory and has git write the staged content over it), runs on the staged content, and puts the unstaged part back:

- a file the run left alone gets its working-tree copy back, byte for byte;
- a file `--fix` changed is staged again with the fix, and the unstaged part is put back on top of it, merged with `git merge-file`;
- when the fix touched lines that the unstaged part changed too, or the lines next to them (a staged file that lacks its final newline, which the fix adds, and an unstaged line appended after it, is the usual case), the two cannot be put together: that file is rolled back to your working-tree copy, nothing is staged for it, the run exits `2` and names it. The fix of the other files stands.

Nothing should write to the working tree during a `--staged` run: while a file is set aside, the working tree holds its staged content, and your editor saving it would be overwritten by the restore. Codebase notices it for a `--check` run (the file no longer holds the staged content): it does not put your unstaged part over the other writer's change, exits `2`, names the file and keeps your copy in the `codebase-staged` folder. For `--fix` it cannot tell a write of yours from the fix.

In a git hook, a staged run reads and writes the index git gave the hook (`GIT_INDEX_FILE`): with `git commit -a` or `git commit -- <path>` that is the temporary index that holds what the commit will contain, so the commit holds the fix. With `git commit -- <path>`, git then puts back in the repository's own index what it had staged before the hook, so a fix of the committed path stays in the commit and the working tree, and shows as a change still to stage.

A run never stages a change you did not stage: it stages only the fix of a file that was staged, and stages nothing when a fix does not end normally. A failure, a refusal, or an interrupt (Ctrl-C, or the system asking Codebase to end) after the set-aside puts the unstaged part back and stages nothing. If something cannot be put back, or the process is killed without being able to, the folder `codebase-staged` stays, holding your copies at the paths they have in the repository (`cp -R worktree/. .` from the root puts them back; a copy is removed once its file is put back, so that the command never undoes a file already restored or merged), and the next `--staged` run refuses, naming it, until you remove it. The same folder keeps two runs from being at the staged files together. git writes and stages the files, so the repository's `.gitattributes` conversions and filters apply, as for a `git add` of yours. As for `--fix` alone, a staged file that declares a module the selection leaves out (an unstaged `mod`) makes rustfmt reach that module: if it would change, the fix refuses and names it.

### Only the files changed since a base

`codebase format --changed` (with `--check` or `--fix`) keeps, among the files git does not ignore, those that changed since a base, and nothing else is checked or fixed. By default the base is the merge base of `HEAD` and the default branch, so a change counts whether it is committed, staged or neither, and a new file git does not ignore counts too; what the default branch gained since the branch left it does not. The default branch is the one `origin/HEAD` points at, else `main` or `master` (local, then on `origin`). `--base REF` names another branch, tag or commit in its place, and the changes are again those since its merge base with `HEAD`: `--base HEAD` keeps only what is not committed yet.

A file the change deleted is not given to the provider, and a run where nothing else changed checks no file and exits `0`. With no default branch git can name, or with a base git does not know, the run gives no result, with exit code `2` and the name of the base; `--base` without `--changed`, or without a value, is refused the same way. The option is the format scope of CB-81: `codebase lint` does not take it.

## Lint Rust with clippy

`codebase lint` runs clippy through cargo, once for the whole workspace, and reads cargo's JSON (`output = "cargo-json"`). The adapter passes clippy's own flags, and Codebase does not rewrite them. With `-D warnings`, every finding is an error and fails the lint (exit code `1`), as `cargo clippy -- -D warnings` fails:

```toml
# .codebase/config.toml
[intentions.lint.default]
rust = "clippy"

# .codebase/adapters/clippy.toml
name = "clippy"
provider = "clippy"
executable = "cargo"
version = ["clippy", "--version"]

[intentions.lint]
output = "cargo-json"
capabilities = ["check", "position", "rule"]
check = ["clippy", "--workspace", "--all-targets", "--message-format=json", "--", "-D", "warnings"]
languages = ["rust"]
```

cargo prints a finding again for each target that compiles the same code (a library and its tests, for instance), so the reader keeps one finding for messages that agree on level, code, text and spans. The limit: two identical warnings inside one compilation (two functions that include the same file, two modules loaded from one file by a path attribute) are the same message to the reader, which gives one finding where rustc printed two. cargo's JSON has no field that tells a repeat from a replay, and the finding stays, once, at that place: fixing it fixes both.

### Central rule names

Tools name the same defect differently, so each finding carries its provider's own rule (`rule`) and, when Codebase knows it, the central rule of its equivalence class (`central_rule` in the JSON document, shown after the native id in the terminal: `unused_variables → no-unused-vars`). Several native rules can be one central rule. Whatever later folds rules together (baselines, waivers) keys on the central one.

The central name comes only from the rule map that ships with Codebase, never from the provider, from a hook or from the repository: a repository keeps no copy of it. The map is written for versions of each tool (today clippy 0.1.93 and one rule, `unused_variables`, which is `no-unused-vars`; a rule joins it when it is checked to mean the central rule), and the adapter says how its executable prints the version with `version`, the arguments given to `executable` (`["clippy", "--version"]` for `cargo`). The result says what the map did not give, in `rule_map`, and the finding then has `central_rule: null`:

- `not_covered`: a provider with findings that gets no central names, with its `tool_version` (`null` when it could not be read) and a `reason`: `version_not_covered` (the map was not written for that version), `version_unknown` (no `version` declared, or the command failed or printed no version) or `tool_not_in_map`;
- `unknown_rules`: the native rules the map does not know, for a provider and version it covers.

A `version` command that fails does not fail the lint. `rule_map` and `central_rule` are additions within `codebase.diagnostics/v1`; a reader of a document written before them takes an empty `rule_map` and `central_rule: null` (see [`json.rs`](crates/core/src/diagnostics/json.rs)).

### SARIF

`codebase lint --sarif` prints the result as a SARIF 2.1.0 log instead of the terminal view or the JSON document, with the exit codes of `codebase lint`. It holds the same findings as `--json`, one result per finding, one run per provider: the provider's own rule is the `ruleId`, and the central rule, when the rule map gave one, is the `centralRule` property of the result (`"properties": {"centralRule": "no-unused-vars"}`), so that a reader can group the same defect from two tools without losing the native id. A result the map did not cover has no `properties`. The log is read back as findings with no central rule: a provider's own SARIF never claims one.

Each run says whether its provider ran to the end, in `invocations[0].executionSuccessful`. A provider that gave no result (`failed` in the JSON document, exit code `2`) is a run with no results and `executionSuccessful: false`, and a tool notification that names its command and what went wrong; a log with no failed run and no result is a log with no run. `--sarif` and `--json` are two formats of one result: asked together they are refused with exit code `2` and a usage message on stderr, and nothing on stdout.

### Fix

`codebase lint --fix` runs each routed tool's own fix command, then lints again and reports what remains, so that the exit code says what is still wrong (`0` when nothing is, `1` when findings remain, `2` when a provider gave no result). Codebase applies no edit itself and keeps each tool's own line between safe and unsafe: the adapter's `fix` arguments are the tool's safe level (clippy's `--fix` applies the suggestions it marks machine-applicable and nothing else). A tool that has an unsafe level of its own names the arguments that add it in `unsafe-fix`, and `codebase lint --fix --unsafe-fixes` runs `fix` with them added (before the final `--` of a file-scoped tool); without `--unsafe-fixes` they are never passed, so no fix the tool classes unsafe is applied. `--unsafe-fixes` without `--fix` is refused, and so is `--fix --unsafe-fixes` for an adapter with no `unsafe-fix` (clippy has none), before anything is written.

```toml
# .codebase/adapters/clippy.toml
[intentions.lint]
capabilities = ["check", "fix", "position", "rule"]
fix = ["clippy", "--fix", "--workspace", "--all-targets", "--allow-dirty", "--allow-staged", "--allow-no-vcs"]
# unsafe-fix = ["--fix-dangerously"]   # for a tool that has an unsafe level of its own
```

A file-scoped tool (`scope = "files"`) gets only the files of the selection, and a fix that would also change a file outside it is refused before anything is written. A workspace tool (clippy) gets no file list, so its fix cannot be limited beforehand, and what it touches outside the selection is undone afterwards. Before the first pass Codebase keeps the bytes of every file of the adapter's languages that is not in the selection, whether git lists it or not (a generated file git ignores is still somebody's), and of every file git lists that a `before` hook left out; links are kept by their target and never followed. After each pass, a kept file the tool changed is put back, a link it replaced is made again, and a file that was not there before the pass is removed as the tool's own creation, when it is of a type of which Codebase kept a file (so a run whose files of that type are all in the selection removes none). A file that was there before is never removed, and the files of the selection never are. The `target` folder at the root is not watched: that is where the build writes its generated sources. The run then ends with exit code `2`, naming every such path; the files of the selection may have been fixed, and `codebase lint` shows what remains. Files of other types than the adapter's languages are not watched (a tool's build output, for one).

One pass may not be enough (a tool's first pass can uncover what a second removes), so the fix is repeated while a pass changes a file of the selection, at most five times. The run says how many passes it made, the last one being the one that changed nothing: `fix: 2 passes` in the terminal and `fix_passes` in the JSON document (`0` when no fix ran; an addition within `codebase.diagnostics/v1`, see [`json.rs`](crates/core/src/diagnostics/json.rs)). `codebase format --fix` makes one pass.

Without `-- -D warnings`, clippy's findings stay warnings: they are reported, and the lint exits with `0`. Either way, each finding has its file, line, column and clippy's rule (`clippy::bool_comparison`, or `unused_variables` for a lint of rustc), once, although cargo prints it again for each target and from its cache. A suggestion clippy prints comes as the finding's fix, safe when clippy marks it `MachineApplicable`, unsafe otherwise; `codebase lint` does not apply it. A build error cargo reports (a type error, a syntax error) is never read as a result: the adapter gives none, and the lint exits with `2`. With `-D warnings`, though, cargo starts no other crate once one fails on its denied lints: the crates not compiled by then (those that depend on it always, others depending on cargo's job order) are missing from its output, with their errors (a type error, a build script that fails). The lint exits with `1` on the denied lints and says nothing of those crates until the lints are fixed (question CB-210). The rules are in [Output dialects](docs/projects.md#output-dialects).

## Leave files out of an intention

By default every file git lists (tracked, or not tracked and not ignored) goes to the intentions. A repository that tracks files on purpose that an intention would refuse, such as a deliberately unformatted test fixture or vendored code, leaves them out in `.codebase/ignore.toml`, one section per intention:

```toml
# .codebase/ignore.toml
[all]                                   # every intention
paths = ["vendor/"]

[format]
paths = ["tests/fixtures/**/unformatted.rs"]

[lint]
paths = []
```

- The sections are `all`, `format` and `lint`. Another section, another field, or `paths` that is not a list of strings is refused, with the line, so that a typo does not leave files in. The file is optional: without it, nothing changes.
- `paths` are patterns as in a `.gitignore` at the root of the repository: a folder ends with `/`, `!` brings a path back, a later pattern wins. As in git, a path cannot come back when a folder that holds it is left out. An empty line, or a line that starts with `#`, is not a pattern. The repository's own `.gitignore` is not read here: git ignores those files already.
- An intention leaves out the patterns of `[all]` and of its own section. What `[format]` leaves out, `lint` still checks, and the reverse.
- A file left out is not an error and not silent: it is listed in `skipped` with the reason `ignored` (`skipped, ignored: 2 files` in the terminal), and, when the files are routed to tools, `files_checked` does not count it.
- A tool that runs on the whole workspace with no file list still runs on all of it; the findings it gives in a file left out are dropped from the result, and `files_checked` is what the tool reports.

## Documentation

- [Exit codes and limits of a run](docs/exit-codes-and-limits.md): what `codebase lint` returns, and the timeout and output limits of a provider or a hook.
- [commit-msg](docs/commit-msg.md): commitlint's verdict on a commit message, and its exit codes.
- [Hooks](docs/hooks.md): the executables that run before and after `lint`.
- [Git hooks](docs/githooks.md): `codebase githooks install` chains the hook already there instead of replacing it.
- [Routing](docs/routing.md): a provider per file type.
- [Projects and providers](docs/projects.md): project discovery, the selection, and several providers in one lint.
- [Secrets](docs/secrets.md): `codebase secrets` scans the staged files, a range of commits or the whole history for secrets without ever printing one.

## Contributing

Contributions go through pull requests to `main`. Read the [contributing guide](CONTRIBUTING.md) and the [code of conduct](CODE_OF_CONDUCT.md) first.

`./scripts/lint` checks this repository with Codebase itself: `.codebase/` routes `format` to rustfmt on the files Codebase gives it and `lint` to clippy on the whole workspace with `-D warnings`, so a warning still fails and every target is still linted. `.codebase/ignore.toml` leaves the test fixtures out, since some are deliberately unformatted or faulty. In CI the findings are printed by Codebase rather than as GitHub annotations.

## Security

Found a vulnerability? Do not open a public issue: report it privately as the [security policy](SECURITY.md) explains.

## License

Apache-2.0. See [LICENSE](LICENSE).
