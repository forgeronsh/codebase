//! Reading what a provider printed into diagnostics, as pure functions.
//!
//! A provider's output is untrusted. It reads as a result only when the provider ended normally
//! and the whole of its output was read: an empty output, an output cut short, anything before
//! or after the document, a record out of the grammar, a path that leaves the root or a position
//! that cannot exist is an error, never fewer findings and never a clean result. A provider ends
//! normally when it exits with 0 (nothing found) or 1 (findings); exiting with 1 while printing
//! no finding is a contradiction, and refused too. One dialect knows one more code: `cargo-json`
//! reads cargo's 101 as a finished run on the conditions its entry gives (CB-203).
//!
//! The adapter's `output` names the dialect of what the provider prints, the exact shape and not
//! only its syntax, and each dialect has exactly one reader here. A dialect is added with the
//! first adapter that needs it, with a test on an output captured from the real provider.
//!
//! - `codebase-json`: one document, `{"filesChecked": 3, "results": [...]}`, each result
//!   `{"file", "line", "column", "endColumn"?, "severity", "ruleId", "message"}` with severity 2
//!   for an error and 1 for a warning. No other key is accepted.
//! - `codebase-lines`: one tab-separated record per line, `finding`, path, line, column, end column (`-`
//!   when none), severity (`error`, `warning`, `info`), rule and message, then a last line
//!   `checked`, files checked, number of findings, ended by a new line. The count must match.
//! - `sarif`: a SARIF 2.1.0 log ([`crate::diagnostics::sarif::from_sarif`]) of at least one run,
//!   none of whose invocations says `executionSuccessful: false`. The paths and regions of its
//!   results and of their fixes are checked as those of the other formats (a fix's edit may be
//!   empty: it inserts). It gives no number of files checked.
//! - `cargo-json`: cargo's `--message-format=json`, as `cargo clippy` prints it: one JSON record
//!   per line, each with a `reason`, the last a `build-finished` that says `success: true`.
//!   The findings are the `compiler-message` records whose level is `warning` or `error`,
//!   located by the first primary span (a finding with a rule and no span has no location) and
//!   named by the code the message carries, as it is printed: `clippy::needless_return` for
//!   clippy, `unused_variables` for a rustc lint, which comes without the `clippy::` prefix.
//!   cargo writes a path with the separator of the system: on Windows, `src\lib.rs` is read as
//!   `src/lib.rs`, as rustfmt's paths are; elsewhere a `\` is refused.
//!   An error with a compiler error code (`E` followed by digits, such as `E0308`) or with no
//!   code is a build that failed, never a finding: the output is refused, whatever the exit code.
//!   The one codeless error read as no finding is rustc's summary `aborting due to ...`, which
//!   carries no span; a `failure-note` (`For more information about this error ...`) is no
//!   finding either. These are the only messages skipped; cargo's `could not compile` line goes
//!   to stderr, which is not read.
//!   Exit 101 is cargo's code both for denied lints (`-D warnings`) and for a build that failed.
//!   On 101 the output is read only if it ends with a `build-finished` that says `success:
//!   false` and holds at least one error, every error being a lint finding by the rule above;
//!   anything else (a successful build, no error) is refused. On 0 and 1 the `build-finished`
//!   must say `success: true`. A 101 run read this way is not the whole workspace: once a
//!   crate fails on its denied lints, cargo starts no other crate, so the crates not compiled by
//!   then (its dependents always, others depending on cargo's job order) are missing from the
//!   output with their failures (a type error, a build script that fails), and the run fails
//!   with the denied lints alone, never as a clean result (question CB-210).
//!   A suggestion clippy or rustc makes is the finding's fix: the first `children` entry whose
//!   spans carry a `suggested_replacement` gives one edit per such span, its text the
//!   replacement, and its description the entry's message; when two of these edits overlap (rustc
//!   prints alternatives, such as the imports it could add, as the spans of one child at one
//!   place), they are choices and give no fix. The fix is safe only when every one
//!   of its spans is `MachineApplicable`; `MaybeIncorrect`, `HasPlaceholders`, `Unspecified`, a
//!   value this reader does not know, or none, make it unsafe. An edit's path and region are
//!   checked as a finding's (an empty region inserts).
//!   Cargo checks a crate once per target and replays its messages each time. A replay is a
//!   message with the same level, code, text and spans, expansions included, as one already
//!   read: it is one finding. Its `rendered` text and its `children` are not compared, because
//!   rustc attaches the note "on by default" to the first warning of a lint in each
//!   compilation, so a replay can come without it. Two messages that differ in a span (two
//!   expansions of one macro differ in their call site) are two findings, even when they
//!   reduce to the same diagnostic. Only the first primary span places a finding: the others are not read.
//!   A message with no rule and no span (a count of warnings) is not a finding; one with a span
//!   and no rule is refused, and so is a level other than `warning`, `error`, `note`, `help` and
//!   `failure-note`. Other `reason`s are no finding. It gives no number of files checked.
//! - `rustfmt-diff`: the text `rustfmt --check -v --color never` prints, which has no machine
//!   form: for each file it handles, `Using rustfmt config file ... for <file>` when there is a
//!   configuration, `Formatting <file>` for the file and each module it declares (none for a
//!   file it could not parse), `Diff in <file>:<line>:` followed by the lines of a hunk after a
//!   space, `-` or `+`, and a closing `Spent ... secs in the formatting phase`. rustfmt writes
//!   absolute paths, which are read against the root the provider was asked to work in
//!   ([`Asked`]): a path outside it, or with a `..`, is refused. Every line must be one of
//!   these, the output must end with a closing line, and every file that was asked for must have
//!   been named by a `Formatting` line: rustfmt prints a syntax error on stderr and exits 1
//!   with the diffs of the other files on stdout, so a file it skipped is told from a formatted
//!   one only by that line. It prints one closed group per file it is given, so a run with fewer
//!   closed groups than files asked for is refused: a cut at the end of a group is whole in its
//!   own lines, and the file whose group is missing may have been named already, with no diff,
//!   in the group of a module's parent. A file with at least one diff is one finding, whatever the number of
//!   its hunks and however often it is printed (a module is printed with its parent and again
//!   as a file of its own), on the first changed line of its first hunk, with the rule
//!   [`FORMAT_RULE`] and severity error (CB-35: only an error fails a result, and a file that is
//!   not formatted fails the check). Its files checked are the files that were asked for.
//!   Captured from rustfmt 1.8.0 (Rust 1.93.0).
//!
//! - `gitleaks-json`: gitleaks' JSON report (`--report-format=json`), one array with a record per
//!   leak, `[]` when there is none. A leak is read by its `RuleID`, its `File` and its
//!   `StartLine`, and, for a range or a history, its `Commit`, and nothing else (a `RuleID` is a rule's name, lower-case words joined by `-`, a `File` a path under the root, and a `Commit` empty for a staged file, else an object id: 40 or 64 digits of lower-case hex, which the sentence names): the fields that hold the secret's value (`Secret`, `Match`)
//!   and any other field that may copy it are not deserialised, so that what is returned cannot
//!   hold the value whatever the scanner prints, and no refusal repeats a byte of the report. A
//!   leak is a finding of severity error with a sentence of Codebase's own, placed by its line
//!   alone: gitleaks' columns are bytes shifted by one, and the width of a span is the length of
//!   the secret. It gives no number of files checked.
//!
//! Whatever the dialect, a finding's provider is the adapter's, not a name the output claims.
//!
//! A dialect whose output is not a list of findings in files has a module of its own, with its own
//! types: `commitlint-json` ([`commitlint`]), commitlint's report on a commit message.

use std::collections::{BTreeSet, HashSet};
use std::fmt;
use std::num::NonZeroU32;

use serde::Deserialize;

use crate::adapter::OutputFormat;
use crate::diagnostics::sarif::from_sarif;
use crate::diagnostics::{Diagnostic, Edit, Fix, Location, Region, Safety, Severity};

pub mod commitlint;

/// How the provider's process ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// It exited with this code.
    Exited(i32),
    /// It ended without an exit code: a signal stopped it.
    Killed,
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exited(code) => write!(f, "exited with code {code}"),
            Self::Killed => f.write_str("was stopped by a signal"),
        }
    }
}

/// What a provider found, read in full.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Findings {
    /// The findings, in the order the provider printed them.
    pub diagnostics: Vec<Diagnostic>,
    /// How many files the provider says it checked; 0 when its format does not say.
    pub files_checked: u32,
}

/// Why a provider's output gives no result.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OutputError {
    /// The provider did not end normally, whatever it printed.
    #[error("{0}: only 0 (nothing found) and 1 (findings) mean it ran to the end")]
    Failed(Status),
    /// Exit code 1 says the provider found something, and its output holds nothing.
    #[error("exited with code 1, so it found something, but its output holds no finding")]
    FindingsMissing,
    /// Nothing but white space on stdout.
    #[error("printed nothing on stdout, so there is no result to read")]
    Empty,
    /// Bytes that are not UTF-8.
    #[error("printed output that is not UTF-8 (at byte {offset})")]
    NotUtf8 {
        /// Where the first invalid byte is.
        offset: usize,
    },
    /// Text that is not the dialect the adapter declares, or not all of it.
    #[error("printed {format} output that cannot be read: {reason}")]
    Malformed {
        /// The dialect the adapter declares.
        format: OutputFormat,
        /// What is wrong, and where.
        reason: String,
    },
}

/// What the provider was asked, which a dialect may need to judge what it printed: a tool that
/// prints absolute paths (rustfmt) is read against the root, and a tool that names every file it
/// handled is read against the files it was given.
#[derive(Debug, Clone, Copy, Default)]
pub struct Asked<'a> {
    /// The root of the repository, resolved (no link in it), as the provider sees it.
    pub root: &'a str,
    /// The files given to the provider, relative to the root with `/` separators; empty when
    /// it was given none.
    pub files: &'a [String],
}

/// Reads what a provider printed on stdout, in the dialect its adapter declares, given how it
/// ended and what it was asked.
///
/// # Errors
///
/// An [`OutputError`] whenever the output cannot be trusted as the whole result.
pub fn read(
    format: OutputFormat,
    provider: &str,
    status: Status,
    stdout: &[u8],
    asked: &Asked<'_>,
) -> Result<Findings, OutputError> {
    match (status, format) {
        (Status::Exited(0 | 1), _) | (Status::Exited(CARGO_FAILED), OutputFormat::CargoJson) => {}
        (Status::Exited(_) | Status::Killed, _) => return Err(OutputError::Failed(status)),
    }
    let text = std::str::from_utf8(stdout).map_err(|error| OutputError::NotUtf8 {
        offset: error.valid_up_to(),
    })?;
    if text.trim().is_empty() {
        return Err(if status == Status::Exited(1) {
            OutputError::FindingsMissing
        } else {
            OutputError::Empty
        });
    }
    let malformed = |reason: String| OutputError::Malformed { format, reason };
    let findings = match format {
        OutputFormat::CodebaseJson => read_json(provider, text).map_err(malformed)?,
        OutputFormat::CodebaseLines => read_lines(provider, text).map_err(malformed)?,
        OutputFormat::Sarif => read_sarif(provider, text).map_err(malformed)?,
        OutputFormat::CargoJson => read_cargo(provider, text, status).map_err(malformed)?,
        OutputFormat::GitleaksJson => read_gitleaks(provider, text).map_err(malformed)?,
        OutputFormat::RustfmtDiff => read_rustfmt(provider, text, asked).map_err(malformed)?,
    };
    if status == Status::Exited(1) && findings.diagnostics.is_empty() {
        return Err(OutputError::FindingsMissing);
    }
    Ok(findings)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct JsonDocument {
    files_checked: u32,
    results: Vec<JsonResult>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct JsonResult {
    file: String,
    line: u32,
    column: u32,
    #[serde(default)]
    end_column: Option<u32>,
    severity: i64,
    rule_id: String,
    message: String,
}

fn read_json(provider: &str, text: &str) -> Result<Findings, String> {
    // serde_json refuses anything but white space after the document.
    let document: JsonDocument = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let mut diagnostics = Vec::with_capacity(document.results.len());
    for (index, result) in document.results.into_iter().enumerate() {
        let severity = match result.severity {
            2 => Severity::Error,
            1 => Severity::Warning,
            other => {
                return Err(format!(
                    "result {}: severity {other} is neither 2 (error) nor 1 (warning)",
                    index + 1
                ));
            }
        };
        diagnostics.push(
            finding(
                provider,
                Record {
                    path: &result.file,
                    line: result.line,
                    column: result.column,
                    end_column: result.end_column,
                    severity,
                    rule: &result.rule_id,
                    message: &result.message,
                },
            )
            .map_err(|reason| format!("result {}: {reason}", index + 1))?,
        );
    }
    Ok(Findings {
        diagnostics,
        files_checked: document.files_checked,
    })
}

fn read_lines(provider: &str, text: &str) -> Result<Findings, String> {
    let Some(body) = text.strip_suffix('\n') else {
        return Err("the output does not end with a new line, so it may be cut short".to_owned());
    };
    let mut diagnostics = Vec::new();
    let mut checked = None;
    for (index, line) in body.split('\n').enumerate() {
        let number = index + 1;
        let line = line.strip_suffix('\r').unwrap_or(line);
        if checked.is_some() {
            return Err(format!(
                "line {number}: nothing may follow the `checked` line"
            ));
        }
        let fields: Vec<&str> = line.splitn(8, '\t').collect();
        match fields.as_slice() {
            ["checked", files, count] => {
                let files = number_field(files, "files checked")
                    .map_err(|reason| format!("line {number}: {reason}"))?;
                let count: usize = number_field(count, "number of findings")
                    .map_err(|reason| format!("line {number}: {reason}"))?;
                checked = Some((files, count));
            }
            [
                "finding",
                path,
                line_field,
                column,
                end_column,
                severity,
                rule,
                message,
            ] => {
                let at = |reason: String| format!("line {number}: {reason}");
                let severity = match *severity {
                    "error" => Severity::Error,
                    "warning" => Severity::Warning,
                    "info" => Severity::Info,
                    other => {
                        return Err(at(format!(
                            "the severity `{other}` is not `error`, `warning` or `info`"
                        )));
                    }
                };
                let end_column = match *end_column {
                    "-" => None,
                    written => Some(number_field(written, "end column").map_err(at)?),
                };
                let record = Record {
                    path,
                    line: number_field(line_field, "line").map_err(at)?,
                    column: number_field(column, "column").map_err(at)?,
                    end_column,
                    severity,
                    rule,
                    message,
                };
                diagnostics.push(finding(provider, record).map_err(at)?);
            }
            _ => {
                return Err(format!(
                    "line {number} is neither a `finding` record of 8 fields nor a `checked` \
                     line of 3"
                ));
            }
        }
    }
    let Some((files_checked, count)) = checked else {
        return Err("no `checked` line ends the output, so it may be cut short".to_owned());
    };
    if count != diagnostics.len() {
        return Err(format!(
            "the `checked` line counts {} but the output holds {}",
            findings_phrase(count),
            findings_phrase(diagnostics.len())
        ));
    }
    Ok(Findings {
        diagnostics,
        files_checked,
    })
}

/// The part of a SARIF log that says whether the analysis ran: unknown fields are ignored, as
/// [`from_sarif`] ignores them.
#[derive(Deserialize)]
struct SarifRuns {
    runs: Vec<SarifRun>,
}

#[derive(Deserialize)]
struct SarifRun {
    #[serde(default)]
    invocations: Vec<SarifInvocation>,
}

/// `executionSuccessful` is required by SARIF 2.1.0: an invocation without it says nothing.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SarifInvocation {
    execution_successful: bool,
}

fn read_sarif(provider: &str, text: &str) -> Result<Findings, String> {
    let mut diagnostics = from_sarif(text).map_err(|error| error.to_string())?;
    let log: SarifRuns = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if log.runs.is_empty() {
        return Err("the log holds no run, so no analysis is recorded".to_owned());
    }
    for (index, run) in log.runs.iter().enumerate() {
        if run
            .invocations
            .iter()
            .any(|invocation| !invocation.execution_successful)
        {
            return Err(format!(
                "run {}: an invocation says the execution did not succeed",
                index + 1
            ));
        }
    }
    for (index, diagnostic) in diagnostics.iter_mut().enumerate() {
        let at = |reason: String| format!("result {}: {reason}", index + 1);
        if let Some(location) = &diagnostic.location {
            check_path(&location.path).map_err(at)?;
            if let Some(region) = location.region {
                check_region(region, false).map_err(at)?;
            }
        }
        for edit in diagnostic.fix.iter().flat_map(Fix::edits) {
            check_path(&edit.path).map_err(|reason| at(format!("a fix: {reason}")))?;
            check_region(edit.region, true).map_err(|reason| at(format!("a fix: {reason}")))?;
        }
        provider.clone_into(&mut diagnostic.provider);
    }
    Ok(Findings {
        diagnostics,
        files_checked: 0,
    })
}

/// One line of cargo's JSON: only `reason` is read, then, for a message, what a finding needs.
#[derive(Deserialize)]
struct CargoRecord {
    reason: String,
    #[serde(default)]
    success: Option<bool>,
    #[serde(default)]
    message: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct CargoMessage {
    level: String,
    message: String,
    code: Option<CargoCode>,
    spans: Vec<CargoSpan>,
    #[serde(default)]
    children: Vec<CargoChild>,
}

/// A note or a help under a message: only its suggestions are read.
#[derive(Deserialize)]
struct CargoChild {
    message: String,
    #[serde(default)]
    spans: Vec<CargoSuggestion>,
}

#[derive(Deserialize)]
struct CargoSuggestion {
    file_name: String,
    line_start: u32,
    line_end: u32,
    column_start: u32,
    column_end: u32,
    #[serde(default)]
    suggested_replacement: Option<String>,
    #[serde(default)]
    suggestion_applicability: Option<String>,
}

/// The code cargo exits with when a compilation failed, denied lints included.
const CARGO_FAILED: i32 = 101;

/// The one codeless error rustc prints that is not a failure of its own: the count after the errors.
const CARGO_ABORTING: &str = "aborting due to ";

#[derive(Deserialize)]
struct CargoCode {
    code: String,
}

#[derive(Deserialize)]
struct CargoSpan {
    file_name: String,
    is_primary: bool,
    line_start: u32,
    line_end: u32,
    column_start: u32,
    column_end: u32,
}

fn read_cargo(provider: &str, text: &str, status: Status) -> Result<Findings, String> {
    let denied = status == Status::Exited(CARGO_FAILED);
    let Some(body) = text.strip_suffix('\n') else {
        return Err("the output does not end with a new line, so it may be cut short".to_owned());
    };
    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut finished = false;
    for (index, line) in body.split('\n').enumerate() {
        let number = index + 1;
        let at = |reason: String| format!("line {number}: {reason}");
        if finished {
            return Err(at(
                "nothing may follow the `build-finished` record".to_owned()
            ));
        }
        let record: CargoRecord =
            serde_json::from_str(line).map_err(|error| at(error.to_string()))?;
        match record.reason.as_str() {
            "build-finished" => match (record.success, denied) {
                (Some(true), false) | (Some(false), true) => finished = true,
                (Some(false), false) => return Err(at("the build did not succeed".to_owned())),
                (Some(true), true) => {
                    return Err(at(format!(
                        "cargo exited with {CARGO_FAILED} but says the build succeeded"
                    )));
                }
                (None, _) => {
                    return Err(at("the `build-finished` record has no `success`".to_owned()));
                }
            },
            "compiler-message" => {
                let message = record
                    .message
                    .ok_or_else(|| at("a `compiler-message` record has no `message`".to_owned()))?;
                // A replay is the same finding printed again for another target. It is told
                // by its level, code, text and spans (with their expansion, which tells two
                // expansions of one macro apart) and not by `rendered` or `children`: rustc
                // puts the note "on by default" on the first warning of a lint in each
                // compilation, so a replay may come without it.
                let replay_key = serde_json::json!([
                    message.get("level"),
                    message.get("code"),
                    message.get("message"),
                    message.get("spans"),
                ])
                .to_string();
                let message: CargoMessage = serde_json::from_value(message)
                    .map_err(|error| at(format!("the `message` cannot be read: {error}")))?;
                if let Some(diagnostic) = cargo_finding(provider, message).map_err(at)?
                    && seen.insert(replay_key)
                {
                    diagnostics.push(diagnostic);
                }
            }
            // Artifacts, build scripts and whatever a later cargo prints: none is a finding.
            _ => {}
        }
    }
    if !finished {
        return Err(
            "no `build-finished` record ends the output, so it may be cut short".to_owned(),
        );
    }
    // Every error was checked to be a lint finding as it was read: on 101 there must be one,
    // or nothing explains why cargo failed.
    if denied
        && !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error)
    {
        return Err(format!(
            "cargo exited with {CARGO_FAILED} and printed no lint error, so the build failed for \
             a reason the output does not hold"
        ));
    }
    Ok(Findings {
        diagnostics,
        files_checked: 0,
    })
}

/// The finding a cargo message is, if it is one.
fn cargo_finding(provider: &str, message: CargoMessage) -> Result<Option<Diagnostic>, String> {
    let severity = match message.level.as_str() {
        "error" => Severity::Error,
        "warning" => Severity::Warning,
        // These explain a finding, or say where cargo stopped: they are not findings.
        "note" | "help" | "failure-note" => return Ok(None),
        other => return Err(format!("the level `{other}` is not one this reader knows")),
    };
    let Some(code) = message.code else {
        // A count of warnings, or "aborting due to": no rule, no place. A message with a place
        // and no rule is a finding that cannot be named, which is not skipped, and an error with
        // neither is a failure of the build (a syntax error has a place, a failed link has not).
        return if !message.spans.is_empty() {
            Err(format!("`{}` has a span but no rule code", message.message))
        } else if severity == Severity::Error && !message.message.starts_with(CARGO_ABORTING) {
            Err(format!(
                "the error `{}` has no rule code, so the build failed",
                message.message
            ))
        } else {
            Ok(None)
        };
    };
    if code.code.trim().is_empty() {
        return Err("the rule is blank".to_owned());
    }
    if severity == Severity::Error && is_compiler_error(&code.code) {
        return Err(format!(
            "the compiler error {} (`{}`) means the build failed, which is no lint result",
            code.code, message.message
        ));
    }
    let mut diagnostic = Diagnostic::new(provider, &code.code, severity, &message.message);
    if let Some(fix) = cargo_fix(&message.children)? {
        diagnostic = diagnostic.with_fix(fix);
    }
    if message.spans.is_empty() {
        return Ok(Some(diagnostic));
    }
    let span = message
        .spans
        .iter()
        .find(|span| span.is_primary)
        .ok_or("the message has spans but none is primary, so it has no place")?;
    let path = cargo_path(&span.file_name)?;
    let line = NonZeroU32::new(span.line_start).ok_or("line 0 does not exist: lines start at 1")?;
    let column =
        NonZeroU32::new(span.column_start).ok_or("column 0 does not exist: columns start at 1")?;
    let end_line =
        NonZeroU32::new(span.line_end).ok_or("line 0 does not exist: lines start at 1")?;
    let end_column =
        NonZeroU32::new(span.column_end).ok_or("column 0 does not exist: columns start at 1")?;
    let region = Region::line(line).column(column);
    let region = if (end_line, end_column) == (line, column) {
        // A span of no width is a point.
        region
    } else if end_line == line {
        region.columns(column, end_column)
    } else {
        region.to(end_line, end_column)
    };
    check_region(region, false)?;
    Ok(Some(diagnostic.at(Location::file(path).region(region))))
}

/// A path as cargo printed it, with `/` separators and checked. On Windows a `\` is read as `/`,
/// but a path that starts with `\\` (`\\server\share`, `\\?\UNC\...`) names another
/// machine and is refused before the separators are read.
fn cargo_path(printed: &str) -> Result<String, String> {
    if printed.starts_with("\\\\") {
        return Err(format!(
            "the path `{printed}` is absolute: paths are relative to the root"
        ));
    }
    let path = without_parents(&portable(printed));
    check_path(&path)?;
    Ok(path)
}

/// The path with each `..` that follows a folder name resolved against it, as clippy prints the
/// module of `#[path = "../shared.rs"]` (`src/bin/../shared.rs`). A `..` with no folder before it
/// stays, and [`check_path`] refuses it: the path leaves the root. Nothing else is changed, so
/// an absolute path, an empty or a `.` segment is refused as before.
fn without_parents(path: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        if segment == ".."
            && kept
                .last()
                .is_some_and(|last| !last.is_empty() && *last != ".." && *last != ".")
        {
            kept.pop();
        } else {
            kept.push(segment);
        }
    }
    kept.join("/")
}

/// Whether a code is one of rustc's error codes, `E` followed by digits, and not a lint's name.
fn is_compiler_error(code: &str) -> bool {
    code.strip_prefix('E')
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

/// The fix of the first child that suggests one: an edit per span with a replacement, safe only
/// when every span is `MachineApplicable`.
fn cargo_fix(children: &[CargoChild]) -> Result<Option<Fix>, String> {
    let Some(child) = children.iter().find(|child| {
        child
            .spans
            .iter()
            .any(|span| span.suggested_replacement.is_some())
    }) else {
        return Ok(None);
    };
    let suggestions: Vec<&CargoSuggestion> = child
        .spans
        .iter()
        .filter(|span| span.suggested_replacement.is_some())
        .collect();
    let safety = if suggestions
        .iter()
        .all(|span| span.suggestion_applicability.as_deref() == Some("MachineApplicable"))
    {
        Safety::Safe
    } else {
        Safety::Unsafe
    };
    let edits = suggestions
        .into_iter()
        .map(|span| cargo_edit(span).map_err(|reason| format!("a fix: {reason}")))
        .collect::<Result<Vec<Edit>, String>>()?;
    // rustc prints alternatives ("consider importing one of these") as the spans of one child,
    // at the same place: they are choices, not one fix, and applying them together is wrong.
    if overlapping(&edits) {
        return Ok(None);
    }
    let mut fix: Option<Fix> = None;
    for edit in edits {
        fix = Some(match fix {
            None => Fix::new(safety, edit),
            Some(fix) => fix.with_edit(edit),
        });
    }
    Ok(fix.map(|fix| fix.described(&child.message)))
}

/// Whether two edits of one file touch the same text: their ranges intersect, or both insert at
/// the same point, or one inserts inside the other's range.
fn overlapping(edits: &[Edit]) -> bool {
    let range = |edit: &Edit| {
        let region = edit.region;
        let start = (region.start_line, region.start_column);
        let end = (
            region.end_line.unwrap_or(region.start_line),
            region.end_column,
        );
        (start, end)
    };
    edits.iter().enumerate().any(|(index, edit)| {
        edits.iter().skip(index + 1).any(|other| {
            if edit.path != other.path {
                return false;
            }
            let (start, end) = range(edit);
            let (other_start, other_end) = range(other);
            let empty = start == end;
            let other_empty = other_start == other_end;
            // Ranges are half-open: two that only touch, one ending where the other starts,
            // do not overlap, unless one of them is an insertion at that very point.
            (start < other_end && other_start < end)
                || (empty && other_empty && start == other_start)
                || (empty && other_start < start && start < other_end)
                || (other_empty && start < other_start && other_start < end)
        })
    })
}

fn cargo_edit(span: &CargoSuggestion) -> Result<Edit, String> {
    let path = cargo_path(&span.file_name)?;
    let line = NonZeroU32::new(span.line_start).ok_or("line 0 does not exist: lines start at 1")?;
    let column =
        NonZeroU32::new(span.column_start).ok_or("column 0 does not exist: columns start at 1")?;
    let end_line =
        NonZeroU32::new(span.line_end).ok_or("line 0 does not exist: lines start at 1")?;
    let end_column =
        NonZeroU32::new(span.column_end).ok_or("column 0 does not exist: columns start at 1")?;
    let region = if end_line == line {
        Region::line(line).columns(column, end_column)
    } else {
        Region::line(line).column(column).to(end_line, end_column)
    };
    check_region(region, true)?;
    Ok(Edit::new(
        path,
        region,
        span.suggested_replacement.as_deref().unwrap_or_default(),
    ))
}

/// One leak of gitleaks' report. Only what places a leak is here, and no field that holds the
/// secret: serde skips the others without building them (`Secret`, `Match`, `Line`, `Description`
/// and the rest), so their content is never in memory as a value of this reader.
#[derive(Deserialize)]
struct GitleaksLeak {
    #[serde(rename = "RuleID")]
    rule_id: String,
    #[serde(rename = "File")]
    file: String,
    #[serde(rename = "StartLine")]
    start_line: u32,
    /// The commit of a leak found in a range or a history, empty for a staged file.
    #[serde(rename = "Commit", default)]
    commit: String,
}

/// The longest rule id read: a rule's name, not a text.
const RULE_ID_BYTES: usize = 64;

/// Whether `id` has the shape of the name of one of gitleaks' rules: lower-case words of letters
/// and digits joined by `-` (`github-pat`, `aws-access-token`). A field that is printed in a
/// sentence of Codebase's must not be able to carry anything else, such as a value.
fn is_rule_name(id: &str) -> bool {
    id.len() <= RULE_ID_BYTES
        && id.split('-').all(|word| {
            !word.is_empty()
                && word
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}

/// Whether `id` is a git object id: 40 digits (SHA-1) or 64 (SHA-256) of lower-case hex. The
/// commit is printed in a sentence of Codebase's, so it must not be able to carry anything else.
fn is_object_id(id: &str) -> bool {
    matches!(id.len(), 40 | 64)
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn read_gitleaks(provider: &str, text: &str) -> Result<Findings, String> {
    // A refusal says where in the report and what kind of fault, never what the report holds: a
    // serde message repeats a value it did not expect, which could be the secret itself.
    let leaks: Vec<GitleaksLeak> = serde_json::from_str(text).map_err(|error| {
        let what = match error.classify() {
            serde_json::error::Category::Io => "cannot be read",
            serde_json::error::Category::Syntax => "is not JSON",
            serde_json::error::Category::Data => {
                "is not an array of leaks that each have a `RuleID`, a `File` and a `StartLine`, \
                 and a `Commit` that is a text when it has one"
            }
            serde_json::error::Category::Eof => "ends too soon, so it may be cut short",
        };
        format!(
            "the report {what} (line {}, column {})",
            error.line(),
            error.column()
        )
    })?;
    let mut diagnostics = Vec::with_capacity(leaks.len());
    for (index, leak) in leaks.into_iter().enumerate() {
        let at = |reason: &str| format!("leak {}: {reason}", index + 1);
        if leak.rule_id.trim().is_empty() {
            return Err(at("the `RuleID` is blank"));
        }
        if !is_rule_name(&leak.rule_id) {
            return Err(at(
                "the `RuleID` is not a rule's name (lower-case words joined by `-`, at most 64 characters)",
            ));
        }
        // The reason of `check_path` repeats the path, and the path is the scanner's.
        if check_path(&leak.file).is_err() {
            return Err(at(
                "the `File` is not a path relative to the root, with `/` separators, that stays under it",
            ));
        }
        let line = NonZeroU32::new(leak.start_line)
            .ok_or_else(|| at("the `StartLine` is 0: lines start at 1"))?;
        // Only a commit that is an object id is named: the field is the scanner's.
        let message = if leak.commit.is_empty() {
            format!("a secret was found by the rule `{}`", leak.rule_id)
        } else if is_object_id(&leak.commit) {
            format!(
                "a secret was found by the rule `{}` in the commit `{}`",
                leak.rule_id, leak.commit
            )
        } else {
            return Err(at(
                "the `Commit` is not a commit's id (40 or 64 digits of lower-case hex)",
            ));
        };
        let mut found = Diagnostic::new(provider, &leak.rule_id, Severity::Error, message)
            .at(Location::file(&leak.file).region(Region::line(line)));
        if !leak.commit.is_empty() {
            // Checked above to be an object id.
            found = found.in_commit(&leak.commit);
        }
        diagnostics.push(found);
    }
    Ok(Findings {
        diagnostics,
        files_checked: 0,
    })
}

/// The rule of a format finding: rustfmt names none, and the finding says only that the file is
/// not as rustfmt writes it.
pub const FORMAT_RULE: &str = "format";

/// The severity of a format finding. rustfmt gives none; a file that is not formatted fails the
/// check, and only an error fails a result (CB-35).
const FORMAT_SEVERITY: Severity = Severity::Error;

const RUSTFMT_FORMATTING: &str = "Formatting ";
const RUSTFMT_DIFF: &str = "Diff in ";
const RUSTFMT_CONFIG: &str = "Using rustfmt config file ";
const RUSTFMT_SPENT: &str = "Spent ";
const RUSTFMT_SPENT_END: &str = " secs in the formatting phase";

/// What `rustfmt --check -v` printed about one file with a diff.
struct Unformatted {
    path: String,
    /// The line of the first change, where the finding is; none until a hunk shows one.
    line: Option<u32>,
    /// The line each hunk starts at: a file printed again (as a module of another) repeats them.
    hunks: BTreeSet<u32>,
}

/// The hunk being read: its lines are counted to find where its first change is.
struct Hunk {
    path_index: usize,
    /// The line of the original file the next hunk line is on.
    next_line: u32,
    changed: bool,
}

/// Reads the output of `rustfmt --check -v --color never`: for each file it handles, in this
/// order, `Using rustfmt config file ... for <file>` (when there is a configuration),
/// `Formatting <file>` (the file and each module it declares, not at all for a file it could not
/// parse), `Diff in <file>:<line>:` with the lines of each hunk after a space, `-` or `+`, and
/// `Spent ... secs in the formatting phase` closing the group. rustfmt writes absolute paths.
///
/// Every line must be one of these, the output must end with a closing line, and every file
/// that was asked for must have been named by a `Formatting` line, which is what tells a file
/// rustfmt skipped (a syntax error is printed on stderr, with the diffs of the others on stdout)
/// from a file it found formatted.
fn read_rustfmt(provider: &str, text: &str, asked: &Asked<'_>) -> Result<Findings, String> {
    let Some(body) = text.strip_suffix('\n') else {
        return Err("the output does not end with a new line, so it may be cut short".to_owned());
    };
    let mut formatted: HashSet<String> = HashSet::new();
    let mut unformatted: Vec<Unformatted> = Vec::new();
    let mut hunk: Option<Hunk> = None;
    let mut closed = false;
    let mut groups = 0_usize;
    for (index, line) in body.split('\n').enumerate() {
        let number = index + 1;
        let at = |reason: String| format!("line {number}: {reason}");
        let line = line.strip_suffix('\r').unwrap_or(line);
        if let Some(open) = &mut hunk
            && let Some(first) = line.chars().next()
            && matches!(first, ' ' | '-' | '+')
        {
            // A removed line is on `next_line`; an added one goes before it.
            if first != ' '
                && let Some(file) = unformatted.get_mut(open.path_index)
                && file.line.is_none()
            {
                file.line = Some(open.next_line);
            }
            if first != '+' {
                open.next_line = open.next_line.saturating_add(1);
            }
            open.changed |= first != ' ';
            closed = false;
            continue;
        }
        if let Some(open) = hunk.take()
            && !open.changed
        {
            return Err(at("the previous diff changes no line".to_owned()));
        }
        if let Some(path) = line.strip_prefix(RUSTFMT_FORMATTING) {
            let path = relative_path(path, asked.root).map_err(at)?;
            formatted.insert(path);
            closed = false;
        } else if let Some(rest) = line.strip_prefix(RUSTFMT_DIFF) {
            let (path, first) = rest
                .strip_suffix(':')
                .and_then(|rest| rest.rsplit_once(':'))
                .ok_or_else(|| at(format!("`{line}` is not `Diff in <file>:<line>:`")))?;
            let first: u32 = first
                .parse()
                .ok()
                .filter(|first| *first > 0)
                .ok_or_else(|| at(format!("the line `{first}` is not a line number")))?;
            let path = relative_path(path, asked.root).map_err(at)?;
            let path_index = match unformatted.iter().position(|file| file.path == path) {
                Some(found) => found,
                None => {
                    unformatted.push(Unformatted {
                        path,
                        line: None,
                        hunks: BTreeSet::new(),
                    });
                    unformatted.len() - 1
                }
            };
            if let Some(file) = unformatted.get_mut(path_index) {
                file.hunks.insert(first);
            }
            hunk = Some(Hunk {
                path_index,
                next_line: first,
                changed: false,
            });
            closed = false;
        } else if line.starts_with(RUSTFMT_CONFIG) {
            closed = false;
        } else if line.starts_with(RUSTFMT_SPENT) && line.ends_with(RUSTFMT_SPENT_END) {
            closed = true;
            groups = groups.saturating_add(1);
        } else {
            return Err(at(format!(
                "`{}` is not a line of `rustfmt --check -v`",
                line.chars().take(60).collect::<String>()
            )));
        }
    }
    if let Some(open) = hunk
        && !open.changed
    {
        return Err("the last diff changes no line".to_owned());
    }
    if !closed {
        return Err(
            "no closing `Spent ... secs in the formatting phase` line ends the output, so it \
             may be cut short"
                .to_owned(),
        );
    }
    // rustfmt prints one closed group per file it is given, a module included in the group of its
    // parent and again in a group of its own when it is given too, and possibly under another
    // configuration (the one of its folder). A group that never came would leave its file read
    // from the parent's group, which may show no diff: so a run with fewer closed groups than
    // files asked for is cut short, wherever the cut falls. A file with a syntax error has no
    // group at all, so it is told by the count.
    if !asked.files.is_empty() && groups != asked.files.len() {
        let missing = asked
            .files
            .iter()
            .filter(|file| !formatted.contains(*file))
            .map(|file| format!("`{file}`"))
            .collect::<Vec<_>>();
        let named = if missing.is_empty() {
            String::new()
        } else {
            format!(
                "; it printed no `Formatting` line for {}: it skipped the file (a syntax error, \
                 for one), so the file is not known to be formatted",
                missing.join(", ")
            )
        };
        return Err(format!(
            "rustfmt closed {groups} groups for the {} files it was given, so the output may be \
             cut short or a file skipped{named}",
            asked.files.len()
        ));
    }
    // With a group for every file, a file named by no `Formatting` line is one rustfmt closed a
    // group for and chose not to format (`#![rustfmt::skip]`): it would change nothing in it.
    let diagnostics = unformatted
        .into_iter()
        .map(|file| {
            let region = file
                .line
                .and_then(NonZeroU32::new)
                .map_or_else(|| Region::line(NonZeroU32::MIN), Region::line);
            Diagnostic::new(
                provider,
                FORMAT_RULE,
                FORMAT_SEVERITY,
                format!(
                    "the file is not formatted as rustfmt writes it ({})",
                    if file.hunks.len() == 1 {
                        "1 change".to_owned()
                    } else {
                        format!("{} changes", file.hunks.len())
                    }
                ),
            )
            .at(Location::file(file.path).region(region))
        })
        .collect();
    Ok(Findings {
        diagnostics,
        files_checked: u32::try_from(asked.files.len()).unwrap_or(u32::MAX),
    })
}

/// A path as rustfmt printed it, made relative to the root. On Windows both are read as
/// Windows reads them: `\` as `/`, a `\\?\` prefix dropped, the case of a drive letter and of
/// names ignored.
fn relative_path(printed: &str, root: &str) -> Result<String, String> {
    let printed_text = portable(printed);
    let root_text = portable(root);
    let root_text = root_text.trim_end_matches('/');
    let rest = strip_root(&printed_text, root_text)
        .ok_or_else(|| format!("the path `{printed}` is not under the root"))?;
    // rustfmt prints a module loaded by `#[path = "../x.rs"]` as `tests/../x.rs`: the `..` that
    // follows a folder is resolved, and one that leaves the root stays and is refused.
    let rest = without_parents(rest);
    check_path(&rest).map_err(|reason| format!("{reason}, and so it is outside the root"))?;
    Ok(rest)
}

fn strip_root<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    let rest = if cfg!(windows) {
        let head = path.get(..root.len())?;
        head.eq_ignore_ascii_case(root)
            .then(|| path.get(root.len()..))?
    } else {
        path.strip_prefix(root).map(Some)?
    }?;
    rest.strip_prefix('/')
}

fn portable(path: &str) -> String {
    if cfg!(windows) {
        let path = path.strip_prefix("\\\\?\\").unwrap_or(path);
        path.replace('\\', "/")
    } else {
        path.to_owned()
    }
}

/// A region that can exist: it does not end before it starts, and a finding's region is not
/// empty (an edit's may be: it inserts).
pub(crate) fn check_region(region: Region, may_be_empty: bool) -> Result<(), String> {
    let start = region.start_line;
    let end = region.end_line.unwrap_or(start);
    if end < start {
        return Err(format!(
            "the region ends on line {end}, before its start line {start}"
        ));
    }
    if end == start
        && let (Some(first), Some(after)) = (region.start_column, region.end_column)
        && (after < first || (after == first && !may_be_empty))
    {
        return Err(format!(
            "the end column {after} is not after the column {first}"
        ));
    }
    Ok(())
}

fn findings_phrase(count: usize) -> String {
    if count == 1 {
        "1 finding".to_owned()
    } else {
        format!("{count} findings")
    }
}

fn number_field<T: std::str::FromStr>(text: &str, what: &str) -> Result<T, String> {
    text.parse()
        .map_err(|_| format!("the {what} `{text}` is not a number in range"))
}

/// One finding as a format gives it, before it is checked.
struct Record<'a> {
    path: &'a str,
    line: u32,
    column: u32,
    end_column: Option<u32>,
    severity: Severity,
    rule: &'a str,
    message: &'a str,
}

fn finding(provider: &str, record: Record<'_>) -> Result<Diagnostic, String> {
    check_path(record.path)?;
    if record.rule.trim().is_empty() {
        return Err("the rule is blank".to_owned());
    }
    let line = NonZeroU32::new(record.line).ok_or("line 0 does not exist: lines start at 1")?;
    let column =
        NonZeroU32::new(record.column).ok_or("column 0 does not exist: columns start at 1")?;
    let mut region = Region::line(line).column(column);
    if let Some(end) = record.end_column {
        let end = NonZeroU32::new(end)
            .filter(|end| *end > column)
            .ok_or_else(|| format!("the end column {end} is not after the column {column}"))?;
        region = region.columns(column, end);
    }
    Ok(
        Diagnostic::new(provider, record.rule, record.severity, record.message)
            .at(Location::file(record.path).region(region)),
    )
}

/// A path relative to the root, with `/` separators, that stays under it.
pub(crate) fn check_path(path: &str) -> Result<(), String> {
    let refused = |why: &str| Err(format!("the path `{path}` {why}"));
    if path.is_empty() {
        return refused("is empty");
    }
    if path.contains('\\') {
        return refused("has a `\\`: paths use `/`");
    }
    if path.contains('\0') {
        return refused("has a NUL character: it names no file");
    }
    if path.starts_with('/')
        || path
            .split('/')
            .next()
            .is_some_and(|first| first.contains(':'))
    {
        return refused("is absolute: paths are relative to the root");
    }
    if path
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return refused("has an empty, `.` or `..` segment");
    }
    Ok(())
}

#[cfg(test)]
mod rustfmt_tests;
#[cfg(test)]
mod tests;
