# White paper

## The problem

A repository's work runs through many tools: formatters, linters, secret scanners, git hooks, commit linters, toolchain managers, task runners and their caches, CI, release tools, dependency updaters, templates, and later static and security analysis. Each has its own command, configuration, output and conventions. Changing one means rewriting configuration and scripts, and the results cannot be compared from one tool to the next.

AI agents now do much of the work, several at once. For them two things are expensive. The first is unreadable output: every tool speaks its own format. The second is time: each worktree is prepared from scratch, tools and dependencies are installed again, and builds and checks run again on the agent's side, then in CI, then on the next agent's side.

## The thesis

One entry point, `codebase <intention>`, that runs nothing itself:

- **Intentions** (format, lint, secrets, test, workflow, release, deps, template, install…) have one model of input and output, described by Codebase.
- **Providers** do the work, through **adapters** that declare their capabilities: modes (check, fix, plan, apply), scope, staged or changed files only, network, native outputs, incremental runs, how the tool is installed. A provider is swapped without changing the command or the result.
- **Results** take one form per family: diagnostics in SARIF, tests in JUnit, SBOMs, vulnerabilities, release plans, update proposals. Each comes in two forms: a calm, coloured terminal view for a person, and stable JSON for an agent.
- **Hooks** are any executable that receives JSON on stdin and returns JSON on stdout, before or after an intention.
- **`.codebase/`** holds the generic files. Codebase's lock is the source of truth; a provider's own configuration is a generated cache.
- **Several languages** live in one repository: providers are chosen by intention and file type, and Codebase owns the graph between projects of different languages.
- **Speed**: a task key computed from everything a task reads, shared results between worktrees and machines, and verdicts that let CI skip what an agent has already proved, under an explicit trust policy.
- **The forge is infrastructure.** GitHub sits behind a small adapter, so a repository can move to another forge.

## What it is not

- Not a new formatter, linter or build system. Codebase drives existing tools; its own tools, if any, are providers like the others.
- Not a CI service, a forge or a hosting platform.
- Not a language package manager.

## Status

Design. The reframing was tested by the spikes of `research/spikes/` (December 2026). The former repository, `codebase-old`, holds about 176,000 lines of Rust (counted on 2026-12-10); its reusable parts are listed by spike 11. The plan lives in Linear, team `CB`.
