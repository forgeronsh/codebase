# Secrets

`codebase secrets --staged` scans the files staged for the next commit for secrets (tokens, keys, passwords) and reports each finding by rule, file and line. It never prints a secret's value, nor a hash of it.

```bash
codebase secrets --staged         # for a person
codebase secrets --staged --json  # for an agent: codebase.diagnostics/v1
```

`--staged` is the only scope so far, and it is required. The command runs in any folder of a git repository and needs no `.codebase/` folder.

## What is scanned

The content of the index, as `git diff --cached` lists it, and never the working tree: a secret that is in a file but not staged is not reported, and a secret that is staged is reported even if the working tree no longer holds it. A file the commit deletes is not scanned. With nothing staged, the scanner is not run and the result passes. Inside a git hook, the index is the one git gives the hook, which is the one the commit will take; git names it with a path relative to the work tree at a plain commit, and Codebase makes it absolute before it runs git or the scanner, so that the scanner, which runs in the git directory, reads that index and not an empty one. The scanner is also told where the repository is by Codebase, not by the caller's `GIT_WORK_TREE` or `core.worktree`, since once git knows a work tree the scanner's own `git diff --staged .` run from the git directory would hold no file. See [Git hooks](githooks.md#what-each-hook-runs).

## The scanner

The first scanner is [gitleaks](https://github.com/gitleaks/gitleaks), version 8.30.1, the version `.pre-commit-config.yaml` pins. Codebase runs the `gitleaks` of the `PATH`; install it, or the run ends with exit code `2` and says it cannot be found. This is the one adapter built in: a repository's `.codebase/adapters` cannot change it, so that no repository can run the scanner without its protections.

What Codebase gives gitleaks, always:

- **Its own configuration**, the default rules of gitleaks with no allowlist, written in a new folder of the system's temporary folder for the run and removed when it ends. The `.gitleaks.toml` of the scanned repository is never read: gitleaks loads it by itself when it is given no configuration, so a repository or a pull request could otherwise exclude itself. A `gitleaks:allow` comment in a file hides nothing either (`--ignore-gitleaks-allow`).
- **An empty ignore file of its own**, written beside the configuration, and the git directory of the repository as the folder to scan, not the work tree. gitleaks reads a `.gitleaksignore` (a list of fingerprints that hides findings) in the folder it scans, whatever it is told, so the scan never runs in the work tree. A `.gitleaksignore` of the repository, staged, untracked or committed, hides nothing. Checked with gitleaks 8.30.1.
- **Redaction** (`--redact=100`), and the report as JSON on stdout. No option that could reach the network is given.

No exclusion of the repository is left: baselines and waivers are not part of this command yet.

A staged file's path is printed with the finding, so a path that itself carries a secret would show it. Do not put a secret in a file name.

## What is never printed

Neither stdout, stderr nor any file the run writes holds a secret's value or its sha256, whatever the scanner prints:

- Codebase reads only the rule, the file and the line of each leak in gitleaks' report. The fields that hold the secret (`Secret`, `Match`) are never read, and a report that cannot be read is refused with where and what kind of fault, never with what it held.
- A finding is a sentence of Codebase's own (`a secret was found by the rule ...`), placed by its line alone: gitleaks' columns are bytes and the width of a span is the secret's length.
- The text of the staged file is not shown as an excerpt.
- What the scanner printed on stderr is not repeated, since a scanner that fails may print what it was reading.

## Exit codes

- `0`: nothing was found, or nothing is staged.
- `1`: at least one secret was found. stdout lists each by rule, file and line (`"ok": false` with `--json`).
- `2`: Codebase could not give the result, and stdout is empty even with `--json`; the error is on stderr. It happens with a usage error (no scope, an unknown option), a folder that is not in a git repository, a scanner that cannot be found or started, does not end with 0 or 1, passes the timeout or the output limit of [the limits of a run](exit-codes-and-limits.md#limits-of-a-run), prints a report that cannot be read in full, or reports a finding on a file that is not staged (the report is then refused whole, never read as fewer findings). The limits come from `.codebase/config.toml` when the repository has one, else the defaults.

A finding with exit code `1` is an error in the sense of `codebase.diagnostics/v1`: a secret is never a warning.
