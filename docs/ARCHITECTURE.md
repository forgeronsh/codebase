# Architecture

## Overview

The parts of codebase and how they depend on each other.

## Layout

| Path | What it holds |
| --- | --- |
| `crates/core/` | `codebase-core`: the domain, a library free of I/O. The first crate to replace with real code. |
| `crates/cli/` | `codebase-cli`: the command line, binary `codebase`. Reads arguments, calls the core, prints. |
| `Cargo.toml` | The workspace: members, pinned dependencies, lints. |
| `docs/` | The documentation. |
| `research/spikes/` | The spikes of the reframing (December 2026): reports in French, kept as records. |
| `scripts/` | `setup` prepares a clone; `lint`, `test` and `build` are the steps of the CI; `check` runs them all; `banner.py` draws the README banner; `github-settings` sets the repository's protections. |
| `.prototools` | The pinned versions of the tools, installed by proto. |
| `.github/` | CI, security analyses, releases, issue forms and pull request templates. |
| `.pre-commit-config.yaml` | The git hooks, run locally and in CI. |
| `.copier-answers.yml` | The answers this repository was made from; `copier update` reads them. |

## Rules

- `core` does no I/O and depends on no other crate of the workspace: the I/O lives in the crates that use it (`cli`, and the next ones: a server, a store).
- A new crate is a folder of `crates/`, named `codebase-<role>` in its `Cargo.toml`, with a line in the table above.
- Dependencies are declared once, pinned, in `[workspace.dependencies]`; `deny.toml` lists the accepted licences and sources.
