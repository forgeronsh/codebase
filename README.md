<p align="center">
  <img src="assets/banner.svg" alt="codebase" width="100%" />
</p>

<p align="center">
  <strong>The single entry point to a repository's tasks: Codebase orchestrates interchangeable tools through adapters that declare their capabilities, and gives one result shape whatever the tool.</strong><br />
  <sub>For repositories worked by people and AI agents in parallel: one command line, any tool behind it, results an agent can read.</sub>
</p>

<p align="center">
  <a href="https://github.com/forgeronsh/codebase/actions/workflows/ci.yml"><img src="https://github.com/forgeronsh/codebase/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://github.com/forgeronsh/codebase/releases"><img src="https://img.shields.io/github/v/release/forgeronsh/codebase?style=flat-square&labelColor=0a0a0a&color=2e2e2e&label=version" alt="Version" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/forgeronsh/codebase?style=flat-square&labelColor=0a0a0a&color=2e2e2e" alt="License" /></a>
  <a href="https://scorecard.dev/viewer/?uri=github.com/forgeronsh/codebase"><img src="https://img.shields.io/ossf-scorecard/github.com/forgeronsh/codebase?style=flat-square&labelColor=0a0a0a&color=2e2e2e&label=openssf+scorecard" alt="OpenSSF Scorecard" /></a>
</p>

<p align="center">
  <a href="docs/white-paper.md">White paper</a> ·
  <a href="docs/README.md">Docs</a> ·
  <a href="docs/ARCHITECTURE.md">Architecture</a> ·
  <a href="CONTRIBUTING.md">Contributing</a> ·
  <a href="SECURITY.md">Security</a>
</p>

## About

Codebase is the one command a repository's work goes through: `codebase install`, `codebase lint`, `codebase format`, `codebase secrets`, `codebase workflow`, `codebase release`. It runs no tool itself. Each intention goes to an interchangeable provider (Prettier or Biome, proto or mise, Copier, turbo or moon, Renovate…) through an adapter that declares what it can and cannot do, and every result comes back in one shape, for a person in the terminal and as JSON for an agent. Hooks are plain executables that intercept inputs and results; the generic files live in `.codebase/`. The forge is treated as infrastructure, so that a repository can move off GitHub. Codebase is built for teams of agents working in parallel, where the time spent preparing worktrees, installing tools and redoing the same checks in several places is the cost to remove. It is an engine, not a set of tools: its own tools may come later as providers, and become defaults once validated.

Status: design. The thesis is in the [white paper](docs/white-paper.md), the layout in [ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Getting started

```bash
./scripts/setup   # the tools of .prototools (proto) and the git hooks (pre-commit)
./scripts/check   # what the CI checks
```

Prerequisites, conventions and the full check are in [CONTRIBUTING.md](CONTRIBUTING.md).

## Contributing

Contributions go through pull requests to `main`. Read the [contributing guide](CONTRIBUTING.md) and the [code of conduct](CODE_OF_CONDUCT.md) first.

## Security

Found a vulnerability? Do not open a public issue: report it privately as the [security policy](SECURITY.md) explains.

## License

Apache-2.0. See [LICENSE](LICENSE).
