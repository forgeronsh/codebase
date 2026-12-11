//! The step of `--fix` that writes: each adapter that got files runs its `fix` on them, and the
//! check that follows is the result.
//!
//! Invariant: a fix writes only files of the selection routed to its adapter. Three things
//! keep it, all before the first byte is written:
//!
//! - every adapter that would run is checked first, so that none runs when one is refused: it
//!   must declare `fix` (and `check`, for the run that follows), be file-scoped (a workspace
//!   fix gets no file list and would rewrite what the selection leaves out), and end its `fix`
//!   with `--`, because the files follow it and a file named like an option must not be read as
//!   one;
//! - a provider can write more than the files it is given: rustfmt follows the `mod`
//!   declarations of a file and formats the modules too. So the check runs first on the routed
//!   files, and a file it would change that is not among them (a module a selected file declares
//!   and the selection leaves out) refuses the whole fix, naming the file. This is the check as
//!   the provider's own check mode sees it, never the provider's word for what it will write
//!   afterwards;
//! - the files go to the provider as the routed list, in batches when the command line passes
//!   the budget of the system, as for a check (decision CB-65).
//!
//! A provider whose check cannot be read (it cannot parse a file) is not fixed: the check that
//! follows records the same failure. A fix that does not end with exit code 0 is recorded as a
//! failed provider and the other adapters still run (decision CB-64).

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hasher};
use std::path::Path;

use codebase_core::adapter::{Adapter, Capability, Scope};
use codebase_core::config::Codebase;
use codebase_core::diagnostics::report::{FailedProvider, reason};
use codebase_core::filetype::FileType;
use codebase_core::routing::route;

use super::{DiagnoseError, check, command_line, provider_failure, scope_of, start};
use crate::batches;
use crate::stderr::stderr_excerpt;
use codebase_core::config::Limits;

/// The end of a provider's options, which a file-scoped `fix` must end with.
const END_OF_OPTIONS: &str = "--";

/// What one adapter will fix: its arguments before the files, and the files routed to it.
struct Planned<'a> {
    adapter: &'a Adapter,
    /// The arguments of the run: `fix`, with the tool's unsafe level added when it was asked for.
    fix_args: Vec<String>,
    /// Whether the files follow the arguments (a file-scoped tool) or the tool takes none, and
    /// reaches the whole workspace.
    scope: Scope,
    files: &'a [String],
}

/// What a fix did: the providers whose fix gave no result, and how many passes it made.
pub(super) struct Fixed {
    pub failed: Vec<FailedProvider>,
    pub passes: u32,
}

/// What `run` is asked: the unsafe level, and how many passes at most.
#[derive(Clone, Copy)]
pub(super) struct Level {
    pub unsafe_fixes: bool,
    /// Whether a workspace tool may fix: it gets no file list, so what it changes outside the
    /// selection is put back and reported, never prevented.
    pub workspace_tools: bool,
    pub max_passes: u32,
}

/// Runs `step` while it says it changed something, at most `max` times, and returns how many
/// times it ran. A step that changes nothing is the last one: the run then knows it is settled.
pub(super) fn repeat<E>(max: u32, mut step: impl FnMut() -> Result<bool, E>) -> Result<u32, E> {
    let mut passes = 0;
    while passes < max {
        passes += 1;
        if !step()? {
            break;
        }
    }
    Ok(passes)
}

/// Fixes the `files` of the selection, routed to their adapters, and returns the providers whose
/// fix gave no result.
///
/// # Errors
/// An adapter that cannot fix only its files, or whose fix would reach a file outside the
/// selection: nothing is written then.
pub(super) fn run(
    root: &Path,
    codebase: &Codebase,
    intention: &str,
    selection: Selection<'_>,
    level: Level,
    limits: Limits,
    budget: usize,
) -> Result<Fixed, DiagnoseError> {
    let files = selection.files;
    let routing = route(codebase, intention, files)?;
    let mut planned = Vec::new();
    for routed in routing.routes() {
        let adapter = codebase
            .adapter(routed.adapter())
            .ok_or_else(|| DiagnoseError::NotLoaded(routed.adapter().to_owned()))?;
        let (fix_args, scope) = accepted(adapter, intention, level)?;
        planned.push(Planned {
            adapter,
            fix_args,
            scope,
            files: routed.files(),
        });
    }
    // Nothing has run yet. A check that gives no result is the check that follows' to report.
    let mut fixable = Vec::new();
    for plan in planned {
        // A file-scoped tool is checked before it writes; a workspace tool cannot be, and is
        // checked after, against the files the selection leaves out.
        let reached = match plan.scope {
            Scope::Files => reaches_only(root, &plan, intention, limits, budget),
            Scope::Workspace => Ok(()),
        };
        match reached {
            Ok(()) => fixable.push(plan),
            Err(DiagnoseError::Provider(_)) => {}
            Err(error) => return Err(error),
        }
    }
    let mut failed = Vec::new();
    let mut passes = 0;
    for plan in &fixable {
        match settle(
            root,
            plan,
            intention,
            selection.left_out,
            level.max_passes,
            limits,
            budget,
        ) {
            Ok(made) => passes = passes.max(made),
            Err(DiagnoseError::Provider(one)) => {
                eprintln!(
                    "codebase: {intention}: {}",
                    DiagnoseError::Provider(one.clone())
                );
                failed.push(one);
            }
            Err(error) => return Err(error),
        }
    }
    Ok(Fixed { failed, passes })
}

/// The files of a run: those the selection holds, and those git lists that it leaves out (a
/// `before` hook narrowed it), which no fix may change.
#[derive(Clone, Copy)]
pub(super) struct Selection<'a> {
    pub files: &'a [String],
    pub left_out: &'a [String],
}

/// What a file holds, as a number: two readings of a file differ only if it changed.
fn digest(root: &Path, file: &str) -> Option<u64> {
    let bytes = std::fs::read(root.join(file)).ok()?;
    let mut hasher = DefaultHasher::new();
    hasher.write(&bytes);
    Some(hasher.finish())
}

fn digests(root: &Path, files: &[String]) -> BTreeMap<String, Option<u64>> {
    files
        .iter()
        .map(|file| (file.clone(), digest(root, file)))
        .collect()
}

/// Fixes with one adapter until a pass changes none of its files, at most `max` times, and
/// returns how many passes it made.
fn settle(
    root: &Path,
    plan: &Planned<'_>,
    intention: &str,
    left_out: &[String],
    max: u32,
    limits: Limits,
    budget: usize,
) -> Result<u32, DiagnoseError> {
    // What a workspace tool could reach and must not change, as it is before the first pass.
    let guard = match plan.scope {
        Scope::Workspace => Guard::take(root, plan, intention, left_out),
        Scope::Files => Guard::default(),
    };
    repeat(max, || {
        let before = digests(root, plan.files);
        fix_once(root, plan, limits, budget)?;
        if let Some(file) = guard.restore(root) {
            return Err(DiagnoseError::FixReached {
                adapter: plan.adapter.name().to_owned(),
                file,
            });
        }
        Ok(before != digests(root, plan.files))
    })
}

/// What a workspace tool's fix must leave as it found it: every file of the adapter's languages
/// that is not in the selection, whether git lists it or not (a generated file git ignores is
/// still somebody's), and every file git lists that a hook left out, whatever its type. Files
/// are kept by their bytes and links by their target, and nothing is followed.
#[derive(Default)]
struct Guard {
    files: BTreeMap<String, Vec<u8>>,
    links: BTreeMap<String, std::path::PathBuf>,
    /// Every file that was there before the pass, the selection's included: a file in this set
    /// is never the tool's creation, so it is never removed.
    present: BTreeSet<String>,
}

impl Guard {
    fn take(root: &Path, plan: &Planned<'_>, intention: &str, left_out: &[String]) -> Self {
        let own: BTreeSet<&str> = plan.files.iter().map(String::as_str).collect();
        let languages: BTreeSet<FileType> = plan
            .adapter
            .intention(intention)
            .map(|served| served.languages().collect())
            .unwrap_or_default();
        let mut guard = Self::default();
        for file in left_out {
            guard.keep(root, file);
        }
        let mut found = Vec::new();
        walk(root, root, &mut found);
        for file in found {
            guard.present.insert(file.clone());
            let covered = FileType::of_path(&file).is_some_and(|kind| languages.contains(&kind));
            if covered && !own.contains(file.as_str()) {
                guard.keep(root, &file);
            }
        }
        guard
    }

    fn keep(&mut self, root: &Path, file: &str) {
        let path = root.join(file);
        if let Ok(target) = std::fs::read_link(&path) {
            self.links.insert(file.to_owned(), target);
        } else if let Ok(bytes) = std::fs::read(&path) {
            self.files.insert(file.to_owned(), bytes);
        }
    }

    /// Puts back what the tool changed (files, links) and removes what it created among the files
    /// the guard covers, and names every path it touched.
    fn restore(&self, root: &Path) -> Option<String> {
        let mut all: BTreeSet<String> = BTreeSet::new();
        let mut touched = |file: &str| {
            all.insert(file.to_owned());
        };
        for (file, bytes) in &self.files {
            let path = root.join(file);
            let unchanged = std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file())
                && std::fs::read(&path).ok().as_ref() == Some(bytes);
            if !unchanged {
                // A write that fails leaves the file as the tool made it: the error names it.
                std::fs::remove_file(&path).ok();
                std::fs::write(&path, bytes).ok();
                touched(file);
            }
        }
        for (file, target) in &self.links {
            let path = root.join(file);
            if std::fs::read_link(&path).ok().as_ref() != Some(target) {
                std::fs::remove_file(&path).ok();
                restore_link(target, &path);
                touched(file);
            }
        }
        // A file of the guarded kinds that was not there before is the tool's own creation.
        let mut now = Vec::new();
        walk(root, root, &mut now);
        for file in now {
            if !self.present.contains(&file) && self.covers(&file) {
                std::fs::remove_file(root.join(&file)).ok();
                touched(&file);
            }
        }
        if all.is_empty() {
            None
        } else {
            Some(all.into_iter().collect::<Vec<_>>().join("`, `"))
        }
    }

    /// Whether the guard watches the kind of this file: those it took, by type.
    ///
    /// Only a file that was not there before the pass is asked: see `present`.
    fn covers(&self, file: &str) -> bool {
        let kind = FileType::of_path(file);
        kind.is_some()
            && self
                .files
                .keys()
                .chain(self.links.keys())
                .any(|kept| FileType::of_path(kept) == kind)
    }
}

#[cfg(unix)]
fn restore_link(target: &Path, path: &Path) {
    std::os::unix::fs::symlink(target, path).ok();
}

#[cfg(not(unix))]
fn restore_link(_target: &Path, _path: &Path) {}

/// Every file under `folder`, as paths relative to `root` with `/`, links included and not
/// followed, `.git` left out.
fn walk(root: &Path, folder: &Path, found: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            // `.git` is not the repository's files, and the `target` folder at the root is
            // where the build writes: its generated sources are not the tool's creations, and
            // reading them every pass costs more than it guards.
            let build_folder = folder == root && entry.file_name() == "target";
            if entry.file_name() != ".git" && !build_folder {
                walk(root, &path, found);
            }
        } else if let Ok(relative) = path.strip_prefix(root) {
            let parts: Vec<String> = relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            found.push(parts.join("/"));
        }
    }
}

/// The arguments of the fix of an adapter that can fix and be checked after, with the tool's
/// unsafe level added when it was asked for, and its scope; or why it cannot.
///
/// A file-scoped tool ends its `fix` with `--` and gets its files after it; the unsafe level goes
/// before that `--`. A workspace tool gets no file list: the files of the selection it reaches
/// are the selection's, and those it must not reach are put back (see [`settle`]).
fn accepted(
    adapter: &Adapter,
    intention: &str,
    level: Level,
) -> Result<(Vec<String>, Scope), DiagnoseError> {
    let granted = adapter.require(intention, &[Capability::Check, Capability::Fix])?;
    let scope = scope_of(adapter, intention).unwrap_or(Scope::Workspace);
    if scope == Scope::Workspace && !level.workspace_tools {
        return Err(DiagnoseError::FixNotLimited {
            adapter: adapter.name().to_owned(),
            intention: intention.to_owned(),
        });
    }
    // `require` granted `fix`, so its arguments are there.
    let fix = granted.fix_args().unwrap_or_default();
    let more = if level.unsafe_fixes {
        granted
            .unsafe_fix_args()
            .ok_or_else(|| DiagnoseError::NoUnsafeLevel {
                adapter: adapter.name().to_owned(),
            })?
    } else {
        &[]
    };
    let mut args: Vec<String> = fix.to_vec();
    if scope == Scope::Files {
        if args.last().map(String::as_str) != Some(END_OF_OPTIONS) {
            return Err(DiagnoseError::FixArguments {
                adapter: adapter.name().to_owned(),
            });
        }
        args.pop();
        args.extend(more.iter().cloned());
        args.push(END_OF_OPTIONS.to_owned());
    } else {
        args.extend(more.iter().cloned());
    }
    Ok((args, scope))
}

/// Checks the routed files and refuses when the provider would change a file that is not one of
/// them.
fn reaches_only(
    root: &Path,
    plan: &Planned<'_>,
    intention: &str,
    limits: Limits,
    budget: usize,
) -> Result<(), DiagnoseError> {
    let own: BTreeSet<&str> = plan.files.iter().map(String::as_str).collect();
    let checked = check(root, plan.adapter, intention, plan.files, limits, budget)?;
    let outside = checked
        .diagnostics
        .iter()
        .filter_map(|diagnostic| diagnostic.location.as_ref())
        .map(|location| location.path.as_str())
        .find(|path| !own.contains(path));
    match outside {
        Some(file) => Err(DiagnoseError::FixOutside {
            adapter: plan.adapter.name().to_owned(),
            file: file.to_owned(),
        }),
        None => Ok(()),
    }
}

/// Runs the fix of one adapter on its files, once or in batches, stopping at the first batch
/// that fails.
fn fix_once(
    root: &Path,
    plan: &Planned<'_>,
    limits: Limits,
    budget: usize,
) -> Result<(), DiagnoseError> {
    let adapter = plan.adapter;
    if plan.scope == Scope::Workspace {
        return run_batch(root, adapter, &plan.fix_args, limits);
    }
    let fixed = batches::fixed_cost(adapter.executable(), &plan.fix_args);
    let batches = batches::split(fixed, plan.files, budget).map_err(|too_long| {
        provider_failure(
            adapter,
            &command_line(adapter.executable(), &plan.fix_args),
            reason::START,
            format!(
                "cannot be started: the path `{}` alone makes a command line of {} bytes, past \
                 the budget of {budget} bytes, so no batch of files can hold it",
                too_long.file, too_long.cost
            ),
        )
    })?;
    for batch in batches {
        let args: Vec<String> = plan
            .fix_args
            .iter()
            .map(String::as_str)
            .chain(batch)
            .map(str::to_owned)
            .collect();
        run_batch(root, adapter, &args, limits)?;
    }
    Ok(())
}

/// Runs the fix of `adapter` once with `args`, and fails unless it ends with exit code 0.
fn run_batch(
    root: &Path,
    adapter: &Adapter,
    args: &[String],
    limits: Limits,
) -> Result<(), DiagnoseError> {
    let command = command_line(adapter.executable(), args);
    let output = start(root, adapter, args, &command, limits)?;
    if output.code != Some(0) {
        let how = output.code.map_or_else(
            || "was ended by a signal".to_owned(),
            |code| format!("ended with exit code {code}"),
        );
        return Err(provider_failure(
            adapter,
            &command,
            reason::EXIT_CODE,
            format!("{how}{}", stderr_excerpt(&output.stderr)),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A step that changes files for its first `changing` runs, then nothing.
    fn passes(max: u32, changing: u32) -> u32 {
        let mut runs = 0;
        repeat::<()>(max, || {
            runs += 1;
            Ok(runs <= changing)
        })
        .unwrap()
    }

    #[test]
    fn a_pass_that_changes_nothing_is_the_last_one() {
        assert_eq!(passes(5, 0), 1);
    }

    #[test]
    fn the_fix_is_repeated_while_a_pass_changes_files_and_counts_the_pass_that_settles() {
        assert_eq!(passes(5, 1), 2);
        assert_eq!(passes(5, 2), 3);
    }

    #[test]
    fn a_tool_that_never_settles_is_stopped_at_the_fixed_number_of_passes() {
        assert_eq!(passes(5, 100), 5);
        assert_eq!(passes(1, 100), 1);
    }

    #[test]
    fn a_failing_pass_ends_the_repetition_with_its_error() {
        let mut runs = 0;
        let result = repeat(5, || {
            runs += 1;
            if runs == 2 { Err("failed") } else { Ok(true) }
        });
        assert_eq!(result, Err("failed"));
        assert_eq!(runs, 2);
    }
}
