# Secrets

`codebase secrets` scans for secrets (tokens, keys, passwords) and reports each finding by rule, file and line. It never prints a secret's value, nor a hash of it. One scope per run:

```bash
codebase secrets --staged                    # the files staged for the next commit
codebase secrets --range origin/main..HEAD   # the commits of a range: what CI reads on a pull request
codebase secrets --history                   # every commit of the repository
codebase secrets --history --json            # for an agent: codebase.diagnostics/v1
```

A scope is required, and only one is allowed. The command runs in any folder of a git repository and needs no `.codebase/` folder.

## The scopes

- **`--staged`**: the content of the index, as `git diff --cached` lists it, and never the working tree: a secret that is in a file but not staged is not reported, and a secret that is staged is reported even if the working tree no longer holds it. A file the commit deletes is not scanned. With nothing staged, the scanner is not run and the result passes. Inside a git hook, the index is the one git gives the hook, which is the one the commit will take; git names it with a path relative to the work tree at a plain commit, and Codebase makes it absolute before it runs git or the scanner, so that the scanner, which runs in the git directory, reads that index and not an empty one. The scanner is also told where the repository is by Codebase, not by the caller's `GIT_WORK_TREE` or `core.worktree`, since once git knows a work tree the scanner's own `git diff --staged .` run from the git directory would hold no file. See [Git hooks](githooks.md#what-each-hook-runs).
- **`--range <base>..<head>`**: the commits that `head` has and `base` has not, as `git log base..head` lists them. The secrets of `base` and of what comes before it are not reported, and neither is a secret that is only in the working tree or the index. Each side is any revision git knows (a branch, a tag, `HEAD~2`, an id); both are required, and `...` is not a range here. Codebase resolves them to full commit ids before it runs the scanner, so a name is never taken for an option. A revision that is not a commit ends with exit code `2`; in a shallow clone, fetch more history first.
- **`--history`**: every commit reachable from any reference, with what each of them added, including a secret that a later commit removed. A shallow clone does not hold the history: the run ends with exit code `2` and tells you to fetch the rest (`git fetch --unshallow`) rather than pass on part of it. With no commit, the scanner is not run and the result passes.

**Merge commits.** `git log -p`, which gitleaks reads, shows a merge no diff, so a secret that only a merge brings (written in the resolution of a conflict, or added by a merge that does not conflict) would be missed. When the scope holds a merge, Codebase has the scanner read each merge as what it changed against git's own automatic merge of its parents (`--remerge-diff`): the lines the merge added itself, named with the merge commit. What a merge only combines from its parents adds no finding, so the secret of a parent is reported once, with the parent's commit. This needs git 2.36 or later; with an older git, a scope that holds a merge ends with exit code `2` rather than skip it. A scope with no merge is read as before and needs no particular git.

**Octopus merges.** git does not show what a merge of three parents or more changed (`--remerge-diff` skips it with a warning), so a secret that only such a merge brings could not be found. A scope that holds an octopus merge ends with exit code `2` and names it, rather than pass on part of the scope: scan a range that leaves it out, and check that merge by hand. The commits it merges are still read in any scope that does not hold it.

**Shallow clones.** A shallow clone does not hold the commits it cut off. `--history` is refused in one. A `--range` is refused when one of its commits is on the edge of the clone (its parents are not there, so the commits between it and the base are missing), even if the base was fetched; fetch the rest (`git fetch --unshallow`, or `--deepen`). A range that is complete in a shallow clone, whose commits all have their parents there up to the base, is scanned.

A finding of a range or of the history says its commit, by its full id, and the same file and line in two commits are two findings:

```text
error[github-pat]: a secret was found by the rule `github-pat` in the commit `509d23320ba1fa21408c55d1692da53c80475d70`
 --> old.txt:1  (gitleaks)
```

Some files are not read by gitleaks 8.30.1, in any scope, whatever Codebase gives it: for instance a file named `*.bin` holding a token is not reported, as raw gitleaks does not report it either (observed; the default configuration's own exclusions). A secret in such a file is not found by this command.

A secret found in history is already published once it is pushed: removing it from a later commit does not make it safe. Revoke it, then decide whether to rewrite the history.

## The scanner

The first scanner is [gitleaks](https://github.com/gitleaks/gitleaks), version 8.30.1, the version `.pre-commit-config.yaml` pins. Codebase runs the `gitleaks` of the `PATH`; install it, or the run ends with exit code `2` and says it cannot be found. This is the one adapter built in: a repository's `.codebase/adapters` cannot change it, so that no repository can run the scanner without its protections.

What Codebase gives gitleaks, always:

- **Its own configuration**, the default rules of gitleaks with no allowlist, written in a new folder of the system's temporary folder for the run and removed when it ends. The `.gitleaks.toml` of the scanned repository is never read: gitleaks loads it by itself when it is given no configuration, so a repository or a pull request could otherwise exclude itself. A `gitleaks:allow` comment in a file hides nothing either (`--ignore-gitleaks-allow`).
- **An empty ignore file of its own**, written beside the configuration, and the git directory of the repository as the folder to scan, not the work tree. gitleaks reads a `.gitleaksignore` (a list of fingerprints that hides findings) in the folder it scans, whatever it is told, so the scan never runs in the work tree. A `.gitleaksignore` of the repository, staged, untracked or committed, hides nothing, for the staged files, a range and the history. Checked with gitleaks 8.30.1.
- **Redaction** (`--redact=100`), and the report as JSON on stdout. No option that could reach the network is given.

No exclusion of the repository is left: baselines and waivers are not part of this command yet.

A file's path is printed with the finding, so a path that itself carries a secret would show it. Do not put a secret in a file name.

## What is never printed

Neither stdout, stderr nor any file the run writes holds a secret's value or its sha256, whatever the scanner prints:

- Codebase reads only the rule, the file, the line and, for a commit, its id of each leak in gitleaks' report. The id is accepted only as 40 or 64 digits of lower-case hex. The author, the message and the date of the commit are not read. The fields that hold the secret (`Secret`, `Match`) are never read, and a report that cannot be read is refused with where and what kind of fault, never with what it held.
- A finding is a sentence of Codebase's own (`a secret was found by the rule ...`, with its commit for a range or the history), placed by its line alone: gitleaks' columns are bytes and the width of a span is the secret's length.
- The text of the file is not shown as an excerpt.
- What the scanner printed on stderr is not repeated, since a scanner that fails may print what it was reading.

## Exit codes

- `0`: nothing was found, or there is nothing to scan (nothing staged, no commit in the scope).
- `1`: at least one secret was found. stdout lists each by rule, file and line (`"ok": false` with `--json`).
- `2`: Codebase could not give the result, and stdout is empty even with `--json`; the error is on stderr. It happens with a usage error (no scope, two scopes, a range that is not `<base>..<head>`, an unknown option), a folder that is not in a git repository, a revision that is not a commit, the history of a shallow clone, a scanner that cannot be found or started, does not end with 0 or 1, passes the timeout or the output limit of [the limits of a run](exit-codes-and-limits.md#limits-of-a-run), prints a report that cannot be read in full, or reports a finding on a file that is not staged, or on a commit that is not in the scope (the report is then refused whole, never read as fewer findings). The limits come from `.codebase/config.toml` when the repository has one, else the defaults.

A finding with exit code `1` is an error in the sense of `codebase.diagnostics/v1`: a secret is never a warning.
