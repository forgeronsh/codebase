# codebase: instructions for agents

Run the tasks of any repository with one command

Run `./scripts/check` before every commit: the CI runs the same script, and the git hooks
(`pre-commit install`) run it before a push.

- Everything is in English: code, comments, documentation.
- Commit messages and pull request titles are Conventional Commits: they tell what a release holds and which number it takes.
- Never commit a secret. Pin exact versions and commit the lockfile.
- No GPL, AGPL or LGPL dependency: the dependency review of a pull request refuses them.
- `CLAUDE.md` is one line, `@AGENTS.md`: edit this file, not that one.

## Where things are

- `crates/` the Cargo workspace (see Rust below).
- `docs/`, once there is something to put in it: user documentation only, what ships with the product, so that the README stays short. Every record of the work (research, decisions, plans, product, architecture) is a Linear document of team `CB`, never a file here.
- `.prototools` the pinned versions of the tools (proto); `scripts/setup` installs them and the git hooks.
- `scripts/lint`, `scripts/test`, `scripts/build` the steps of the CI; `scripts/check` runs them all; `scripts/banner.py` redraws `assets/banner.svg` and `assets/banner.png`.
- `.copier-answers.yml` the answers this repository was made from (`forgeronsh/template`, Copier). `copier update` brings the template's later versions; never edit the file by hand (skill `template`).

## Rust

- A Cargo workspace: one crate per folder of `crates/`, the toolchain pinned in `rust-toolchain.toml` (rustup reads it), dependencies pinned exactly (`=1.2.3`) in `[workspace.dependencies]`.
- No `unsafe`, `unwrap`, `expect`, `panic` or indexing in library code: the workspace lints say so (tests are allowed them in `clippy.toml`). `#[expect(lint, reason = "...")]`, never `#[allow]`.
- Four layers, dependencies going one way: `crates/core` (the domain, no I/O, depends on no other crate of the workspace), then `crates/runtime` (the I/O every intention shares: runner, repository, batches, hooks), then one crate per intention (`crates/lint`, `crates/format`, and each intention when it is first built), then `crates/cli` (the binary: arguments, dispatch, printing and exit codes, no intention logic).
- An intention never depends on another intention: what two share moves down to `crates/runtime`, or to `crates/core` when it does no I/O. One crate depends on another through `[workspace.dependencies]` (`path`).
- Libraries use thiserror, binaries anyhow.
- `cargo fmt` what you touched; `scripts/lint` runs `cargo fmt --check` and `cargo clippy -- -D warnings`, and `cargo deny check` (advisories, licences, sources) when cargo-deny is installed.

## Work method: Nanofactory

The work of this repository lives in Linear with the Nanofactory method, from the Claude Code plugin `nanofactory@nanofactory` (`forgeronsh/nanofactory`).

- Linear: workspace `forgeronsh`, team `CB`.
- Git holds only code: every record of the work (research, reports, decisions, plans, product, architecture) is a Linear document or issue of the team, never a file in this repository.
- Use the plugin's skills: `nf-run` to work a ticket, `nf-next`, `nf-plan`, `nf-decide`, `nf-bench`, `nf-review`, `nf-orchestrate`, `nf-audit`, `nf-setup`. Without the plugin, read `plugin/reference/METHOD.md` of `forgeronsh/nanofactory` before any work.
