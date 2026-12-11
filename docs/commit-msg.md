# `codebase commit-msg`

`codebase commit-msg FILE` gives [commitlint](https://commitlint.js.org)'s verdict on the commit message in `FILE`, the file git's commit-msg hook receives. Codebase builds no checker of Conventional Commits: it runs commitlint, and tells you what commitlint says, naming the rule and the text so that you, or an agent, can fix the message.

```console
$ codebase commit-msg .git/COMMIT_EDITMSG
codebase: commit message refused by commitlint (2 errors)
  error type-case: type must be lower-case
  error type-enum: type must be one of [build, chore, ci, docs, feat, fix, perf, refactor, revert, style, test]
the message:
  Feat: add parser
```

## A range of commits

`codebase commit-msg --range BASE..HEAD` does the same for the message of every commit of a range, which is what a pull request needs in CI: the commits of the pull request are the range from the branch it targets to its head. `BASE..HEAD` is any range `git rev-list` takes (`origin/main..HEAD`, `3f2a9c1..HEAD`, `main...HEAD`), and has to be a range: a single revision would be the whole history, and is refused.

```console
$ codebase commit-msg --range origin/main..HEAD
codebase: commit 3f2a9c1 refused by commitlint (2 errors)
  error type-case: type must be lower-case
  error type-enum: type must be one of [build, chore, ci, docs, feat, fix, perf, refactor, revert, style, test]
the message:
  Feat: add parser
codebase: 4 commits checked, 1 refused, 0 without a verdict
```

Each commit's message is checked on its own, oldest first, as `FILE` would be, so a failure names the commit to reword by its short hash, and every commit that fails is named, not only the first. Merge commits are not checked. The rules, the search for commitlint and the files Codebase gives it are those of the file form, described below. The range has to be in the repository the command runs in: with a shallow clone, fetch enough history for `BASE` to exist.

A range gives the exit code of its worst commit, a refusal first:

- `0`: every message was accepted, or the range holds no commit to check (stderr says so: a base that is also the head is worth a second look).
- `1`: at least one message is refused. A commit without a verdict is named in the same run.
- `2`: no message is refused, and at least one has no verdict, or the range itself has none: `git` cannot list it, or the arguments are not exactly `--range BASE..HEAD`. A range is never accepted past a commit that was not checked. When commitlint cannot be found or started, or passes a limit, the range stops at that commit and says how many commits were left.

The stdout of the command is always empty.

## What you install

Codebase installs neither Node nor commitlint. The repository does, in its `package.json` (this one pins `@commitlint/cli` and `@commitlint/config-conventional` at exact versions, 21.3.0, the version the command is tested against). The command runs `node_modules/.bin/commitlint`, looked for from the current folder up to the top level of the repository (the folder that holds `.git`), never above it, or else `commitlint` on the `PATH`. Run it from the repository, as a git hook does: commitlint reads the message through git.

## Which rules

Always [config-conventional](https://github.com/conventional-changelog/commitlint/tree/master/%40commitlint/config-conventional), as it is. Codebase writes that configuration, and a formatter that prints commitlint's report as JSON, to a private folder of the temporary files for the run, and names the configuration with `--config`. commitlint then loads that file alone: a commitlint configuration of the repository (`commitlint.config.js`, `.commitlintrc`, a `commitlint` key in `package.json`) changes no verdict. As commitlint does by default, a message that starts with `Merge`, `fixup!`, `squash!` or `Revert "` is accepted. A message that holds only a comment line is accepted too: commitlint drops the lines git drops, finds nothing left and has no complaint, and git commits such a message given with `-m`. Types and scopes are not configurable.

## Exit codes

- `0`: commitlint accepts the message. Its warnings, if any, are on stderr.
- `1`: commitlint refuses it. stderr names each rule that failed, what commitlint says about it, and the message.
- `2`: there is no verdict. stdout is empty and stderr says why. A message is never accepted without one. The cases are:
  - `FILE` is missing, cannot be read, is larger than 1 MiB or is not UTF-8;
  - commitlint cannot be found or started;
  - commitlint passes the timeout or the output limit (`[limits]` of `.codebase/config.toml`, 300 s and 32 MiB without it: see [Exit codes and limits of a run](exit-codes-and-limits.md)), and is stopped;
  - commitlint does not end with 0 or 1, or ends with 1 without printing a report (as it does when it cannot find its configuration, a package or the message file): stderr shows what it said;
  - what it prints cannot be read in full, or contradicts its exit code;
  - it lints no message: commitlint says nothing about an empty message file, and Codebase does not take that for an acceptance;
  - the arguments are not exactly one file, or `.codebase/config.toml` cannot be read.

The stdout of the command is always empty.
