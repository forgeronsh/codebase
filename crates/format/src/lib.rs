//! `codebase format --check`: runs the providers of the repository's format adapters on the
//! files that `.codebase/` routes to them, and reports each file a provider would change.
//!
//! It is the run of `codebase lint` on the `format` intention: the same selection, routing,
//! batches, limits, hooks, result and exit codes (0 when no file would change, 1 when one would,
//! 2 when Codebase could not give the full result), all in [`codebase_runtime::diagnose`]. A
//! format finding is a file, with the line of its first change; the provider's own severity is
//! not read, and the reader of its output gives the finding the severity that fails a check
//! (CB-35). Formatting the files is not part of this command yet, so `--check` is required:
//! without it nothing runs, rather than a command that looks like it formats.

use codebase_runtime::diagnose::{self, DiagnoseError, Diagnosed, Kind};

/// `codebase format --check`.
const FORMAT: Kind = Kind {
    intention: "format",
    command: "codebase format --check",
};

/// The intention's name, for a message.
pub const INTENTION: &str = FORMAT.intention;

/// Why `codebase format` gives no result.
#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    #[error(
        "only `codebase format --check` exists: it reports the files the provider would change \
         and changes none"
    )]
    CheckRequired,
    #[error(transparent)]
    Run(#[from] DiagnoseError),
}

/// Runs `codebase format` with the arguments after `format`; `version` is the one the result
/// names.
///
/// # Errors
/// `--check` is missing, or why there is no result to give.
pub fn run(args: &[String], version: &str) -> Result<Diagnosed, FormatError> {
    if !args.iter().any(|arg| arg == "--check") {
        return Err(FormatError::CheckRequired);
    }
    let rest: Vec<String> = args
        .iter()
        .filter(|arg| arg.as_str() != "--check")
        .cloned()
        .collect();
    Ok(diagnose::run(FORMAT, &rest, version)?)
}
