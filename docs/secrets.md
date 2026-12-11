# Secrets

`codebase secrets` scans for secrets (tokens, keys, passwords) and reports each finding by rule, file and line. It never prints a secret's value, nor a hash of it. One scope per run:

```bash
codebase secrets --staged                    # the files staged for the next commit
codebase secrets --range origin/main..HEAD   # the commits of a range: what CI reads on a pull request
codebase secrets --history                   # every commit of the repository
codebase secrets --history --json            # for an agent: codebase.diagnostics/v1
```

A scope is required, and only one is allowed. The command runs in any folder of a git work tree and needs no `.codebase/` folder; a bare repository (a server's, a mirror) ends with exit code `2`.

## The scopes

- **`--staged`**: the content of the index, as `git diff --cached` lists it, and never the working tree: a secret that is in a file but not staged is not reported, and a secret that is staged is reported even if the working tree no longer holds it. A file the commit deletes is not scanned. With nothing staged, the scanner is not run and the result passes. Inside a git hook, the index is the one git gives the hook, which is the one the commit will take; git names it with a path relative to the work tree at a plain commit, and Codebase makes it absolute before it runs git or the scanner, so that the scanner, which runs in the git directory, reads that index and not an empty one. The scanner is also told where the repository is by Codebase, not by the caller's `GIT_WORK_TREE` or `core.worktree`, since once git knows a work tree the scanner's own `git diff --staged .` run from the git directory would hold no file. See [Git hooks](githooks.md#what-each-hook-runs).
- **`--range <base>..<head>`**: the commits that `head` has and `base` has not, as `git log base..head` lists them. The secrets of `base` and of what comes before it are not reported, and neither is a secret that is only in the working tree or the index. Each side is any revision git knows (a branch, a tag, `HEAD~2`, an id); both are required, and `...` is not a range here. Codebase resolves them to full commit ids before it runs the scanner, so a name is never taken for an option. A revision that is not a commit ends with exit code `2`; in a shallow clone, fetch more history first.
- **`--history`**: every commit reachable from any reference, with what each of them added, including a secret that a later commit removed. A shallow clone does not hold the history: the run ends with exit code `2` and tells you to fetch the rest (`git fetch --unshallow`) rather than pass on part of it. With no commit, the scanner is not run and the result passes.

**Merge commits.** `git log -p`, which gitleaks reads, shows a merge no diff, so a secret that only a merge brings (written in the resolution of a conflict, or added by a merge that does not conflict) would be missed. When the scope holds a merge, Codebase has the scanner read each merge as what it changed against git's own automatic merge of its parents (`--remerge-diff`): the lines the merge added itself, named with the merge commit. What a merge only combines from its parents adds no finding, so the secret of a parent is reported once, with the parent's commit. This needs git 2.36 or later; with an older git, a scope that holds a merge ends with exit code `2` rather than skip it. A scope with no merge is read as before and needs no particular git.

**Octopus merges.** git does not show what a merge of three parents or more changed (`--remerge-diff` skips it with a warning), so a secret that only such a merge brings could not be found. A scope that holds an octopus merge ends with exit code `2` and names it, rather than pass on part of the scope: scan a range that leaves it out, and check that merge by hand. The commits it merges are still read in any scope that does not hold it. A `git stash --include-untracked` leaves such a commit under `refs/stash`, so `--history` is refused while that stash exists: drop it (`git stash drop`) or scan a range.

**Shallow clones.** A shallow clone does not hold the commits it cut off. `--history` is refused in one. A `--range` is refused when one of its commits is on the edge of the clone (its parents are not there, so the commits between it and the base are missing), even if the base was fetched; fetch the rest (`git fetch --unshallow`, or `--deepen`). A range that is complete in a shallow clone, whose commits all have their parents there up to the base, is scanned.

A finding of a range or of the history says its commit, by its full id, and the same file and line in two commits are two findings:

```text
error[github-pat]: a secret was found by the rule `github-pat` in the commit `509d23320ba1fa21408c55d1692da53c80475d70`
 --> old.txt:1  (gitleaks)
```

**What git shows.** gitleaks reads what `git log -p` and `git diff` print, and takes a patch it cannot read, or one that leaves lines out, for a patch with no secret. So Codebase runs git, its own and the scanner's, in a way that nothing of the repository, of its clone or of the user changes what git prints, in every scope:

- the settings that change a patch are set for the run, after every configuration file and over what the caller's environment gives (`GIT_CONFIG_PARAMETERS`, `GIT_CONFIG_COUNT`): no colour, no signature check, no order file, no external diff, no rename detection, the usual `a/` and `b/` prefixes, the root commit shown with its diff, and no file shown as binary for its size (`core.bigFileThreshold` at git's largest). Settings the caller gives git on the command line or in `GIT_CONFIG_COUNT` are not passed on: a `safe.directory` given that way is not either, so put it in the user's or the system's configuration;
- the attributes are read from the empty tree (`GIT_ATTR_SOURCE`), so a `.gitattributes` with `-diff`, `binary` or a `textconv` driver, committed or not, the user's or the system's, hides no line. This needs git 2.40 or later: with an older git, the run ends with exit code `2`. The attributes of the clone itself (`info/attributes` in the git directory) cannot be set aside this way: a clone that has some, or whose file cannot be read, ends with exit code `2` and names the file;
- the environment of the scanner is the caller's without its `GITLEAKS_*` variables (gitleaks reads its configuration, ignore file and rules from them), without `GIT_CONFIG_PARAMETERS`, `GIT_CONFIG`, `GIT_EXTERNAL_DIFF`, `GIT_DIFF_OPTS` and the `GIT_TRACE*` variables. `GIT_DIR` and `GIT_WORK_TREE` are replaced by Codebase's own (the git directory of the repository); the other location variables (`GIT_INDEX_FILE`, `GIT_COMMON_DIR` and the like) are kept, made absolute, because a hook's staged index is the one scanned;
- replace refs and grafts are not read (`GIT_NO_REPLACE_OBJECTS`, an empty graft file), so no commit is hidden behind another;
- anything gitleaks prints on stderr ends the run with exit code `2`, without repeating it: gitleaks is run to print errors only (git's traces are turned off: every `GIT_TRACE…` variable, and the `trace2` targets of the user's or the system's configuration), and on an error of the git it runs it goes on as if the commits it could not read held nothing. A partial clone (`--filter`) whose remote cannot give a missing object is such a case.

**What the default configuration skips.** The configuration Codebase gives gitleaks extends gitleaks' default configuration, and that one skips some paths in every scope: for instance, with gitleaks 8.30.1, a token in `node_modules/`, `package-lock.json`, `go.sum`, a `*.png` or a `*.bin` file is not reported (observed). A secret in such a file is not found by this command.

A secret found in history is already published once it is pushed: removing it from a later commit does not make it safe. Revoke it, then decide whether to rewrite the history.

## The scanner

The first scanner is [gitleaks](https://github.com/gitleaks/gitleaks), version 8.30.1, the version `.pre-commit-config.yaml` pins. Codebase runs the `gitleaks` of the `PATH`; install it, or the run ends with exit code `2` and says it cannot be found. This is the one adapter built in: a repository's `.codebase/adapters` cannot change it, so that no repository can run the scanner without its protections.

What Codebase gives gitleaks, always:

- **Its own configuration**, the default configuration of gitleaks (its rules, and the paths it skips, above) with no allowlist of the repository, written in a new folder of the system's temporary folder for the run and removed when it ends. The `.gitleaks.toml` of the scanned repository is never read: gitleaks loads it by itself when it is given no configuration, so a repository or a pull request could otherwise exclude itself. A `gitleaks:allow` comment in a file hides nothing either (`--ignore-gitleaks-allow`).
- **An empty ignore file of its own**, written beside the configuration, and the git directory of the repository as the folder to scan, not the work tree. gitleaks reads a `.gitleaksignore` (a list of fingerprints that hides findings) in the folder it scans, whatever it is told, so the scan never runs in the work tree. A `.gitleaksignore` of the repository, staged, untracked or committed, hides nothing, for the staged files, a range and the history. Checked with gitleaks 8.30.1.
- **Redaction** (`--redact=100`), and the report as JSON on stdout. No option that could reach the network is given.

No exclusion of the repository is left: baselines and waivers are not part of this command yet. The paths the default configuration skips are the only exclusion, and they are gitleaks', not the repository's.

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
- `2`: Codebase could not give the result, and stdout is empty even with `--json`; the error is on stderr. It happens with a usage error (no scope, two scopes, a range that is not `<base>..<head>`, an unknown option), a folder that is not in a git repository, a revision that is not a commit, the history of a shallow clone, a scanner that cannot be found or started, does not end with 0 or 1, ends with 1 ("found something") without a finding in its report, passes the timeout or the output limit of [the limits of a run](exit-codes-and-limits.md#limits-of-a-run), prints a report that cannot be read in full, or reports a finding on a file that is not staged, or on a commit that is not in the scope (the report is then refused whole, never read as fewer findings). The limits come from `.codebase/config.toml` when the repository has one, else the defaults, and a repository cannot make the check unusable: for `codebase secrets` the timeout is kept between 300 s (the default) and 3600 s, and the output limit between 32 MiB (the default) and 1024 MiB, whatever the configuration says. A value outside is brought to the nearest bound.

A finding with exit code `1` is an error in the sense of `codebase.diagnostics/v1`: a secret is never a warning.

The summary of a scan of commits (`--range`, `--history`) does not count files: the terminal line has no "files checked", and the JSON document has `"files_unknown": true` with `"files_checked": 0`, which then says nothing. `files_unknown` is an addition within `codebase.diagnostics/v1`: a reader of a document written before it takes `false`. `--staged` counts the staged files and has `"files_unknown": false`.

## Changing the pinned version of gitleaks

The pin is in `.pre-commit-config.yaml`, `.prototools` and `SCANNER_VERSION` in `crates/secrets`. The tests use a stand-in that models what gitleaks 8.30.1 does with a `.gitleaksignore`: it reads it only from the scanned folder and from `--gitleaks-ignore-path`, never from the work tree. A newer gitleaks could read it from elsewhere and hide a secret again with every test green, so a bump of the version includes this check on the real binary, in a scratch repository:

1. Commit nothing; stage a file that holds a secret gitleaks finds (a synthetic one, never a real credential).
2. Write a `.gitleaksignore` at the root with that finding's fingerprint (`gitleaks` prints it with `--verbose`).
3. Run `codebase secrets --staged`, then again with the file untracked and with it committed (`--history`): each must still exit `1`.
4. Run it once more with a `GITLEAKS_*` variable set (for example `GITLEAKS_CONFIG=/nonexistent`): the result must not change, since Codebase clears them.

A version for which one of these exits `0` is not taken.
