//! Diagnostics as a SARIF 2.1.0 log: one run per provider, in order of first appearance.
//!
//! The writer emits only what the schema accepts: lines and columns are non-zero by type, a fix
//! has at least one edit by type, and paths are percent-encoded into URI references. A path with
//! a `.` or `..` segment is refused, written or read: a reader resolves such a URI against the root
//! to a file outside it, or to the root itself, and encoding the dots as `%2E` would not stop it,
//! since RFC 3986 makes the two the same. Columns are
//! declared as Unicode code points (`columnKind`), the unit of [`Region`]. SARIF has no field for
//! the safety of a fix: it is the `safety` property of the fix (`safe` or `unsafe`), and a fix
//! read without it is unsafe, since nobody said otherwise.

use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};

use super::{Diagnostic, Edit, Fix, Location, Region, Safety, Severity};

/// The schema the log names in `$schema`.
const SCHEMA_URI: &str =
    "https://docs.oasis-open.org/sarif/sarif/v2.1.0/errata01/os/schemas/sarif-schema-2.1.0.json";

/// Why a SARIF document could not be written or read.
#[derive(Debug, thiserror::Error)]
pub enum SarifError {
    /// The log could not be turned into JSON.
    #[error("cannot write the SARIF log: {0}")]
    Write(#[source] serde_json::Error),
    /// The text is not JSON, or not a SARIF 2.1.0 log of the shape this module reads.
    #[error("not a SARIF 2.1.0 log: {0}")]
    Read(#[source] serde_json::Error),
    /// A result has a message with no text (only a message id, which needs the rule metadata).
    #[error("result {result} of run {run} has no message text")]
    NoMessageText {
        /// The index of the run.
        run: usize,
        /// The index of the result in its run.
        result: usize,
    },
    /// A fix with no edit.
    #[error("a fix of result {result} of run {run} has no edit")]
    EmptyFix {
        /// The index of the run.
        run: usize,
        /// The index of the result in its run.
        result: usize,
    },
    /// A URI whose percent-encoding does not decode to UTF-8.
    #[error("the URI {0:?} is not a percent-encoded UTF-8 path")]
    Uri(String),
    /// A path with a `.` or `..` segment, which can name a file outside the root.
    #[error("the path {0:?} has a `.` or `..` segment, which can name a file outside the root")]
    DotSegment(String),
}

/// Writes the diagnostics as a SARIF 2.1.0 log, pretty-printed.
///
/// Every provider gets one run, in the order it first appears; the diagnostics of a provider keep
/// their order. [`from_sarif`] therefore returns the diagnostics grouped by provider.
///
/// # Errors
/// [`SarifError::DotSegment`] if a path has a `.` or `..` segment, and [`SarifError::Write`] if
/// serialisation fails, which these types do not cause.
pub fn to_sarif(diagnostics: &[Diagnostic]) -> Result<String, SarifError> {
    let mut runs: Vec<Run> = Vec::new();
    for diagnostic in diagnostics {
        let result = write_result(diagnostic)?;
        match runs
            .iter_mut()
            .find(|run| run.tool.driver.name == diagnostic.provider)
        {
            Some(run) => run.results.push(result),
            None => runs.push(Run {
                tool: Tool {
                    driver: Driver {
                        name: diagnostic.provider.clone(),
                    },
                },
                column_kind: Some(ColumnKind::UnicodeCodePoints),
                results: vec![result],
            }),
        }
    }
    let log = Log {
        schema: Some(SCHEMA_URI.to_owned()),
        version: Version::V2_1_0,
        runs,
    };
    serde_json::to_string_pretty(&log).map_err(SarifError::Write)
}

/// Reads the diagnostics of a SARIF 2.1.0 log, run after run: the provider is the run's driver.
///
/// Only the first location of a result is read, and only its physical location. A result with
/// no level is a warning, as SARIF says; level `none` reads as [`Severity::Info`].
///
/// # Errors
/// [`SarifError`] when the text is not a SARIF 2.1.0 log or holds what a diagnostic cannot.
pub fn from_sarif(text: &str) -> Result<Vec<Diagnostic>, SarifError> {
    let log: Log = serde_json::from_str(text).map_err(SarifError::Read)?;
    let mut diagnostics = Vec::new();
    for (run_index, run) in log.runs.into_iter().enumerate() {
        for (result_index, result) in run.results.into_iter().enumerate() {
            diagnostics.push(read_result(
                &run.tool.driver.name,
                result,
                run_index,
                result_index,
            )?);
        }
    }
    Ok(diagnostics)
}

fn write_result(diagnostic: &Diagnostic) -> Result<SarifResult, SarifError> {
    let locations = match &diagnostic.location {
        Some(location) => vec![SarifLocation {
            physical_location: Some(PhysicalLocation {
                artifact_location: ArtifactLocation {
                    uri: encode_uri(&location.path)?,
                },
                region: location.region.map(write_region),
            }),
        }],
        None => Vec::new(),
    };
    let fixes = match &diagnostic.fix {
        Some(fix) => vec![write_fix(fix)?],
        None => Vec::new(),
    };
    Ok(SarifResult {
        rule_id: Some(diagnostic.rule.clone()),
        level: Some(match diagnostic.severity {
            Severity::Error => Level::Error,
            Severity::Warning => Level::Warning,
            Severity::Info => Level::Note,
        }),
        message: Message {
            text: Some(diagnostic.message.clone()),
        },
        locations,
        fixes,
    })
}

const fn write_region(region: Region) -> SarifRegion {
    SarifRegion {
        start_line: region.start_line,
        start_column: region.start_column,
        end_line: region.end_line,
        end_column: region.end_column,
    }
}

const fn read_region(region: &SarifRegion) -> Region {
    Region {
        start_line: region.start_line,
        start_column: region.start_column,
        end_line: region.end_line,
        end_column: region.end_column,
    }
}

fn write_fix(fix: &Fix) -> Result<SarifFix, SarifError> {
    // `artifactChanges` must hold unique items: one change per file, and a fix keeps the edits
    // of a file together, so consecutive grouping is enough.
    let mut changes: Vec<ArtifactChange> = Vec::new();
    for edit in &fix.edits {
        let uri = encode_uri(&edit.path)?;
        let replacement = Replacement {
            deleted_region: write_region(edit.region),
            inserted_content: Some(Content {
                text: Some(edit.text.clone()),
            }),
        };
        match changes.last_mut() {
            Some(change) if change.artifact_location.uri == uri => {
                change.replacements.push(replacement);
            }
            Some(_) | None => changes.push(ArtifactChange {
                artifact_location: ArtifactLocation { uri },
                replacements: vec![replacement],
            }),
        }
    }
    Ok(SarifFix {
        description: fix.description.as_ref().map(|text| Message {
            text: Some(text.clone()),
        }),
        artifact_changes: changes,
        properties: Some(FixProperties {
            safety: Some(match fix.safety {
                Safety::Safe => SafetyName::Safe,
                Safety::Unsafe => SafetyName::Unsafe,
            }),
        }),
    })
}

fn read_result(
    provider: &str,
    result: SarifResult,
    run: usize,
    index: usize,
) -> Result<Diagnostic, SarifError> {
    let message = result
        .message
        .text
        .ok_or(SarifError::NoMessageText { run, result: index })?;
    let severity = match result.level {
        Some(Level::Error) => Severity::Error,
        Some(Level::Warning) | None => Severity::Warning,
        Some(Level::Note | Level::None) => Severity::Info,
    };
    let location = match result
        .locations
        .into_iter()
        .next()
        .and_then(|location| location.physical_location)
    {
        Some(physical) => Some(Location {
            path: decode_uri(&physical.artifact_location.uri)?,
            region: physical.region.as_ref().map(read_region),
        }),
        None => None,
    };
    let fix = match result.fixes.into_iter().next() {
        Some(fix) => Some(read_fix(fix, run, index)?),
        None => None,
    };
    Ok(Diagnostic {
        provider: provider.to_owned(),
        rule: result.rule_id.unwrap_or_default(),
        severity,
        message,
        location,
        fix,
    })
}

fn read_fix(fix: SarifFix, run: usize, result: usize) -> Result<Fix, SarifError> {
    let safety = match fix.properties.and_then(|properties| properties.safety) {
        Some(SafetyName::Safe) => Safety::Safe,
        Some(SafetyName::Unsafe) | None => Safety::Unsafe,
    };
    let mut edits = Vec::new();
    for change in fix.artifact_changes {
        let path = decode_uri(&change.artifact_location.uri)?;
        for replacement in change.replacements {
            edits.push(Edit {
                path: path.clone(),
                region: read_region(&replacement.deleted_region),
                text: replacement
                    .inserted_content
                    .and_then(|content| content.text)
                    .unwrap_or_default(),
            });
        }
    }
    let mut edits = edits.into_iter();
    let first = edits.next().ok_or(SarifError::EmptyFix { run, result })?;
    let mut read = Fix::new(safety, first);
    read.description = fix.description.and_then(|message| message.text);
    Ok(edits.fold(read, Fix::with_edit))
}

/// Percent-encodes every byte but the unreserved characters of RFC 3986 and `/`, so that any
/// path is a valid URI reference (no scheme read from `C:`, no fragment from `#`). A leading `/`
/// is encoded too: `//host/x` would name a host, and `/x` a file outside the root.
fn encode_uri(path: &str) -> Result<String, SarifError> {
    refuse_dot_segments(path)?;
    let mut uri = String::with_capacity(path.len());
    for (index, byte) in path.bytes().enumerate() {
        let slash_kept = byte == b'/' && index > 0;
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') || slash_kept {
            uri.push(char::from(byte));
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    Ok(uri)
}

/// Checked on the path, not the URI: `/` is never encoded but at the start, so the segments of
/// the path are those of the URI, and a decoded `%2E` is a dot.
fn refuse_dot_segments(path: &str) -> Result<(), SarifError> {
    if path
        .split('/')
        .any(|segment| segment == "." || segment == "..")
    {
        Err(SarifError::DotSegment(path.to_owned()))
    } else {
        Ok(())
    }
}

fn decode_uri(uri: &str) -> Result<String, SarifError> {
    let invalid = || SarifError::Uri(uri.to_owned());
    let mut bytes = Vec::with_capacity(uri.len());
    let mut rest = uri.bytes();
    while let Some(byte) = rest.next() {
        if byte == b'%' {
            let high = rest.next().and_then(hex).ok_or_else(invalid)?;
            let low = rest.next().and_then(hex).ok_or_else(invalid)?;
            bytes.push(high << 4 | low);
        } else {
            bytes.push(byte);
        }
    }
    let path = String::from_utf8(bytes).map_err(|_| invalid())?;
    refuse_dot_segments(&path)?;
    Ok(path)
}

fn hex(digit: u8) -> Option<u8> {
    char::from(digit)
        .to_digit(16)
        .and_then(|value| u8::try_from(value).ok())
}

// The subset of SARIF 2.1.0 that diagnostics use. Unknown fields are ignored on read.

#[derive(Serialize, Deserialize)]
struct Log {
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    schema: Option<String>,
    version: Version,
    runs: Vec<Run>,
}

#[derive(Serialize, Deserialize)]
enum Version {
    #[serde(rename = "2.1.0")]
    V2_1_0,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    tool: Tool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    column_kind: Option<ColumnKind>,
    #[serde(default)]
    results: Vec<SarifResult>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum ColumnKind {
    UnicodeCodePoints,
    Utf16CodeUnits,
}

#[derive(Serialize, Deserialize)]
struct Tool {
    driver: Driver,
}

#[derive(Serialize, Deserialize)]
struct Driver {
    name: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SarifResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rule_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    level: Option<Level>,
    message: Message,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    locations: Vec<SarifLocation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    fixes: Vec<SarifFix>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Level {
    None,
    Note,
    Warning,
    Error,
}

#[derive(Serialize, Deserialize)]
struct Message {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SarifLocation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    physical_location: Option<PhysicalLocation>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PhysicalLocation {
    artifact_location: ArtifactLocation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    region: Option<SarifRegion>,
}

#[derive(Serialize, Deserialize)]
struct ArtifactLocation {
    uri: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SarifRegion {
    start_line: NonZeroU32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_column: Option<NonZeroU32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    end_line: Option<NonZeroU32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    end_column: Option<NonZeroU32>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SarifFix {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<Message>,
    artifact_changes: Vec<ArtifactChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    properties: Option<FixProperties>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArtifactChange {
    artifact_location: ArtifactLocation,
    replacements: Vec<Replacement>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Replacement {
    deleted_region: SarifRegion,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inserted_content: Option<Content>,
}

#[derive(Serialize, Deserialize)]
struct Content {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct FixProperties {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    safety: Option<SafetyName>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum SafetyName {
    Safe,
    Unsafe,
}
