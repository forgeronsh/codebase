# Git hooks

`codebase githooks` installs Codebase's own git hooks. They are not the [hooks](hooks.md) of an intention (`.codebase/hooks`): those run around `codebase lint`, these are the files git itself runs at `git commit`.

## Install and uninstall

```bash
codebase githooks install     # a dispatcher for pre-commit and commit-msg
codebase githooks uninstall   # removes them, and gives back the hooks that were there
```

Run them anywhere in a working tree. The dispatchers are written where git reads hooks: the folder `core.hooksPath` names (a relative path starts at the top of the working tree), otherwise the `hooks` folder of the repository's common git folder, which every linked worktree of the repository shares. The command prints that folder, then one line per hook. Both commands return `0` when they did what was asked, `2` when they could not (not in a working tree, an unknown option, a conflict described below). A conflict is found before anything is written, for both hooks; a file that cannot be written, found in the middle of the install, stops it there, and the hook it was working on is put back as it was.

A dispatcher is a short shell script that runs `codebase githooks run <hook>`, then the hook that was there before, if any. The commit is refused when either fails, and the existing hook runs even when Codebase's step failed. `codebase` must be on the `PATH` of git; without it the dispatcher says so and refuses the commit, and `codebase githooks uninstall` removes it.

## What each hook runs

| Hook | Runs | Refuses the commit when |
| --- | --- | --- |
| `pre-commit` | [`codebase secrets --staged`](secrets.md) | a secret is staged (exit `1`), or the scan has no result (exit `2`) |
| `commit-msg` | [`codebase commit-msg FILE`](commit-msg.md), with the message file git gives | commitlint refuses the message (exit `1`), or there is no verdict (exit `2`) |

The output is the one of those commands, and a refused commit ends with `codebase: <hook> hook: the commit is refused`. Neither shows a secret's value or a hash of it.

**A hook that cannot run its check refuses the commit; it never lets it through in silence.** Codebase missing from the `PATH` of git, gitleaks or commitlint missing, a scanner or commitlint that crashes, does not end within the [timeout](exit-codes-and-limits.md#limits-of-a-run) or prints what cannot be read, an unreadable message file: each ends the hook with a code other than `0`, and git then makes no commit. `git commit --no-verify` skips the hooks, as it does for any git hook; the CI is where that is caught. This repository's CI job `commit-checks` runs `codebase secrets --range` and `codebase commit-msg --range` on the commits of every pull request, so a skipped hook is refused there too; it prints no secret's value.

- The index scanned at `pre-commit` is the one the commit will take: with `git commit -a` or `git commit -- path`, the index git made for that commit, not the one in `.git/index`.
- The scanner finds the staged files whatever tells git where the work tree is (`GIT_WORK_TREE`, `GIT_DIR`, `git --work-tree`, `core.worktree`, a linked worktree, a separate git directory): Codebase gives it the location of the repository itself, never the caller's.
- Git runs no `pre-commit` hook for a `cherry-pick`, for the commits a `rebase` replays, or for a clean `merge --no-ff`, so a secret that arrives that way is not scanned at commit time. The CI is where they are caught.
- With nothing staged (an empty commit), there is nothing to scan: the scanner is not run and its absence refuses nothing. The message is checked all the same, so commitlint must be found.
- Both checks need their tool where git runs the hook: `gitleaks` on the `PATH`, and commitlint in `node_modules/.bin` of the repository (or on the `PATH`). A graphical git client may give the hook a shorter `PATH` than your shell does, and a linked worktree has its own `node_modules`: commitlint is not looked for in the main one.
- Each hook starts `codebase`, and `commit-msg` starts commitlint (Node) once per commit: measured on a Linux machine with gitleaks 8.30.1 and commitlint 21.3.0, an empty commit takes about 230 ms with the hooks instead of 4 ms without, and a commit of one file about 590 ms, of which gitleaks is about 360 ms. Codebase itself adds about 12 ms.

## An existing hook is kept

Installing never deletes or overwrites a hook. A `pre-commit` or `commit-msg` that is not Codebase's is moved, as it is, to `pre-commit.codebase-chained` or `commit-msg.codebase-chained` in the same folder, and the dispatcher runs it with the arguments git gave (the message file, for `commit-msg`). Git ignores a hook that is not executable, and so does the dispatcher. A hook that finds its work from its own name or its place (husky does) runs as it did before: when it is a shell script, the dispatcher starts it with `$0` set to the path git gave the hook, so the name and the folder it sees are the original ones; a hook of another kind (Python, Node, no shebang) is run as the file it is, under its new name, and the install prints a line when that is the case. A bash hook runs through `sh -c`: its `BASH_SOURCE` is unset and `$0` is the dispatcher's path, not its own file (a hook that reads its own text through `$0` reads the dispatcher), and the install says so. A shell hook larger than 100 KB runs as the file it is too, since a script is one argument of `sh -c` and the system refuses one past 128 KiB on Linux.

- Installing again changes nothing: one dispatcher, the hook chained once. A dispatcher from another version of Codebase is rewritten.
- Uninstalling moves the chained hook back over the dispatcher: the same bytes and mode, and the same link if it was a link. A dispatcher with nothing chained is removed.
- If another tool wrote its own hook over the dispatcher, uninstalling leaves it and the chained hook as they are, and says so. Installing then refuses, since it would have to overwrite the chained hook: move one of the two files away first.
- Where a folder stands in the place of a hook, or of the chained hook (`pre-commit.codebase-chained`), the install refuses and names it.
- While it chains a hook, the install links the old hook to its new name before the dispatcher replaces it in one rename, so the hook is never missing from the folder, whatever stops the install (a file system that cannot link falls back to a rename).
- When `core.hooksPath` comes from the global or system git configuration, the install says that the hooks folder is shared by every repository that uses it: a repository where `codebase` is not on the `PATH` has every commit refused.

A tool that rewrites the hooks folder (`pre-commit install`, husky) replaces the dispatcher; install again after it. Hooks other than `pre-commit` and `commit-msg` are never touched.
