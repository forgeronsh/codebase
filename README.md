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

## Exit codes

`codebase lint` runs the providers that `.codebase/` routes `lint` to, and prints what they found for a person, or as one JSON document with `--json` (schema `codebase.diagnostics/v1`; [what may change within v1, and what a reader of an older v1 document can expect](crates/core/src/diagnostics/json.rs)). Its exit code means the same thing whatever the provider:

- `0`: the result passes: no finding, or findings of severity warning or info only. Neither fails a run; the JSON document says `"ok": true`.
- `1`: the result holds at least one finding of severity error (`"ok": false`).
- `2`: Codebase could not give the full result. Two cases:
  - A routed provider gave no result: it cannot be found or started, does not end with 0 or 1, runs past the timeout, prints more than the output limit, or prints what cannot be read in full. The other providers still run and report, so stdout holds their result, with `"ok": false`, `"exit": 2` and the failed providers in `failed` (see [Several providers in one lint](#several-providers-in-one-lint)). The exit code is 2 even when the others found nothing: `0` and `1` are given only when every provider gave a result. stderr names each failed adapter and its command.
  - There is no result to give: an unknown option, no `.codebase/` or an invalid one, an adapter that does not declare `check`, a hook that blocked the run or broke (see [Hooks](#hooks)), or the only adapter of an unrouted intention failing. Nothing is printed on stdout, not even with `--json`; the error is on stderr, and names the adapter and the command when the provider is the cause, the hook's file when a hook is, and the limit when one was passed.

An agent reads stdout whenever the exit code is 0, 1 or 2 with a document, and checks `failed` before trusting `ok`.

## The selection

In a git repository, every `lint` run has a selection: the files [discovery](#projects) lists, so those git does not ignore, tracked or not. It does not depend on routing or on hooks. The findings of files outside the selection never reach the result, even when a provider checked them: a file git ignores (build output, vendored code) or a tracked file deleted from disk. Adding a hook never changes which findings are kept. Outside a git repository, which is possible only for one unrouted adapter and no hook, there is no selection and nothing is filtered; routing or a hook there ends the run, because git cannot list the files.

## Hooks

A hook is an executable of `.codebase/hooks/` that runs around an intention. Only `lint` has hooks so far: `.codebase/hooks/lint.before` and `.codebase/hooks/lint.after`, one of each at most. On Windows the file carries `.exe` (`lint.before.exe`); a script needs a small launcher. A hook runs directly, never through a shell, with no argument, in the repository's root, and exchanges JSON: what it receives is on its stdin, its answer on its stdout. It runs under the same [limits](#limits-of-a-run) as a provider, and what it started is stopped when the run ends, as [Limits of a run](#limits-of-a-run) says per system.

When the repository has a hook, or the intention is routed (see [Several providers in one lint](#several-providers-in-one-lint)), the run has the selection of [the selection](#the-selection) as every run does. The hooks check against the selection, not against the routes: an `after` hook may add a finding on any file of the selection, even one that is uncovered or routed to another provider.

- `before` receives `{"schema": "codebase.hook/v1", "hook": "before", "intention": "lint", "files": [...]}`, the selection as paths relative to the root with `/`. It answers a JSON object: `{}` changes nothing, `{"files": [...]}` narrows the selection to a subset of what it received. A file it did not receive, or any other key, is an invalid answer. Whatever the selection, the findings of files outside it never reach the result, even when the provider checked them.
- `after` receives the result as `--json` prints it (`codebase.diagnostics/v1`) and answers a document of the same schema. Codebase takes only its `diagnostics`, checks them as it checks a provider's output (a path relative to the root and under it, a position that can exist; a field of a finding it does not know is ignored, since the schema may gain fields), drops those on files outside the selection, and recomputes everything else: the summary, `ok` and the exit code. A fix with an edit on a file outside the selection is dropped, the finding kept. An `after` hook can turn the errors of a rule into warnings, and the run then passes; setting `ok` to true, or rewriting the summary, changes nothing. Routes do not apply to hooks: an `after` hook may keep, change or add findings on any file of the selection, whatever provider covers it, if any. A policy hook may report on `README.md` (a licence header, a forbidden path) while no provider covers markdown. The finding is kept, and the file stays in `uncovered`, whose meaning does not change: no provider covers the file's type. A result can therefore show a finding on a file that is also listed as uncovered; both are true.

An answer must be a JSON object: an array is refused, whatever it would read as. `files_checked` is the provider's own count, whatever the selection: a narrowed selection does not change it. A hook file that is there but is no file (a folder, a link to nothing) is an error, not a missing hook. A hook that is a link is followed when the file it resolves to is under the repository root, as for the excerpt of a finding; a link that leaves the root is not run, and ends the run like a broken hook (exit `2`, nothing on stdout, an error that names the hook's file and says that it leaves the root).

When a provider failed (see [Several providers in one lint](#several-providers-in-one-lint)), the `after` hook still runs and receives the document as `--json` prints it: `ok` false, `exit` 2, `failed` listing the providers, and the findings of the others. Codebase takes only the hook's `diagnostics` back: `failed`, `ok` and the exit code are recomputed, so a hook cannot clear a failure, and the run ends with `2` whatever it answers. A hook that wants to know what was not checked reads `failed`. The `before` hook runs before any provider, so it never sees a failure.

A hook that exits with a code other than 0 blocks the run. A hook that cannot start, passes the timeout or the output limit, or answers what is not a valid answer gives no result. Both end with exit code `2`, nothing on stdout, and an error on stderr that names the hook's file; for a hook that blocked, it repeats the first lines of its stderr, control characters replaced.

## Limits of a run

A provider, and a hook, runs under two limits, set in `.codebase/config.toml`; without them, the defaults apply:

```toml
[limits]
timeout_seconds = 300 # default 300 (5 minutes), from 1 to 86400
output_mib = 32       # default 32 MiB of stdout, from 1 to 4096
```

Past the timeout, the provider is stopped. What else is stopped, at the timeout and at the end of every run, depends on the system:

- **Linux**: the provider runs in a process group of its own, and the whole group is stopped. A process that left the group (`setsid`, a shell with job control) is stopped too: Codebase is a child subreaper, so such a process becomes a child of Codebase when its parent ends, and at the end of each run Codebase stops and reaps every child it has that the run did not start itself as the provider or hook. It looks ten times at most, since stopping one process can orphan the ones it started, and waits half a second at most for each to go, so that a process that starts others as fast as they are stopped cannot hold the run back.
- **macOS and other Unix systems**: the provider runs in a process group of its own, and the whole group is stopped. A process that left the group keeps running.
- **Windows**: only the provider itself is stopped; what it started keeps running.

On every system, a process a provider or a hook leaves running and holding its output open does not keep lint waiting: lint still returns at the timeout. A hook must not leave work behind: on Linux it is stopped when the run ends. Past the output limit, Codebase stops reading and stops the provider: it never holds more than the limit. Either way, lint ends with exit code `2`. A limit that is not an integer in its range is refused with its line.

## Routing: a provider per file type

The provider of a file is chosen by the file's type, not by the language of its project: Biome formats JSON as well as TypeScript, and one folder can hold several languages. A file's type comes from its name alone: `.rs` is `rust`; `.ts` and `.tsx` are `typescript`; `.js` is `javascript`; `.json` is `json`; `.toml` is `toml`; `.yaml` and `.yml` are `yaml`; `.md` is `markdown`; a file named `Dockerfile` is `dockerfile`. Any other name (`LICENSE`, `Dockerfile.dev`, `main.RS`) has no known type and is covered by no adapter. The type is also what a configuration and an adapter call a *language*.

An adapter declares the languages it covers for each intention it serves; without `languages`, it covers none:

```toml
[intentions.lint]
output = "sarif"
capabilities = ["check", "position", "rule"]
check = ["--format=sarif"]
languages = ["typescript", "javascript"]
```

The configuration gives, per intention, a default adapter per language and exceptions per folder:

```toml
[intentions.lint.default]
rust = "clippy"
typescript = "oxlint"

[intentions.lint.folders."packages/ui"]
typescript = "biome"
```

A folder is written from the root of the repository, with `/` between names, and no `.`, `..` or `/` at either end. For a file, the adapter is the first of:

1. the exception of the nearest folder above the file that names its language (`packages/ui` holds `packages/ui/a.ts`, not `packages/uikit/a.ts`; a folder that does not name the language leaves the choice to the folder above it);
2. the default for its language;
3. the adapter the intention names alone (`[intentions.lint] adapter = "name"`), when it declares the language.

The form `[intentions.lint] adapter = "name"` keeps working: with no default or exception, and a workspace-scoped adapter, `codebase lint` runs that one adapter once, with no file list, as before. Any other intention is routed (see [Several providers in one lint](#several-providers-in-one-lint)), and an intention that only has `default` and `folders` is one. Each file is routed to at most one adapter, and that adapter declares the file's language: a configuration that gives a language to an adapter that does not declare it is refused, with the line of the configuration, before anything runs.

`codebase config` shows, after each intention's own adapter, its defaults and exceptions, each with the adapter and the provider it drives:

```text
lint default rust: clippy (clippy)
lint default typescript: oxlint (oxlint)
lint exception packages/ui typescript: biome (biome)
```

The core's `routing::route` is the pure function behind it: for an intention and a list of paths relative to the root, it gives the files each adapter covers, in adapter name order, and the files no adapter covers. A path that is not clean (`./a.ts`, `..`, absolute, with a `\`) is refused, not normalised. File types from content (a shebang) and the generation of provider configurations are not part of it.

## Projects

A project is a folder with a recognised manifest, and each manifest gives it a facet: a language, the manifest and the name it declares. A folder can carry several, as a crate and its Node binding do in a napi-rs layout. `codebase config` shows each project with its facets:

- `Cargo.toml` with a `[package]`: `rust`. A `Cargo.toml` with only `[workspace]` gives none.
- `package.json`: `typescript` when a `tsconfig.json` is beside it, `javascript` otherwise.

Discovery reads only the files git lists and does not ignore (`git ls-files --cached --others --exclude-standard`), so git must be installed; a path that goes through a link is left out, so that nothing is read outside the repository. So is a path with a part that is not a plain name (empty, `.`, `..`, or holding `\`, `:` or NUL), on every system; only a Unix file system can hold such a name, so the test of it runs there. A malformed manifest is an error that names it.

Listing files runs no program the repository chose. Checked against the documentation and the behaviour of git 2.43.0, a listing reads two settings that can start one, and discovery neutralises both on the command line, where they win over every config file:

- `core.fsmonitor`, a hook the repository's `.git/config` can name: discovery passes `-c core.fsmonitor=` (empty: git 2.43 reads it as off, and so does the code of git 2.35, which would run a hook named `false`).
- the pager (`core.pager`, `pager.ls-files`, `GIT_PAGER`): git starts it only when it writes to a terminal, which discovery never does, and discovery passes `--no-pager` all the same.

`git ls-files` runs no hook, filter, diff driver or credential helper, so `core.hooksPath`, `filter.*`, `diff.*` and the like are not read by a listing.

Discovery clears the variables that point git at a repository (`GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE`, `GIT_COMMON_DIR`, `GIT_OBJECT_DIRECTORY`): a git hook that runs Codebase sets them for its own repository, and git must find the root's. It lets the caller's configuration through: `GIT_CONFIG_PARAMETERS`, `GIT_CONFIG_COUNT` with its `GIT_CONFIG_KEY_n` and `GIT_CONFIG_VALUE_n`, `GIT_CONFIG_GLOBAL`, `GIT_CONFIG_SYSTEM` and `GIT_CONFIG_NOSYSTEM`, `HOME` and `XDG_CONFIG_HOME`. They are the caller's choice, not the repository's, and can change what is listed (excludes, `core.worktree`), but not start a program: the `-c` above still wins over them. Projects inside submodules are not discovered: `git ls-files` does not enter them.

## Output dialects

An adapter's `output` names the dialect of what its provider prints: the exact shape, not only its syntax, because two tools' JSON have nothing in common but the punctuation. Each dialect has exactly one reader in the core, and the same rule for every one: the whole output is read, or lint ends with exit code `2`, never with fewer findings. The names are:

- `sarif`: a SARIF 2.1.0 log, for a provider that prints one natively (oxlint prints one with `--format=sarif`, seen with oxlint 1.97.0 on 2026-12-11; no oxlint output is captured in the tests yet).
- `cargo-json`: cargo's `--message-format=json`, as `cargo clippy` prints it. Cargo checks a crate once per target and replays its messages, so a message printed again identically is one finding (two expansions of one macro are two), and a rustc lint comes with its own name (`unused_variables`) beside clippy's (`clippy::needless_return`).
- `codebase-json` and `codebase-lines`: Codebase's own shapes, which the stand-in providers of the tests print.

A bare `json` or `lines` is refused, with the list of dialects. A dialect is added with the first adapter that needs it, with a test on an output captured from the real provider.

## Several providers in one lint

A routed `codebase lint` lists the files git does not ignore (narrowed by the `before` hook, if any), routes them as above, runs each adapter that got at least one file once, in name order (more than once only when a file list passes the command-line budget, see below), and merges what they found into one result: one document, one terminal view, one exit code. A repository with two Rust crates and three TypeScript projects costs one run of the Rust provider and one of the TypeScript provider, not five.

How many runs an adapter needs is its **tool scope**, declared per intention, separate from the intention's:

```toml
# clippy (executable "cargo"): one run for the whole workspace, no file list (the default scope)
[intentions.lint]
output = "cargo-json"
capabilities = ["check"]
check = ["clippy", "--message-format=json"]
languages = ["rust"]

# oxlint: one run with all its files (as few runs as fit the command line)
[intentions.lint]
output = "sarif"
capabilities = ["check", "files"]
scope = "files"
check = ["--format=sarif", "--", "{files}"]
languages = ["typescript", "javascript"]
```

- `scope = "workspace"` (the default) runs the provider at the root, once, with the `check` arguments and no file list. Its findings still count only on the files routed to it.
- `scope = "files"` runs the provider at the root, once (see [Long file lists](#long-file-lists)), with every file routed to it: the argument `{files}` is replaced by the paths, relative to the root, one argument each. The adapter must declare the capability `files`, hold `{files}` once as a whole argument, and put the argument `--` right before it, so that a file named like an option is never read as one. A file-scoped adapter named alone is routed too, and must declare `languages`: without them no file is routed to it, and lint is refused (exit `2`) rather than passing with nothing checked.

### Long file lists

An operating system refuses a command line past its limit, and a file-scoped provider would then not start. So Codebase measures the command line it would build (the executable, the `check` arguments and the files, each argument counted with what the system adds to it) before it starts the provider. While it fits the budget, the run is the one run above. Past it, Codebase cuts the files, in path order, into consecutive batches that each fit, and runs the provider once per batch, one after the other, under the limits of a run (timeout, output limit) counted per batch. The findings and `files_checked` of the batches are merged into the provider's result, which is then the result of one provider as before.

- The budget is a constant per system, set below what CI measured on that system: 2,000,000 bytes on Linux, 900,000 on macOS and 28,000 on Windows (and on any other system, the smallest of them). The measures and the runner images they come from are in `crates/cli/src/batches.rs`. A system that is not measured has never been tested, and takes the smallest budget.
- A batch that fails (it cannot start, runs past the timeout, prints more than the output limit, ends with another exit code than 0 or 1, or prints what cannot be read) is the failure of its provider, as above: the findings of its earlier batches are not kept, since the provider did not check everything it was routed.
- A single file whose command line alone passes the budget, because of its path, is a failure of the provider, `start`, and its message names the file.
- A tool whose check of one file depends on the others it is given (a type-aware or cross-file rule) sees only its batch, so a finding can differ from the single run. The terminal view says so under the summary (`oxlint ran in 3 batches: its file list passed the command-line limit`), and the JSON document has `batched`, one entry per provider that ran in several batches with its `adapter` and its number of `batches`. It is empty when every provider ran once, and changes neither `ok` nor the exit code.
- Passing the list on stdin or in a file is not built: it would need a second placement of the list in the adapter, and not every tool reads its files that way.

A provider's output is not trusted: a finding counts only when its file is one of those routed to the provider that reported it. A finding on a file routed to another provider, on a file no provider covers, or on a file outside the selection is dropped. A finding with no file is kept.

The files no provider covers are listed. The JSON document has `uncovered`, one entry per file with its `path` and its `file_type`, ordered by path; the terminal view groups them by type (`no provider for markdown: 1 file`). A file whose name has no known type is listed with the type `unknown`. They change neither `ok` nor the exit code.

The files that discovery leaves out are listed too, since they are not uncovered (no provider was asked about them). The JSON document has `skipped`, one entry per file with its `path` and its `reason`, ordered by path; the terminal view groups them by reason (`skipped, link: 2 files`). The reasons are `link` (the path goes through a link, which could leave the repository), `not_utf8` (the path is not valid UTF-8, and is written with each invalid byte replaced by the Unicode replacement character) and `invalid_part` (a part of the path holds `\`, `:` or NUL, which a Linux file may be named with). `skipped` is a key added within v1 (decision CB-70): its empty value is an empty list, meaning that discovery left nothing out. It changes neither `ok` nor the exit code. A finding that a provider prints twice, identical, is kept twice, as the provider printed it.

If one provider gives no result, the run goes on with the next one and the failure is recorded (decision CB-64). A provider gives no result when it cannot be found (`not_found`) or started (`start`), runs past the timeout (`timeout`), prints more than the output limit (`output_limit`), ends with an exit code other than 0 or 1 or is stopped by a signal (`exit_code`), or prints what cannot be read in full (`unreadable`). Providers run one after the other, in name order.

- Exit code `2`, even when the other providers found nothing. `ok` is false.
- stdout holds the findings of the providers that ran. The JSON document has `failed`, one entry per failed provider, ordered by adapter name: `adapter`, `command` (cut after its first arguments, as in the error messages), `reason` (one of the values above) and `message`. With no failure, `failed` is an empty list, which also is what a reader takes from a document written before the key existed. `failed` is an addition within `codebase.diagnostics/v1`: see the rules of [`json.rs`](crates/core/src/diagnostics/json.rs).
- The terminal view prints the findings, then one line per failed provider (`ts-files gave no result (exit_code): ...`). It never says `no findings` as if the run were clean.
- stderr names each failed adapter and its command, as before.
- The files routed to a failed provider were not checked by it: their findings are missing from the result, and `files_checked` counts only the providers that ran.

A run whose only adapter is not routed (`adapter = "name"` alone, workspace-scoped) has no other provider to report: if that adapter fails, lint gives no result (exit `2`, nothing on stdout).

## Contributing

Contributions go through pull requests to `main`. Read the [contributing guide](CONTRIBUTING.md) and the [code of conduct](CODE_OF_CONDUCT.md) first.

## Security

Found a vulnerability? Do not open a public issue: report it privately as the [security policy](SECURITY.md) explains.

## License

Apache-2.0. See [LICENSE](LICENSE).
