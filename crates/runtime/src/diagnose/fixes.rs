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

use std::collections::BTreeSet;
use std::path::Path;

use codebase_core::adapter::{Adapter, Capability, Scope};
use codebase_core::config::Codebase;
use codebase_core::diagnostics::report::{FailedProvider, reason};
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
    fix_args: &'a [String],
    files: &'a [String],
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
    files: &[String],
    limits: Limits,
    budget: usize,
) -> Result<Vec<FailedProvider>, DiagnoseError> {
    let routing = route(codebase, intention, files)?;
    let mut planned = Vec::new();
    for routed in routing.routes() {
        let adapter = codebase
            .adapter(routed.adapter())
            .ok_or_else(|| DiagnoseError::NotLoaded(routed.adapter().to_owned()))?;
        let fix_args = accepted(adapter, intention)?;
        planned.push(Planned {
            adapter,
            fix_args,
            files: routed.files(),
        });
    }
    // Nothing has run yet. A check that gives no result is the check that follows' to report.
    let mut fixable = Vec::new();
    for plan in planned {
        match reaches_only(root, &plan, intention, limits, budget) {
            Ok(()) => fixable.push(plan),
            Err(DiagnoseError::Provider(_)) => {}
            Err(error) => return Err(error),
        }
    }
    let mut failed = Vec::new();
    for plan in &fixable {
        match fix_once(root, plan, limits, budget) {
            Ok(()) => {}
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
    Ok(failed)
}

/// The `fix` arguments of an adapter that can fix its files and be checked after, or why it
/// cannot.
fn accepted<'a>(adapter: &'a Adapter, intention: &str) -> Result<&'a [String], DiagnoseError> {
    let granted = adapter.require(intention, &[Capability::Check, Capability::Fix])?;
    if scope_of(adapter, intention) != Some(Scope::Files) {
        return Err(DiagnoseError::FixNotLimited {
            adapter: adapter.name().to_owned(),
            intention: intention.to_owned(),
        });
    }
    // `require` granted `fix`, so its arguments are there.
    let args = granted.fix_args().unwrap_or_default();
    if args.last().map(String::as_str) != Some(END_OF_OPTIONS) {
        return Err(DiagnoseError::FixArguments {
            adapter: adapter.name().to_owned(),
        });
    }
    Ok(args)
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
    let fixed = batches::fixed_cost(adapter.executable(), plan.fix_args);
    let batches = batches::split(fixed, plan.files, budget).map_err(|too_long| {
        provider_failure(
            adapter,
            &command_line(adapter.executable(), plan.fix_args),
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
        let command = command_line(adapter.executable(), &args);
        let output = start(root, adapter, &args, &command, limits)?;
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
    }
    Ok(())
}
