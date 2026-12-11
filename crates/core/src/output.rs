//! Reading what a provider printed into diagnostics, as pure functions.
//!
//! A provider's output is untrusted. It reads as a result only when the provider ended normally
//! and the whole of its output was read: an empty output, an output cut short, anything before
//! or after the document, a record out of the grammar, a path that leaves the root or a position
//! that cannot exist is an error, never fewer findings and never a clean result. A provider ends
//! normally when it exits with 0 (nothing found) or 1 (findings); exiting with 1 while printing
//! no finding is a contradiction, and refused too.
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

use std::collections::HashSet;
use std::fmt;
use std::num::NonZeroU32;

use serde::Deserialize;

use crate::adapter::OutputFormat;
use crate::diagnostics::sarif::from_sarif;
use crate::diagnostics::{Diagnostic, Fix, Location, Region, Severity};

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

/// Reads what a provider printed on stdout, in the dialect its adapter declares, given how it
/// ended.
///
/// # Errors
///
/// An [`OutputError`] whenever the output cannot be trusted as the whole result.
pub fn read(
    format: OutputFormat,
    provider: &str,
    status: Status,
    stdout: &[u8],
) -> Result<Findings, OutputError> {
    match status {
        Status::Exited(0 | 1) => {}
        Status::Exited(_) | Status::Killed => return Err(OutputError::Failed(status)),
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
        OutputFormat::CargoJson => read_cargo(provider, text).map_err(malformed)?,
        OutputFormat::GitleaksJson => read_gitleaks(provider, text).map_err(malformed)?,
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
}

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

fn read_cargo(provider: &str, text: &str) -> Result<Findings, String> {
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
            "build-finished" => match record.success {
                Some(true) => finished = true,
                Some(false) => return Err(at("the build did not succeed".to_owned())),
                None => return Err(at("the `build-finished` record has no `success`".to_owned())),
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
        // and no rule is a finding that cannot be named, which is not skipped.
        return if message.spans.is_empty() {
            Ok(None)
        } else {
            Err(format!("`{}` has a span but no rule code", message.message))
        };
    };
    if code.code.trim().is_empty() {
        return Err("the rule is blank".to_owned());
    }
    let diagnostic = Diagnostic::new(provider, &code.code, severity, &message.message);
    if message.spans.is_empty() {
        return Ok(Some(diagnostic));
    }
    let span = message
        .spans
        .iter()
        .find(|span| span.is_primary)
        .ok_or("the message has spans but none is primary, so it has no place")?;
    check_path(&span.file_name)?;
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
    Ok(Some(
        diagnostic.at(Location::file(&span.file_name).region(region)),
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
        diagnostics.push(
            Diagnostic::new(provider, &leak.rule_id, Severity::Error, message)
                .at(Location::file(&leak.file).region(Region::line(line))),
        );
    }
    Ok(Findings {
        diagnostics,
        files_checked: 0,
    })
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
mod tests;
