# Projects and providers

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

## The selection

In a git repository, every `lint` run has a selection: the files [discovery](#projects) lists, so those git does not ignore, tracked or not. It does not depend on routing or on hooks. The findings of files outside the selection never reach the result, even when a provider checked them: a file git ignores (build output, vendored code) or a tracked file deleted from disk. Adding a hook never changes which findings are kept. Outside a git repository, which is possible only for one unrouted adapter and no hook, there is no selection and nothing is filtered; routing or a hook there ends the run, because git cannot list the files.

## Output dialects

An adapter's `output` names the dialect of what its provider prints: the exact shape, not only its syntax, because two tools' JSON have nothing in common but the punctuation. Each dialect has exactly one reader in the core, and the same rule for every one: the whole output is read, or lint ends with exit code `2`, never with fewer findings. The names are:

- `sarif`: a SARIF 2.1.0 log, for a provider that prints one natively (oxlint prints one with `--format=sarif`, seen with oxlint 1.97.0 on 2026-12-11; no oxlint output is captured in the tests yet).
- `cargo-json`: cargo's `--message-format=json`, as `cargo clippy` prints it. Cargo checks a crate once per target and replays its messages, so a replay, a message with the same level, code, text and spans as one already read, is one finding (its rendered text and children are not compared; two expansions of one macro are two), and a rustc lint comes with its own name (`unused_variables`) beside clippy's (`clippy::needless_return`). A finding's severity is the level clippy gives it: a warning stays a warning, and a lint denied by `-D warnings` is an error. An error that is not a lint finding, one with a compiler error code (`E0308`) or with no code (a syntax error), is a build that failed: the provider gives no result, whatever cargo's exit code, when cargo reports it. cargo exits with 101 both for denied lints and for a failed build, so on 101 the output is read only when it ends with cargo's `build-finished` saying the build failed and holds at least one error, all of them lint findings (decision CB-203); rustc's `aborting due to ...` summary is the one codeless error skipped. Such a 101 run does not cover the whole workspace: once a crate fails on its denied lints, cargo starts no other crate, so the crates not compiled by then (those that depend on it always, others depending on cargo's job order) are missing from its output with their failures (a type error, a build script that fails), and the lint fails with exit code `1` on the denied lints alone, never as a clean result (question CB-210). Every other dialect reads only 0 and 1. A suggestion clippy or rustc prints becomes the finding's fix, with an edit per suggested replacement (none when the replacements overlap: rustc prints alternatives, such as the imports it could add, at one place, and they are choices, not one fix): it is safe only when clippy marks every replacement `MachineApplicable`, and unsafe for `MaybeIncorrect`, `HasPlaceholders`, `Unspecified` or no mark.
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

- The budget is a constant per system, set below what CI measured on that system: 2,000,000 bytes on Linux, 900,000 on macOS and 28,000 on Windows (and on any other system, the smallest of them). The measures and the runner images they come from are in `crates/runtime/src/batches.rs`. A system that is not measured has never been tested, and takes the smallest budget.
- A batch that fails (it cannot start, runs past the timeout, prints more than the output limit, ends with another exit code than 0 or 1 (101 is read for the `cargo-json` dialect, as below), or prints what cannot be read) is the failure of its provider, as above: the findings of its earlier batches are not kept, since the provider did not check everything it was routed.
- A single file whose command line alone passes the budget, because of its path, is a failure of the provider, `start`, and its message names the file.
- A tool whose check of one file depends on the others it is given (a type-aware or cross-file rule) sees only its batch, so a finding can differ from the single run. The terminal view says so under the summary (`oxlint ran in 3 batches: its file list passed the command-line limit`), and the JSON document has `batched`, one entry per provider that ran in several batches with its `adapter` and its number of `batches`. It is empty when every provider ran once, and changes neither `ok` nor the exit code.
- Passing the list on stdin or in a file is not built: it would need a second placement of the list in the adapter, and not every tool reads its files that way.

A provider's output is not trusted: a finding counts only when its file is one of those routed to the provider that reported it. A finding on a file routed to another provider, on a file no provider covers, or on a file outside the selection is dropped. A finding with no file is kept.

The files no provider covers are listed. The JSON document has `uncovered`, one entry per file with its `path` and its `file_type`, ordered by path; the terminal view groups them by type (`no provider for markdown: 1 file`). A file whose name has no known type is listed with the type `unknown`. They change neither `ok` nor the exit code.

The files that discovery leaves out are listed too, since they are not uncovered (no provider was asked about them). The JSON document has `skipped`, one entry per file with its `path` and its `reason`, ordered by path; the terminal view groups them by reason (`skipped, link: 2 files`). The reasons are `link` (the path goes through a link, which could leave the repository), `not_utf8` (the path is not valid UTF-8, and is written with each invalid byte replaced by the Unicode replacement character) and `invalid_part` (a part of the path holds `\`, `:` or NUL, which a Linux file may be named with). `skipped` is a key added within v1 (decision CB-70): its empty value is an empty list, meaning that discovery left nothing out. It changes neither `ok` nor the exit code. A finding that a provider prints twice, identical, is kept twice, as the provider printed it.

If one provider gives no result, the run goes on with the next one and the failure is recorded (decision CB-64). A provider gives no result when it cannot be found (`not_found`) or started (`start`), runs past the timeout (`timeout`), prints more than the output limit (`output_limit`), ends with an exit code other than 0 or 1 (or 101 for `cargo-json`) or is stopped by a signal (`exit_code`), or prints what cannot be read in full (`unreadable`). Providers run one after the other, in name order.

- Exit code `2`, even when the other providers found nothing. `ok` is false.
- stdout holds the findings of the providers that ran. The JSON document has `failed`, one entry per failed provider, ordered by adapter name: `adapter`, `command` (cut after its first arguments, as in the error messages), `reason` (one of the values above) and `message`. With no failure, `failed` is an empty list, which also is what a reader takes from a document written before the key existed. `failed` is an addition within `codebase.diagnostics/v1`: see the rules of [`json.rs`](../crates/core/src/diagnostics/json.rs).
- The terminal view prints the findings, then one line per failed provider (`ts-files gave no result (exit_code): ...`). It never says `no findings` as if the run were clean.
- stderr names each failed adapter and its command, as before.
- The files routed to a failed provider were not checked by it: their findings are missing from the result, and `files_checked` counts only the providers that ran.

A run whose only adapter is not routed (`adapter = "name"` alone, workspace-scoped) has no other provider to report: if that adapter fails, lint gives no result (exit `2`, nothing on stdout).
