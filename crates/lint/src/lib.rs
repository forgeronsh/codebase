//! The lint intention: `codebase lint` runs the providers of the repository's lint adapters
//! and gives what they found, in one result. The run is the runtime's
//! ([`codebase_runtime::diagnose`]); what is the intention's own is its name.

use codebase_runtime::diagnose::{self, DiagnoseError, Diagnosed, Kind, Scope};

/// `codebase lint`.
pub const LINT: Kind = Kind {
    intention: "lint",
    command: "codebase lint",
    central_rules: true,
    sarif: true,
    changed: false,
    unsafe_fixes: true,
    workspace_fix: true,
    max_passes: diagnose::MAX_FIX_PASSES,
};

/// Runs `codebase lint` with the arguments after `lint` (`--fix` fixes first, see
/// [`diagnose::fix`]); `version` is the one the result names.
///
/// # Errors
/// Why there is no result to give.
pub fn run(args: &[String], version: &str) -> Result<Diagnosed, DiagnoseError> {
    if args.iter().any(|arg| arg == "--fix") {
        let rest: Vec<String> = args.iter().filter(|arg| *arg != "--fix").cloned().collect();
        return diagnose::fix(LINT, Scope::Repository, &rest, version);
    }
    diagnose::run(LINT, Scope::Repository, args, version)
}
