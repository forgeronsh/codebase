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

The result has the shape of `codebase lint` (`codebase.diagnostics/v1`, in the terminal or with `--json`), and so do the exit codes: `0` when no file would change, `1` when at least one would, `2` when Codebase could not give the full result (rustfmt cannot be found, did not end normally, skipped a file it could not parse, or printed what cannot be read in full), with nothing on stdout when there is no result at all. A format finding is one file, however many places in it would change: its rule is `format`, its severity is `error` (a file that is not formatted fails the check), and its location is the file and the line of its first change, with no column. rustfmt gives no machine output, so Codebase reads the diff it prints.

`codebase format --fix` has the provider rewrite the files routed to it, then runs the check again and reports what is still not formatted: the result and the exit codes are those of `--check`, taken after the fix, so `0` says the repository is now formatted. Files that were already formatted are not rewritten. One of `--check` and `--fix` is required, never both. A fix only changes layout, so it needs no safety level. It writes only files of the selection routed to the adapter, and refuses to run, with exit code `2`, before any provider starts and with nothing written, when it cannot promise that:

- an adapter that does not declare the capability `fix` (and `check`, for the run that follows) for `format`;
- an adapter whose scope is `workspace`, which gets no file list and would rewrite files the selection leaves out;
- a file-scoped adapter whose `fix` does not end with `--`: Codebase puts the routed files after the `fix` arguments, and the `--` keeps a file named like an option from being read as one;
- a provider that would also change a file outside the selection. rustfmt follows the `mod` declarations of the files it is given, so a selected `src/lib.rs` that declares a module git ignores would have rustfmt rewrite that module. Codebase runs the check on the routed files first, and if a file outside them would change, it stops and names the file.

A fix that does not end with exit code 0 is recorded in the result as a failed provider (exit code `2`), and the other adapters still run.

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

[intentions.lint]
output = "cargo-json"
capabilities = ["check", "position", "rule"]
check = ["clippy", "--workspace", "--all-targets", "--message-format=json", "--", "-D", "warnings"]
languages = ["rust"]
```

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
- [Hooks](docs/hooks.md): the executables that run before and after `lint`.
- [Routing](docs/routing.md): a provider per file type.
- [Projects and providers](docs/projects.md): project discovery, the selection, and several providers in one lint.

## Contributing

Contributions go through pull requests to `main`. Read the [contributing guide](CONTRIBUTING.md) and the [code of conduct](CODE_OF_CONDUCT.md) first.

## Security

Found a vulnerability? Do not open a public issue: report it privately as the [security policy](SECURITY.md) explains.

## License

Apache-2.0. See [LICENSE](LICENSE).
