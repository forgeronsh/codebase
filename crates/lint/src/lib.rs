//! The lint intention: `codebase lint` runs the providers of the repository's lint adapters
//! and gives what they found, in one result. The run is the runtime's
//! ([`codebase_runtime::diagnose`]); what is the intention's own is its name.

use codebase_runtime::diagnose::{self, DiagnoseError, Diagnosed, Kind};

/// `codebase lint`.
pub const LINT: Kind = Kind {
    intention: "lint",
    command: "codebase lint",
    central_rules: true,
    sarif: true,
    changed: false,
};

/// Runs `codebase lint` with the arguments after `lint`; `version` is the one the result names.
///
/// # Errors
/// Why there is no result to give.
pub fn run(args: &[String], version: &str) -> Result<Diagnosed, DiagnoseError> {
    diagnose::run(LINT, args, version)
}
