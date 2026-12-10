//! The hooks of an intention, as pure functions (decision CB-41): what a hook receives, and the
//! checks of what it answers.
//!
//! A hook's answer is untrusted. A `before` hook may narrow the selection to files it received;
//! an `after` hook may change the findings, which are checked as a provider's output is (a path
//! relative to the root and under it, a position that can exist). Neither can set `ok`, the
//! summary or the exit code: the answer to an `after` hook is read for its `diagnostics` alone,
//! and everything else is recomputed from them by the caller.

use std::collections::BTreeSet;
use std::num::NonZeroU32;

use serde::de::{DeserializeOwned, Deserializer, Error as _};
use serde::{Deserialize, Serialize};

use crate::diagnostics::json::SCHEMA as DIAGNOSTICS_SCHEMA;
use crate::diagnostics::{Diagnostic, Edit, Fix, Location, Region, Safety, Severity};
use crate::output::{check_path, check_region};

/// The name and version of what a `before` hook receives.
pub const SCHEMA: &str = "codebase.hook/v1";

/// The value of `hook` in what a `before` hook receives.
pub const BEFORE: &str = "before";

/// The folder of `.codebase` that holds the hooks.
pub const FOLDER: &str = "hooks";

/// The extension of a `before` hook's file: `.codebase/hooks/<intention>.before`.
pub const BEFORE_EXTENSION: &str = "before";

/// The extension of an `after` hook's file.
pub const AFTER_EXTENSION: &str = "after";

/// Why a hook's answer is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct AnswerError(String);

impl AnswerError {
    fn new(reason: impl Into<String>) -> Self {
        Self(reason.into())
    }
}

#[derive(Serialize)]
struct BeforeRequest<'a> {
    schema: &'static str,
    hook: &'static str,
    intention: &'a str,
    files: &'a [String],
}

/// What a `before` hook of `intention` receives on stdin: the run's selection, as paths relative
/// to the root with `/`.
///
/// # Errors
///
/// The error of `serde_json` if serialisation fails, which these types do not cause.
pub fn before_request(intention: &str, files: &[String]) -> Result<String, serde_json::Error> {
    serde_json::to_string(&BeforeRequest {
        schema: SCHEMA,
        hook: BEFORE,
        intention,
        files,
    })
}

/// A JSON object read as `T`. serde reads a JSON array as a struct too, field by field in order
/// (`[["README.txt"]]` would be `{"files": ["README.txt"]}`): the protocol says objects, so
/// anything else is refused before `T` sees it.
struct Object<T>(T);

impl<'de, T: DeserializeOwned> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        if !value.is_object() {
            return Err(D::Error::custom("it is not a JSON object"));
        }
        T::deserialize(value).map(Self).map_err(D::Error::custom)
    }
}

fn read_object<T: DeserializeOwned>(answer: &[u8]) -> Result<T, AnswerError> {
    serde_json::from_slice::<Object<T>>(answer)
        .map(|object| object.0)
        .map_err(|error| AnswerError::new(format!("the answer is not valid: {error}")))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BeforeAnswer {
    #[serde(default)]
    files: Option<Vec<String>>,
}

/// Reads a `before` hook's answer: `{}` keeps the selection, `{"files": [...]}` narrows it. The
/// narrowed selection is in the order of `selection`, each file once.
///
/// # Errors
///
/// An [`AnswerError`] when the answer is not a JSON object with no key but `files`, when `files`
/// is not a list of strings, or when it names a file that is not in `selection`.
pub fn read_before(selection: &[String], answer: &[u8]) -> Result<Vec<String>, AnswerError> {
    let answer: BeforeAnswer = read_object(answer)?;
    let Some(files) = answer.files else {
        return Ok(selection.to_vec());
    };
    let known: BTreeSet<&str> = selection.iter().map(String::as_str).collect();
    if let Some(foreign) = files.iter().find(|file| !known.contains(file.as_str())) {
        return Err(AnswerError::new(format!(
            "it answers the file `{foreign}`, which it did not receive"
        )));
    }
    let kept: BTreeSet<&str> = files.iter().map(String::as_str).collect();
    Ok(selection
        .iter()
        .filter(|file| kept.contains(file.as_str()))
        .cloned()
        .collect())
}

/// What is read of an `after` hook's answer: the schema and the findings. Everything else in the
/// document (`ok`, `exit`, `summary`, ...) is ignored, since the caller recomputes it, and so is
/// a field of a finding that this version does not know: `codebase.diagnostics/v1` may gain
/// fields, and a hook that passes the document through must not break on one.
#[derive(Deserialize)]
struct AfterAnswer {
    schema: String,
    diagnostics: Vec<Object<DiagnosticAnswer>>,
}

#[derive(Deserialize)]
struct DiagnosticAnswer {
    rule: String,
    severity: String,
    message: String,
    provider: String,
    #[serde(default)]
    location: Option<Object<LocationAnswer>>,
    #[serde(default)]
    fix: Option<Object<FixAnswer>>,
}

#[derive(Deserialize)]
struct LocationAnswer {
    path: String,
    #[serde(default)]
    line: Option<u32>,
    #[serde(default)]
    column: Option<u32>,
    #[serde(default)]
    end_line: Option<u32>,
    #[serde(default)]
    end_column: Option<u32>,
}

#[derive(Deserialize)]
struct FixAnswer {
    safe: bool,
    #[serde(default)]
    summary: Option<String>,
    edits: Vec<Object<EditAnswer>>,
}

#[derive(Deserialize)]
struct EditAnswer {
    path: String,
    line: u32,
    #[serde(default)]
    column: Option<u32>,
    end_line: u32,
    #[serde(default)]
    end_column: Option<u32>,
    text: String,
}

/// Reads the findings of an `after` hook's answer, a document of the schema `--json` prints.
/// Only its `diagnostics` are taken.
///
/// # Errors
///
/// An [`AnswerError`] when the answer is not such a document, or when a finding is refused as a
/// provider's would be: a blank rule, a path that is absolute or leaves the root, a line or
/// column that does not exist, a region that ends before it starts, a fix with no edit.
pub fn read_after(answer: &[u8]) -> Result<Vec<Diagnostic>, AnswerError> {
    let answer: AfterAnswer = read_object(answer)?;
    if answer.schema != DIAGNOSTICS_SCHEMA {
        return Err(AnswerError::new(format!(
            "the answer has the schema `{}`, not `{DIAGNOSTICS_SCHEMA}`",
            answer.schema
        )));
    }
    answer
        .diagnostics
        .into_iter()
        .enumerate()
        .map(|(index, diagnostic)| {
            diagnostic_from(diagnostic.0)
                .map_err(|reason| AnswerError::new(format!("finding {}: {reason}", index + 1)))
        })
        .collect()
}

fn diagnostic_from(answer: DiagnosticAnswer) -> Result<Diagnostic, String> {
    if answer.rule.trim().is_empty() {
        return Err("the rule is blank".to_owned());
    }
    if answer.provider.trim().is_empty() {
        return Err("the provider is blank".to_owned());
    }
    let severity = match answer.severity.as_str() {
        "error" => Severity::Error,
        "warning" => Severity::Warning,
        "info" => Severity::Info,
        other => {
            return Err(format!(
                "the severity `{other}` is not `error`, `warning` or `info`"
            ));
        }
    };
    let mut diagnostic = Diagnostic::new(answer.provider, answer.rule, severity, answer.message);
    if let Some(Object(location)) = answer.location {
        check_path(&location.path)?;
        let mut place = Location::file(location.path);
        if let Some(line) = location.line {
            let start = non_zero(line, "line")?;
            let region = Region {
                start_line: start,
                start_column: location
                    .column
                    .map(|column| non_zero(column, "column"))
                    .transpose()?,
                end_line: location
                    .end_line
                    .map(|end| non_zero(end, "end line"))
                    .transpose()?
                    .filter(|end| *end != start),
                end_column: location
                    .end_column
                    .map(|column| non_zero(column, "end column"))
                    .transpose()?,
            };
            check_region(region, false)?;
            place = place.region(region);
        } else if location.column.is_some()
            || location.end_line.is_some()
            || location.end_column.is_some()
        {
            return Err("it gives a column or an end but no line".to_owned());
        }
        diagnostic = diagnostic.at(place);
    }
    if let Some(Object(fix)) = answer.fix {
        diagnostic =
            diagnostic.with_fix(fix_from(fix).map_err(|reason| format!("a fix: {reason}"))?);
    }
    Ok(diagnostic)
}

fn fix_from(answer: FixAnswer) -> Result<Fix, String> {
    let safety = if answer.safe {
        Safety::Safe
    } else {
        Safety::Unsafe
    };
    let mut edits = answer.edits.into_iter().map(|edit| edit_from(edit.0));
    let first = edits.next().ok_or("it has no edit")??;
    let mut fix = Fix::new(safety, first);
    for edit in edits {
        fix = fix.with_edit(edit?);
    }
    Ok(match answer.summary {
        Some(summary) => fix.described(summary),
        None => fix,
    })
}

fn edit_from(answer: EditAnswer) -> Result<Edit, String> {
    check_path(&answer.path)?;
    let start = non_zero(answer.line, "line")?;
    let end = non_zero(answer.end_line, "end line")?;
    let region = Region {
        start_line: start,
        start_column: answer
            .column
            .map(|column| non_zero(column, "column"))
            .transpose()?,
        end_line: Some(end).filter(|end| *end != start),
        end_column: answer
            .end_column
            .map(|column| non_zero(column, "end column"))
            .transpose()?,
    };
    check_region(region, true)?;
    Ok(Edit::new(answer.path, region, answer.text))
}

fn non_zero(number: u32, what: &str) -> Result<NonZeroU32, String> {
    NonZeroU32::new(number)
        .ok_or_else(|| format!("the {what} 0 does not exist: lines and columns start at 1"))
}

/// The findings that are not on a file outside `selection`. A finding with no file is kept: it
/// is on no file the selection could exclude. A fix with an edit on a file outside it is
/// dropped, the finding kept: applying it would change a file the run left out.
#[must_use]
pub fn within(diagnostics: Vec<Diagnostic>, selection: &BTreeSet<String>) -> Vec<Diagnostic> {
    diagnostics
        .into_iter()
        .filter(|diagnostic| {
            diagnostic
                .location
                .as_ref()
                .is_none_or(|location| selection.contains(&location.path))
        })
        .map(|mut diagnostic| {
            if diagnostic.fix.as_ref().is_some_and(|fix| {
                fix.edits()
                    .iter()
                    .any(|edit| !selection.contains(&edit.path))
            }) {
                diagnostic.fix = None;
            }
            diagnostic
        })
        .collect()
}

#[cfg(test)]
mod tests;
