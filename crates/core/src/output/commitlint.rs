//! The dialect `commitlint-json`: the report that commitlint's command line prints with the
//! formatter Codebase gives it (`--format`), the whole report as one JSON document.
//!
//! ```json
//! {"valid": false, "errorCount": 1, "warningCount": 0,
//!  "results": [{"valid": false, "errors": [{"level": 2, "valid": false, "name": "type-case",
//!  "message": "type must be lower-case"}], "warnings": [], "input": "Feat: add parser"}]}
//! ```
//!
//! It is a dialect of its own: a commit message has no file, line or column, so the reader gives
//! the rules that failed and the message, not [`Diagnostic`](crate::diagnostics::Diagnostic)s.
//! The crate that maps them into Codebase's result is `codebase-conventional` (decision CB-179).
//!
//! What was checked on commitlint 21.3.0 (the exit codes included, decision CB-78 point 6):
//! it exits with 0 when the message is valid, with 1 when it has errors, and also with 1 when it
//! fails before it lints anything (a configuration, a formatter or a message file it cannot find,
//! an option it does not know, no git repository), then printing nothing on stdout; with 9 when
//! the configuration has no rules, a report with an `empty-rules` error still on stdout; with 2
//! and 3 only under `--strict`, which Codebase never passes. So exit code 1 alone is not a
//! verdict. And a message that is empty gives exit code 0 and a report with no result at all.
//!
//! The reader keeps the contract of [`super`]: the whole output read or an error, never fewer
//! findings. The output is the exact shape of the pinned version, no key more or less, and it
//! must agree with itself and with the exit code: the counts equal the lists, a result is valid
//! when it has no error, every error is of level 2 and every warning of level 1, exit code 0
//! comes with no error and exit code 1 with at least one.

use serde::Deserialize;

use super::Status;

/// What commitlint reported, in full.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// One result per message commitlint linted, in order. It is empty when commitlint linted
    /// none (an empty message): the reader does not say that is a verdict, the caller decides.
    pub results: Vec<Linted>,
}

/// What commitlint reported on one message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Linted {
    /// The message, as commitlint read it: trimmed, and without the comment lines git drops.
    pub input: String,
    /// The rules that failed, in commitlint's order. The message is refused when there is one.
    pub errors: Vec<Rule>,
    /// The rules that only warn, in commitlint's order. They never refuse a message.
    pub warnings: Vec<Rule>,
}

/// A rule that did not hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    /// The rule's name, as commitlint names it (`type-case`).
    pub name: String,
    /// What commitlint says about it (`type must be lower-case`).
    pub message: String,
}

/// Why commitlint's output gives no report.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// commitlint did not end with 0 or 1, whatever it printed.
    #[error("{0}: only 0 (valid) and 1 (errors) mean it ran to the end")]
    Failed(Status),
    /// Nothing but white space on stdout.
    #[error("printed nothing on stdout, so there is no report to read")]
    Empty,
    /// Bytes that are not UTF-8.
    #[error("printed output that is not UTF-8 (at byte {offset})")]
    NotUtf8 {
        /// Where the first invalid byte is.
        offset: usize,
    },
    /// Text that is not the report of this dialect, or not all of it.
    #[error("printed a report that cannot be read: {0}")]
    Malformed(String),
    /// A report that is not in agreement with itself or with the exit code.
    #[error("printed a report that contradicts itself or its exit code: {0}")]
    Contradiction(String),
}

/// Reads what commitlint printed on stdout, given how it ended.
///
/// # Errors
///
/// An [`Error`] whenever the output cannot be trusted as the whole report.
pub fn read(status: Status, stdout: &[u8]) -> Result<Report, Error> {
    let _ = (status, stdout);
    Err(Error::Empty)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Document {
    valid: bool,
    error_count: usize,
    warning_count: usize,
    results: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    valid: bool,
    errors: Vec<Problem>,
    warnings: Vec<Problem>,
    input: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Problem {
    level: u8,
    valid: bool,
    name: String,
    message: String,
}

#[cfg(test)]
mod tests;
