//! `codebase format`: runs the providers of the repository's format adapters on the files that
//! `.codebase/` routes to them.
//!
//! `--check` reports each file a provider would change and changes none. It is the run of
//! `codebase lint` on the `format` intention: the same selection, routing, batches, limits,
//! hooks, result and exit codes (0 when no file would change, 1 when one would, 2 when Codebase
//! could not give the full result), all in [`codebase_runtime::diagnose`]. A format finding is a
//! file, with the line of its first change; the provider's own severity is not read, and the
//! reader of its output gives the finding the severity that fails a check (CB-35).
//!
//! `--staged` narrows either to the files staged in git (see [`codebase_runtime::staged`]): the
//! selection is the staged files, and a staged file that also has unstaged changes is run on its
//! staged content, its unstaged part set aside meanwhile and put back after. A fix is staged
//! again, and nothing else is ever staged.
//!
//! `--fix` has each provider rewrite the files routed to it, then checks again and reports what
//! is still not formatted, so that the exit code says whether the repository is now formatted.
//! It writes only files of the selection (see [`codebase_runtime::diagnose::fix`]). A mode is
//! required, and only one: without one, or with both, nothing runs, rather than a command that
//! may format when it was asked to look.

use codebase_runtime::diagnose::{self, DiagnoseError, Diagnosed, Kind, Scope};

/// `codebase format --check`.
const CHECK: Kind = Kind {
    intention: "format",
    command: "codebase format --check",
    central_rules: false,
    sarif: false,
    changed: true,
    unsafe_fixes: false,
    workspace_fix: false,
    max_passes: 1,
};

/// `codebase format --fix`.
const FIX: Kind = Kind {
    intention: "format",
    command: "codebase format --fix",
    central_rules: false,
    sarif: false,
    changed: true,
    unsafe_fixes: false,
    workspace_fix: false,
    max_passes: 1,
};

/// The intention's name, for a message.
pub const INTENTION: &str = CHECK.intention;

/// Why `codebase format` gives no result.
#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    #[error(
        "`codebase format` needs a mode: `--check` reports the files the provider would change \
         and changes none, `--fix` formats them"
    )]
    ModeRequired,
    #[error("`--check` and `--fix` cannot be given together: `--check` changes no file")]
    ModesTogether,
    #[error(transparent)]
    Run(#[from] DiagnoseError),
}

/// Runs `codebase format` with the arguments after `format`; `version` is the one the result
/// names.
///
/// # Errors
/// The mode is missing or given twice, or why there is no result to give.
pub fn run(args: &[String], version: &str) -> Result<Diagnosed, FormatError> {
    let has = |option: &str| args.iter().any(|arg| arg == option);
    let (check, fix) = (has("--check"), has("--fix"));
    let scope = if has("--staged") {
        Scope::Staged
    } else {
        Scope::Repository
    };
    let rest: Vec<String> = args
        .iter()
        .filter(|arg| !matches!(arg.as_str(), "--check" | "--fix" | "--staged"))
        .cloned()
        .collect();
    match (check, fix) {
        (false, false) => Err(FormatError::ModeRequired),
        (true, true) => Err(FormatError::ModesTogether),
        (true, false) => Ok(diagnose::run(CHECK, scope, &rest, version)?),
        (false, true) => Ok(diagnose::fix(FIX, scope, &rest, version)?),
    }
}
