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

## Check the format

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
capabilities = ["check", "files", "position"]
scope = "files"
check = ["--check", "-v", "--color", "never", "--", "{files}"]
languages = ["rust"]
```

The result has the shape of `codebase lint` (`codebase.diagnostics/v1`, in the terminal or with `--json`), and so do the exit codes: `0` when no file would change, `1` when at least one would, `2` when Codebase could not give the full result (rustfmt cannot be found, did not end normally, skipped a file it could not parse, or printed what cannot be read in full), with nothing on stdout when there is no result at all. A format finding is one file, however many places in it would change: its rule is `format`, its severity is `error` (a file that is not formatted fails the check), and its location is the file and the line of its first change, with no column. rustfmt gives no machine output, so Codebase reads the diff it prints; `codebase format` without `--check` does not exist yet.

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
