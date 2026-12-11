//! `codebase format --check`: runs the providers of the repository's format adapters on the
//! files that `.codebase/` routes to them, and reports each file a provider would change.
//!
//! It is the run of `codebase lint` ([`crate::lint`]) on the `format` intention: the same
//! selection, routing, batches, limits, hooks, result and exit codes (0 when no file would
//! change, 1 when one would, 2 when Codebase could not give the full result). A format finding
//! is a file, with the line of its first change; the provider's own severity is not read, and
//! the reader of its output gives the finding the severity that fails a check (CB-35).
//! Formatting the files is not part of this command yet, so `--check` is required: without it
//! nothing runs, rather than a command that looks like it formats.

use std::process::ExitCode;

use crate::lint::{self, Kind};

/// `codebase format --check`.
const FORMAT: Kind = Kind {
    intention: "format",
    command: "codebase format --check",
};

/// The exit code when Codebase could not give a result.
const NO_RESULT: u8 = 2;

/// Runs `codebase format` with the arguments after `format`.
pub fn run(args: &[String]) -> ExitCode {
    let check = args.iter().any(|arg| arg == "--check");
    if !check {
        eprintln!(
            "codebase: format: only `codebase format --check` exists: it reports the files the \
             provider would change and changes none"
        );
        return ExitCode::from(NO_RESULT);
    }
    let rest: Vec<String> = args
        .iter()
        .filter(|arg| arg.as_str() != "--check")
        .cloned()
        .collect();
    lint::run_kind(FORMAT, &rest)
}
