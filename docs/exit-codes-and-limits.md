# Exit codes and limits of a run

## Exit codes

`codebase lint` runs the providers that `.codebase/` routes `lint` to, and prints what they found for a person, or as one JSON document with `--json` (schema `codebase.diagnostics/v1`; [what may change within v1, and what a reader of an older v1 document can expect](../crates/core/src/diagnostics/json.rs)). Its exit code means the same thing whatever the provider:

- `0`: the result passes: no finding, or findings of severity warning or info only. Neither fails a run; the JSON document says `"ok": true`.
- `1`: the result holds at least one finding of severity error (`"ok": false`).
- `2`: Codebase could not give the full result. Two cases:
  - A routed provider gave no result: it cannot be found or started, does not end with 0 or 1 (or 101 for a `cargo-json` provider whose errors are all lint findings, see [Output dialects](projects.md#output-dialects)), runs past the timeout, prints more than the output limit, or prints what cannot be read in full. The other providers still run and report, so stdout holds their result, with `"ok": false`, `"exit": 2` and the failed providers in `failed` (see [Several providers in one lint](projects.md#several-providers-in-one-lint)). The exit code is 2 even when the others found nothing: `0` and `1` are given only when every provider gave a result. stderr names each failed adapter and its command.
  - There is no result to give: an unknown option, no `.codebase/` or an invalid one, an adapter that does not declare `check`, a hook that blocked the run or broke (see [Hooks](hooks.md#hooks)), or the only adapter of an unrouted intention failing. Nothing is printed on stdout, not even with `--json`; the error is on stderr, and names the adapter and the command when the provider is the cause, the hook's file when a hook is, and the limit when one was passed.

`codebase format --check` has the same exit codes, and `codebase format --fix` too, taken from the check that follows the fix, with `2` also when no fix can be run without writing outside the selection: `1` means a file would be changed by its provider (a format finding is an error, see the README), and `2` includes a file the provider skipped. With `--staged`, `2` also covers an adapter that cannot be limited to the staged files, a folder `codebase-staged` that an earlier run left in git's directory, an interrupt, and a fix that cannot be put together with changes that were not staged (the README says what is left in each case).

`codebase commit-msg` has its own result, with the same meaning for `2`: no verdict, never an acceptance (see [commit-msg](commit-msg.md#exit-codes)). It runs commitlint under the same two limits.

An agent reads stdout whenever the exit code is 0, 1 or 2 with a document, and checks `failed` before trusting `ok`.

`codebase secrets --staged` follows the same codes with one difference: its one provider is built in, so a scanner that fails gives no result (exit code `2`, nothing on stdout, the error on stderr) rather than a document with `failed`. [Secrets](secrets.md#exit-codes) lists the cases.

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
