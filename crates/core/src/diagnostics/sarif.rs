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
//!
//! The reader takes the valid SARIF 2.1.0 that other tools emit, not only the writer's own: a
//! message given by id, a rule named by `rule` or `ruleIndex`, a level left to the kind and the
//! rule, a location without a region, `null` runs and results. Section numbers are those of the
//! OASIS standard, <https://docs.oasis-open.org/sarif/sarif/v2.1.0/os/sarif-v2.1.0-os.html>.
//! What it still refuses is what a diagnostic cannot hold: a region of a fix that has no line,
//! a fix that names no file, a message that no string defines.

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};

use super::report::{FailedProvider, Report};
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
    /// A result has a message with no text, and no string of its rule or of the driver defines
    /// the message id it names (3.11.7).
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
    /// A region of a fix given only by offsets: a diagnostic's region is made of lines, and
    /// turning an offset into a line needs the file, which the core never reads.
    #[error("a fix of result {result} of run {run} has a region with no start line")]
    OffsetRegion {
        /// The index of the run.
        run: usize,
        /// The index of the result in its run.
        result: usize,
    },
    /// A change of a fix that names no file by uri or by index.
    #[error("a fix of result {result} of run {run} changes a file it does not name")]
    UnnamedFile {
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
    write_log(runs_of(diagnostics, false)?)
}

/// Writes the result of a run as a SARIF 2.1.0 log, pretty-printed: the runs of
/// [`to_sarif`], each saying it succeeded (`executionSuccessful`), then one run for every provider
/// that gave no result (`Report::failed`), which says it did not, with what went wrong as a tool
/// notification. A reader of the log can tell a clean run from one that checked nothing.
///
/// The findings are those of the report, the ones its JSON document holds: a finding the JSON
/// keeps is a result here, and the other way round. The central rule of a finding, when the rule
/// map gave it one, is the `centralRule` property of its result, beside the provider's own
/// `ruleId`.
///
/// # Errors
/// As [`to_sarif`].
pub fn report_to_sarif(report: &Report) -> Result<String, SarifError> {
    let mut runs = runs_of(&report.diagnostics, true)?;
    let mut failed: Vec<&FailedProvider> = report.failed.iter().collect();
    failed.sort();
    for failure in failed {
        let invocation = Invocation::failed(failure);
        match runs
            .iter_mut()
            .find(|run| run.tool.driver.name == failure.adapter)
        {
            Some(run) => run.execution = vec![invocation],
            None => runs.push(Run::empty(&failure.adapter, vec![invocation])),
        }
    }
    write_log(runs)
}

fn write_log(runs: Vec<Run>) -> Result<String, SarifError> {
    let log = Log {
        schema: Some(SCHEMA_URI.to_owned()),
        version: Version::V2_1_0,
        runs,
    };
    serde_json::to_string_pretty(&log).map_err(SarifError::Write)
}

/// One run per provider, in the order it first appears; `executed` says each succeeded.
fn runs_of(diagnostics: &[Diagnostic], executed: bool) -> Result<Vec<Run>, SarifError> {
    let mut runs: Vec<Run> = Vec::new();
    for diagnostic in diagnostics {
        let result = write_result(diagnostic)?;
        match runs
            .iter_mut()
            .find(|run| run.tool.driver.name == diagnostic.provider)
        {
            Some(run) => run.results.push(result),
            None => {
                let mut run = Run::empty(&diagnostic.provider, Vec::new());
                if executed {
                    run.execution = vec![Invocation::succeeded()];
                }
                run.results.push(result);
                runs.push(run);
            }
        }
    }
    Ok(runs)
}

/// Reads the diagnostics of a SARIF 2.1.0 log, run after run: the provider is the run's driver.
///
/// Only the first location of a result is read, and only its physical location; a location
/// with no artifact (an address alone) is a finding with no file, and a region with no start
/// line (offsets alone) is a finding on the file without a region. A result with no level takes
/// the one its kind and its rule give (3.27.9, 3.27.10): a kind other than `fail` is `none`, the
/// others the rule's configured level, else a warning. Level `none` reads as [`Severity::Info`].
///
/// # Errors
/// [`SarifError`] when the text is not a SARIF 2.1.0 log or holds what a diagnostic cannot.
pub fn from_sarif(text: &str) -> Result<Vec<Diagnostic>, SarifError> {
    let log: Log = serde_json::from_str(text).map_err(SarifError::Read)?;
    let mut diagnostics = Vec::new();
    for (run_index, run) in log.runs.into_iter().enumerate() {
        let context = Context {
            driver: &run.tool.driver,
            artifacts: &run.artifacts,
            invocations: &run.invocations,
        };
        for (result_index, result) in run.results.into_iter().enumerate() {
            diagnostics.push(read_result(&context, result, run_index, result_index)?);
        }
    }
    Ok(diagnostics)
}

fn write_result(diagnostic: &Diagnostic) -> Result<SarifResult, SarifError> {
    let locations = match &diagnostic.location {
        Some(location) => vec![SarifLocation {
            physical_location: Some(PhysicalLocation {
                artifact_location: Some(ArtifactLocation::uri(encode_uri(&location.path)?)),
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
        message: Message::text(escape_braces(&diagnostic.message)),
        locations,
        fixes,
        kind: None,
        rule_index: None,
        rule: None,
        provenance: None,
        properties: diagnostic.central().map(|central| ResultProperties {
            central_rule: central.to_owned(),
        }),
    })
}

const fn write_region(region: Region) -> SarifRegion {
    SarifRegion {
        start_line: Some(region.start_line),
        start_column: region.start_column,
        end_line: region.end_line,
        end_column: region.end_column,
    }
}

/// A region has lines when it is a text region given by lines (3.30.2); one given by `charOffset`
/// or `byteOffset` has none (3.30.9, 3.30.11).
const fn read_region(region: &SarifRegion) -> Option<Region> {
    match region.start_line {
        Some(start_line) => Some(Region {
            start_line,
            start_column: region.start_column,
            end_line: region.end_line,
            end_column: region.end_column,
        }),
        None => None,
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
            Some(change) if change.artifact_location.uri.as_deref() == Some(uri.as_str()) => {
                change.replacements.push(replacement);
            }
            Some(_) | None => changes.push(ArtifactChange {
                artifact_location: ArtifactLocation::uri(uri),
                replacements: vec![replacement],
            }),
        }
    }
    Ok(SarifFix {
        description: fix
            .description
            .as_ref()
            .map(|text| Message::text(escape_braces(text))),
        artifact_changes: changes,
        properties: Some(FixProperties {
            safety: Some(match fix.safety {
                Safety::Safe => SafetyName::Safe,
                Safety::Unsafe => SafetyName::Unsafe,
            }),
        }),
    })
}

/// What a result is read against: the driver that has the rules and the message strings, the
/// artifacts an `index` points to, and the invocations that may override a level.
struct Context<'a> {
    driver: &'a Driver,
    artifacts: &'a [Artifact],
    invocations: &'a [ReadInvocation],
}

impl Context<'_> {
    /// The rule of a result and its index in the driver's rules, looked up as 3.52.3 says: by
    /// index when there is one, else by id, the id of a result being the rule's id followed
    /// perhaps by `/` and more components (3.27.5). `rule` wins over `ruleId` and `ruleIndex`,
    /// which it defaults to (3.27.7). A rule of an extension, which names its `toolComponent`,
    /// is not looked for: only the driver's rules are read.
    fn rule(&self, result: &SarifResult) -> Option<(usize, &ReportingDescriptor)> {
        let reference = result.rule.as_ref();
        if reference.is_some_and(|reference| reference.tool_component.is_some()) {
            return None;
        }
        let rules = &self.driver.rules;
        let index = reference
            .and_then(|reference| reference.index)
            .or(result.rule_index);
        let id = reference
            .and_then(|reference| reference.id.as_deref())
            .or(result.rule_id.as_deref());
        index
            .and_then(|index| usize::try_from(index).ok())
            .and_then(|index| rules.get(index).map(|rule| (index, rule)))
            .or_else(|| {
                let id = id?;
                rules.iter().enumerate().find(|(_, rule)| {
                    rule.id.as_deref().is_some_and(|rule_id| {
                        id.strip_prefix(rule_id)
                            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
                    })
                })
            })
    }

    /// The text of a message: its own, else the string its id names in the rule's message
    /// strings, then in the driver's global ones (3.11.7), with the placeholders filled (3.11.5).
    fn message(&self, message: &Message, rule: Option<&ReportingDescriptor>) -> Option<String> {
        let template = match &message.text {
            Some(text) => text,
            None => {
                let id = message.id.as_deref()?;
                rule.and_then(|rule| rule.message_strings.get(id))
                    .or_else(|| self.driver.global_message_strings.get(id))
                    .and_then(|string| string.text.as_ref())?
            }
        };
        Some(fill_placeholders(template, &message.arguments))
    }

    /// The severity of a result, from its level as 3.27.10 says. A level given is that level.
    /// Without one, a kind other than `fail` is `none`; a `fail` takes the level that an
    /// invocation overrides for the rule (3.20.5), else the rule's default configuration
    /// (3.49.14), else `warning`.
    fn severity(
        &self,
        result: &SarifResult,
        rule: Option<(usize, &ReportingDescriptor)>,
    ) -> Severity {
        let severity = |level: Level| match level {
            Level::Error => Severity::Error,
            Level::Warning => Severity::Warning,
            Level::Note | Level::None => Severity::Info,
        };
        if let Some(level) = result.level {
            return severity(level);
        }
        if result.kind.is_some_and(|kind| kind != Kind::Fail) {
            return Severity::Info;
        }
        let configured = rule.and_then(|(index, rule)| {
            self.overridden_level(result, index, rule).or_else(|| {
                rule.default_configuration
                    .as_ref()
                    .and_then(|configuration| configuration.level)
            })
        });
        severity(configured.unwrap_or(Level::Warning))
    }

    fn overridden_level(
        &self,
        result: &SarifResult,
        index: usize,
        rule: &ReportingDescriptor,
    ) -> Option<Level> {
        let invocation = result
            .provenance
            .as_ref()
            .and_then(|provenance| provenance.invocation_index)
            .and_then(|invocation| usize::try_from(invocation).ok())
            .and_then(|invocation| self.invocations.get(invocation))?;
        invocation
            .rule_configuration_overrides
            .iter()
            .find(|over| {
                let descriptor = &over.descriptor;
                let by_index = descriptor
                    .index
                    .and_then(|found| usize::try_from(found).ok())
                    == Some(index);
                let by_id = descriptor.index.is_none()
                    && descriptor.id.is_some()
                    && descriptor.id == rule.id;
                descriptor.tool_component.is_none() && (by_index || by_id)
            })
            .and_then(|over| over.configuration.level)
    }

    /// The URI of an artifact location: its `uri` (3.4.3), else that of the artifact its `index`
    /// points to in the run (3.4.5).
    fn uri<'a>(&'a self, location: &'a ArtifactLocation) -> Option<&'a str> {
        location.uri.as_deref().or_else(|| {
            let index = usize::try_from(location.index?).ok()?;
            self.artifacts.get(index)?.location.as_ref()?.uri.as_deref()
        })
    }
}

/// Replaces `{n}` by the `n`th argument, and `{{` and `}}` by one brace (3.11.5). A brace that
/// is neither, or a placeholder with no argument, is kept as it is: the log is invalid there,
/// and the text is still the best that can be shown.
fn fill_placeholders(template: &str, arguments: &[String]) -> String {
    let mut filled = String::with_capacity(template.len());
    let mut rest = template;
    while let Some((before, from_brace)) = rest
        .find(['{', '}'])
        .and_then(|position| rest.split_at_checked(position))
    {
        filled.push_str(before);
        if let Some(after) = from_brace.strip_prefix("{{") {
            filled.push('{');
            rest = after;
        } else if let Some(after) = from_brace.strip_prefix("}}") {
            filled.push('}');
            rest = after;
        } else if let Some((argument, after)) = placeholder(from_brace, arguments) {
            filled.push_str(argument);
            rest = after;
        } else {
            // A lone brace is one byte, which is also a character boundary.
            let (brace, after) = from_brace.split_at_checked(1).unwrap_or((from_brace, ""));
            filled.push_str(brace);
            rest = after;
        }
    }
    filled.push_str(rest);
    filled
}

/// The argument a `{n}` at the start of `text` names, and what follows it.
fn placeholder<'a>(text: &'a str, arguments: &'a [String]) -> Option<(&'a str, &'a str)> {
    let digits = text.strip_prefix('{')?;
    let end = digits.find(|c: char| !c.is_ascii_digit())?;
    let (number, after) = digits.split_at_checked(end)?;
    let after = after.strip_prefix('}')?;
    let argument = arguments.get(number.parse::<usize>().ok()?)?;
    Some((argument.as_str(), after))
}

/// Writes a message so that [`fill_placeholders`] reads it back: a brace is `{{` or `}}`.
fn escape_braces(text: &str) -> String {
    text.replace('{', "{{").replace('}', "}}")
}

fn read_result(
    context: &Context<'_>,
    result: SarifResult,
    run: usize,
    index: usize,
) -> Result<Diagnostic, SarifError> {
    let rule = context.rule(&result);
    let message = context
        .message(&result.message, rule.map(|(_, rule)| rule))
        .ok_or(SarifError::NoMessageText { run, result: index })?;
    let severity = context.severity(&result, rule);
    // The id the result gives (3.27.5, 3.27.7), else the one of the rule it names.
    let rule_id = result
        .rule_id
        .clone()
        .or_else(|| {
            result
                .rule
                .as_ref()
                .and_then(|reference| reference.id.clone())
        })
        .or_else(|| rule.and_then(|(_, rule)| rule.id.clone()))
        .unwrap_or_default();
    let location = match result
        .locations
        .into_iter()
        .next()
        .and_then(|location| location.physical_location)
    {
        // An address alone locates no file (3.29.2, 3.29.3).
        Some(physical) => match physical
            .artifact_location
            .as_ref()
            .and_then(|artifact| context.uri(artifact))
        {
            Some(uri) => Some(Location {
                path: decode_uri(uri)?,
                region: physical.region.as_ref().and_then(read_region),
            }),
            None => None,
        },
        None => None,
    };
    let fix = match result.fixes.into_iter().next() {
        Some(fix) => Some(read_fix(
            context,
            fix,
            rule.map(|(_, rule)| rule),
            run,
            index,
        )?),
        None => None,
    };
    Ok(Diagnostic {
        provider: context.driver.name.clone(),
        rule: rule_id,
        severity,
        message,
        location,
        fix,
        central: None,
        commit: None,
    })
}

fn read_fix(
    context: &Context<'_>,
    fix: SarifFix,
    rule: Option<&ReportingDescriptor>,
    run: usize,
    result: usize,
) -> Result<Fix, SarifError> {
    let safety = match fix.properties.and_then(|properties| properties.safety) {
        Some(SafetyName::Safe) => Safety::Safe,
        Some(SafetyName::Unsafe) | None => Safety::Unsafe,
    };
    let mut edits = Vec::new();
    for change in fix.artifact_changes {
        let uri = context
            .uri(&change.artifact_location)
            .ok_or(SarifError::UnnamedFile { run, result })?;
        let path = decode_uri(uri)?;
        for replacement in change.replacements {
            edits.push(Edit {
                path: path.clone(),
                region: read_region(&replacement.deleted_region)
                    .ok_or(SarifError::OffsetRegion { run, result })?,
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
    read.description = fix
        .description
        .and_then(|message| context.message(&message, rule));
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
    /// `null` is no run (3.13.4).
    #[serde(default, deserialize_with = "null_as_default")]
    runs: Vec<Run>,
}

/// A property that may be `null` as well as absent or an array, which reads as empty.
fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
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
    #[serde(default, skip_serializing)]
    artifacts: Vec<Artifact>,
    #[serde(default, skip_serializing)]
    invocations: Vec<ReadInvocation>,
    /// What the writer says of its invocation: the same property as `invocations`, which is only
    /// read.
    #[serde(
        rename = "invocations",
        default,
        skip_deserializing,
        skip_serializing_if = "Vec::is_empty"
    )]
    execution: Vec<Invocation>,
    /// `null` is no result (3.14.23).
    #[serde(default, deserialize_with = "null_as_default")]
    results: Vec<SarifResult>,
}

#[derive(Deserialize)]
struct Artifact {
    location: Option<ArtifactLocation>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadInvocation {
    #[serde(default)]
    rule_configuration_overrides: Vec<ConfigurationOverride>,
}

#[derive(Deserialize)]
struct ConfigurationOverride {
    descriptor: DescriptorReference,
    configuration: Configuration,
}

#[derive(Deserialize)]
struct Configuration {
    level: Option<Level>,
}

/// A reference to a rule (3.52).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DescriptorReference {
    id: Option<String>,
    index: Option<i64>,
    tool_component: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReportingDescriptor {
    id: Option<String>,
    #[serde(default)]
    message_strings: BTreeMap<String, MultiformatMessageString>,
    default_configuration: Option<Configuration>,
}

#[derive(Deserialize)]
struct MultiformatMessageString {
    text: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Provenance {
    invocation_index: Option<i64>,
}

impl Run {
    fn empty(name: &str, execution: Vec<Invocation>) -> Self {
        Self {
            tool: Tool {
                driver: Driver {
                    name: name.to_owned(),
                    rules: Vec::new(),
                    global_message_strings: BTreeMap::new(),
                },
            },
            column_kind: Some(ColumnKind::UnicodeCodePoints),
            artifacts: Vec::new(),
            invocations: Vec::new(),
            execution,
            results: Vec::new(),
        }
    }
}

/// An invocation as the writer says it (3.20): whether the tool ran to its end, and why not.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Invocation {
    execution_successful: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tool_execution_notifications: Vec<Notification>,
}

impl Invocation {
    const fn succeeded() -> Self {
        Self {
            execution_successful: true,
            tool_execution_notifications: Vec::new(),
        }
    }

    fn failed(failure: &FailedProvider) -> Self {
        Self {
            execution_successful: false,
            tool_execution_notifications: vec![Notification {
                level: Level::Error,
                message: Message::text(escape_braces(&format!(
                    "{}: {} ({})",
                    failure.command, failure.message, failure.reason
                ))),
            }],
        }
    }
}

/// A notification of an invocation (3.58).
#[derive(Serialize)]
struct Notification {
    level: Level,
    message: Message,
}

/// The properties of a result the writer sets (3.8): the central rule, when the map gave one.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ResultProperties {
    central_rule: String,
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
#[serde(rename_all = "camelCase")]
struct Driver {
    name: String,
    #[serde(default, skip_serializing, deserialize_with = "null_as_default")]
    rules: Vec<ReportingDescriptor>,
    #[serde(default, skip_serializing)]
    global_message_strings: BTreeMap<String, MultiformatMessageString>,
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
    #[serde(default, skip_serializing)]
    kind: Option<Kind>,
    #[serde(default, skip_serializing)]
    rule_index: Option<i64>,
    #[serde(default, skip_serializing)]
    rule: Option<DescriptorReference>,
    #[serde(default, skip_serializing)]
    provenance: Option<Provenance>,
    /// Written only; a log read back never gives a finding a central rule, whatever it says.
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    properties: Option<ResultProperties>,
}

/// The kind of a result (3.27.9).
#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Kind {
    NotApplicable,
    Pass,
    Fail,
    Review,
    Open,
    Informational,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    arguments: Vec<String>,
}

impl Message {
    const fn text(text: String) -> Self {
        Self {
            text: Some(text),
            id: None,
            arguments: Vec::new(),
        }
    }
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    artifact_location: Option<ArtifactLocation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    region: Option<SarifRegion>,
}

#[derive(Serialize, Deserialize)]
struct ArtifactLocation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    uri: Option<String>,
    #[serde(default, skip_serializing)]
    index: Option<i64>,
}

impl ArtifactLocation {
    const fn uri(uri: String) -> Self {
        Self {
            uri: Some(uri),
            index: None,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SarifRegion {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_line: Option<NonZeroU32>,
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
