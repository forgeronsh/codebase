# Git hooks

`codebase githooks` installs Codebase's own git hooks. They are not the [hooks](hooks.md) of an intention (`.codebase/hooks`): those run around `codebase lint`, these are the files git itself runs at `git commit`.

## Install and uninstall

```bash
codebase githooks install     # a dispatcher for pre-commit and commit-msg
codebase githooks uninstall   # removes them, and gives back the hooks that were there
```

Run them anywhere in a working tree. The dispatchers are written where git reads hooks: the folder `core.hooksPath` names (a relative path starts at the top of the working tree), otherwise the `hooks` folder of the repository's common git folder, which every linked worktree of the repository shares. The command prints that folder, then one line per hook. Both commands return `0` when they did what was asked, `2` when they could not (not in a working tree, an unknown option, a conflict described below); nothing is changed then.

A dispatcher is a short shell script that runs `codebase githooks run <hook>`, then the hook that was there before, if any. The commit is refused when either fails, and the existing hook runs even when Codebase's step failed. `codebase` must be on the `PATH` of git; without it the dispatcher says so and refuses the commit, and `codebase githooks uninstall` removes it. For now `codebase githooks run` checks nothing: what the hooks run comes with a later version.

## An existing hook is kept

Installing never deletes or overwrites a hook. A `pre-commit` or `commit-msg` that is not Codebase's is moved, as it is, to `pre-commit.codebase-chained` or `commit-msg.codebase-chained` in the same folder, and the dispatcher runs it with the arguments git gave (the message file, for `commit-msg`). Git ignores a hook that is not executable, and so does the dispatcher.

- Installing again changes nothing: one dispatcher, the hook chained once. A dispatcher from another version of Codebase is rewritten.
- Uninstalling moves the chained hook back over the dispatcher: the same bytes and mode, and the same link if it was a link. A dispatcher with nothing chained is removed.
- If another tool wrote its own hook over the dispatcher, uninstalling leaves it and the chained hook as they are, and says so. Installing then refuses, since it would have to overwrite the chained hook: move one of the two files away first.
- Where a folder stands in the place of a hook, the install refuses.

A tool that rewrites the hooks folder (`pre-commit install`, husky) replaces the dispatcher; install again after it. Hooks other than `pre-commit` and `commit-msg` are never touched.
