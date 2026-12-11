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
    match status {
        Status::Exited(0 | 1) => {}
        Status::Exited(_) | Status::Killed => return Err(Error::Failed(status)),
    }
    let text = std::str::from_utf8(stdout).map_err(|error| Error::NotUtf8 {
        offset: error.valid_up_to(),
    })?;
    if text.trim().is_empty() {
        return Err(Error::Empty);
    }
    // serde_json refuses anything but white space after the document.
    let document: Document =
        serde_json::from_str(text).map_err(|error| Error::Malformed(error.to_string()))?;
    let report = document.checked()?;
    let errors = report
        .results
        .iter()
        .map(|linted| linted.errors.len())
        .sum::<usize>();
    match (status, errors) {
        (Status::Exited(0), 1..) => Err(Error::Contradiction(format!(
            "it exited with 0, which says the message is valid, and the report holds {errors} \
             error{}",
            plural(errors)
        ))),
        (Status::Exited(1), 0) => Err(Error::Contradiction(
            "it exited with 1, which says it found an error, and the report holds none".to_owned(),
        )),
        _ => Ok(report),
    }
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

impl Document {
    /// The report, once the document agrees with itself.
    fn checked(self) -> Result<Report, Error> {
        let contradiction = |what: String| Error::Contradiction(what);
        let mut results = Vec::with_capacity(self.results.len());
        let mut errors = 0;
        let mut warnings = 0;
        for (index, entry) in self.results.into_iter().enumerate() {
            let number = index + 1;
            errors += entry.errors.len();
            warnings += entry.warnings.len();
            if entry.valid != entry.errors.is_empty() {
                return Err(contradiction(format!(
                    "result {number} says it is {}valid and holds {} error{}",
                    if entry.valid { "" } else { "in" },
                    entry.errors.len(),
                    plural(entry.errors.len())
                )));
            }
            results.push(Linted {
                input: entry.input,
                errors: rules(number, "error", ERROR_LEVEL, entry.errors)?,
                warnings: rules(number, "warning", WARNING_LEVEL, entry.warnings)?,
            });
        }
        if self.error_count != errors || self.warning_count != warnings {
            return Err(contradiction(format!(
                "it counts {} errors and {} warnings, and lists {errors} and {warnings}",
                self.error_count, self.warning_count
            )));
        }
        if self.valid != (errors == 0) {
            return Err(contradiction(format!(
                "it says it is {}valid and lists {errors} error{}",
                if self.valid { "" } else { "in" },
                plural(errors)
            )));
        }
        Ok(Report { results })
    }
}

/// The level commitlint gives a rule that fails.
const ERROR_LEVEL: u8 = 2;

/// The level commitlint gives a rule that only warns.
const WARNING_LEVEL: u8 = 1;

/// The rules of one list of a result, each of the level its list has and failing.
fn rules(number: usize, list: &str, level: u8, problems: Vec<Problem>) -> Result<Vec<Rule>, Error> {
    problems
        .into_iter()
        .map(|problem| {
            if problem.level != level || problem.valid {
                return Err(Error::Contradiction(format!(
                    "result {number} lists `{}` as an {list} with level {} and {}",
                    problem.name,
                    problem.level,
                    if problem.valid { "valid" } else { "not valid" }
                )));
            }
            Ok(Rule {
                name: problem.name,
                message: problem.message,
            })
        })
        .collect()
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
