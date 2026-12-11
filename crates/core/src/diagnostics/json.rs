//! A diagnostics result as one JSON document, for an agent.
//!
//! The document is a contract (spike 08 style guide, section 8; decision CB-66, which amends
//! CB-35): `schema` comes first and names its version, and these rules hold within a version.
//!
//! 1. A field may be added. A field is never removed, renamed or retyped, and its meaning never
//!    changes: any of those needs a new version of the family.
//! 2. Codebase always writes every key of the version it implements. An absent value is `null`
//!    or an empty list, never a missing key.
//! 3. A reader ignores a key it does not know. A key added after the first release of a version
//!    may be missing from a document written before it: the reader then takes that key's empty
//!    value, an empty list for a list and `null` otherwise. Each added key states its empty value
//!    in its doc comment, and that value means the same as a document written before the key
//!    existed (`failed` empty means no provider failed).
//! 4. In the JSON Schema, the keys present at the first release of a version are required, and
//!    a key added after it is not, its description giving the Codebase version that added it and
//!    its empty value. Until the first release, every key is required. (Built when the first
//!    release is prepared.)
//!
//! Keys are `snake_case`, durations `*_ms`, paths relative to the root, lines and columns start
//! at 1 and count Unicode scalar values. No timestamp and no absolute path: the same result gives
//! the same document. The golden test fails on any change of shape: an addition updates the golden
//! file, and its pull request says that the key is an addition within the version (point 1).
//!
//! An integer field is a JSON integer, and that is all the contract holds of it: its sign and its
//! width (the `format`, `minimum` and `maximum` the schema derives from the Rust type) may change
//! within a version, so a reader must not rely on them. JSON numbers carry no width.
//!
//! The version is that of the family (decision CB-35): every command that returns diagnostics
//! (lint, later static analysis and security) writes this one shape. [`schema`] gives its JSON
//! Schema, derived from the types that write it.

use schemars::JsonSchema;
use serde::Serialize;

use super::report::Report;
use super::{Diagnostic, Edit, Region, Safety, Severity};

/// The name and version of the document's shape. Renaming, removing or retyping a field means a
/// new version, and adding one does not (see the module doc): the golden test of
/// `tests/report/golden.rs` fails until the golden file or this version changes.
pub const SCHEMA: &str = "codebase.diagnostics/v1";

/// Writes the result as a pretty-printed JSON document.
///
/// # Errors
/// The error of `serde_json` if serialisation fails, which these types do not cause.
pub fn to_json(report: &Report) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(&Document::new(report))
}

/// The JSON Schema (draft 2020-12) of the document, derived from the types that write it: a key
/// is required when it is always written, and a nullable value says so whatever a result holds.
#[must_use]
pub fn schema() -> serde_json::Value {
    schemars::generate::SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<Document<'_>>()
        .to_value()
}

/// A diagnostics result for an agent. An integer field's sign and width may change within a
/// version: only its being an integer is part of the contract.
#[derive(Serialize, JsonSchema)]
#[schemars(title = "codebase.diagnostics/v1")]
struct Document<'a> {
    schema: &'static str,
    tool: Tool<'a>,
    ok: bool,
    exit: u8,
    summary: Summary,
    diagnostics: Vec<DiagnosticJson<'a>>,
    /// The files no provider covered, by path: information that changes neither `ok` nor `exit`.
    uncovered: Vec<UncoveredJson<'a>>,
    /// The providers that gave no result, by adapter name. Added within v1 (CB-64, CB-66); its
    /// empty value is an empty list, which means no provider failed, as in a document written
    /// before the key existed. With one entry, `ok` is false and `exit` is 2 whatever the other
    /// providers found: the `diagnostics` are the findings of those that ran, and the files of
    /// the failed provider were not checked by it.
    failed: Vec<FailedJson<'a>>,
    /// The files discovery left out, by path: information that changes neither `ok` nor `exit`.
    /// Added within v1 (CB-62, CB-66); its empty value is an empty list, which means discovery
    /// left nothing out, as in a document written before the key existed.
    skipped: Vec<SkippedJson<'a>>,
    /// The providers that ran in several batches because their file list passed the command-line
    /// budget, by adapter name (CB-65). Added within v1; its empty value is an empty list, which
    /// means every provider ran once, as in a document written before the key existed. It changes
    /// neither `ok` nor `exit`. A tool whose check of a file depends on the others it is given
    /// saw only its batch, so its findings can differ from those of a single run.
    batched: Vec<BatchedJson<'a>>,
    /// What the rule map (the central rule of each finding, `central_rule`) did not cover or
    /// know. Added within v1 (CB-86, CB-66); its empty value is an object with two empty lists,
    /// which means the map covered every provider and knew every rule, or was not applied, as in
    /// a document written before the key existed. It changes neither `ok` nor `exit`.
    rule_map: RuleMapJson<'a>,
    /// How many passes the fix made before this check, when the command was asked to fix: it
    /// repeats the fix while a pass changes files, up to a fixed number, and the last pass is the
    /// one that changed nothing (unless the number was reached). Added within v1 (CB-92,
    /// CB-66); its empty value is `0`, which means no fix ran, as in a document written before
    /// the key existed.
    fix_passes: u32,
    next: Vec<&'a str>,
}

#[derive(Serialize, JsonSchema)]
struct RuleMapJson<'a> {
    /// The providers whose findings have no central rule, by provider name.
    not_covered: Vec<NotCoveredJson<'a>>,
    /// The native rules the map does not know, for a provider and a version it covers, by
    /// provider then rule: their findings have no central rule.
    unknown_rules: Vec<UnknownRuleJson<'a>>,
}

#[derive(Serialize, JsonSchema)]
struct NotCoveredJson<'a> {
    provider: &'a str,
    /// The version the provider printed; `null` when it could not be read.
    tool_version: Option<&'a str>,
    /// Why: `tool_not_in_map`, `version_not_covered` or `version_unknown`.
    reason: &'static str,
}

#[derive(Serialize, JsonSchema)]
struct UnknownRuleJson<'a> {
    provider: &'a str,
    /// The provider's own id of the rule.
    rule: &'a str,
}

#[derive(Serialize, JsonSchema)]
struct UncoveredJson<'a> {
    path: &'a str,
    file_type: &'a str,
}

#[derive(Serialize, JsonSchema)]
struct SkippedJson<'a> {
    /// Relative to the root, with `/`; each invalid byte of a path that is not UTF-8 is written
    /// as U+FFFD.
    path: &'a str,
    /// Why: `link`, `not_utf8`, `invalid_part` or `ignored` (`.codebase/ignore.toml`).
    reason: &'static str,
}

#[derive(Serialize, JsonSchema)]
struct FailedJson<'a> {
    /// The adapter that runs the provider.
    adapter: &'a str,
    /// The command line that was run, cut after its first arguments with a count of the rest.
    command: &'a str,
    /// Why: `not_found`, `start`, `timeout`, `output_limit`, `exit_code` or `unreadable`.
    reason: &'static str,
    message: &'a str,
}

#[derive(Serialize, JsonSchema)]
struct BatchedJson<'a> {
    /// The adapter that runs the provider.
    adapter: &'a str,
    /// How many runs it took, at least 2.
    batches: u32,
}

#[derive(Serialize, JsonSchema)]
struct Tool<'a> {
    name: &'static str,
    version: &'a str,
}

#[derive(Serialize, JsonSchema)]
struct Summary {
    errors: u32,
    warnings: u32,
    infos: u32,
    files_with_findings: u32,
    files_checked: u32,
    /// True when the run does not count files (a scan of commits, a provider that checks the
    /// whole workspace and says no count): `files_checked` is then 0 and says nothing.
    files_unknown: bool,
    fixable: Fixable,
    duration_ms: u64,
    providers: Vec<Provider>,
}

#[derive(Serialize, JsonSchema)]
struct Provider {
    name: String,
    findings: u32,
}

#[derive(Serialize, JsonSchema)]
struct Fixable {
    safe: u32,
    #[serde(rename = "unsafe")]
    unsafe_: u32,
}

#[derive(Serialize, JsonSchema)]
struct DiagnosticJson<'a> {
    id: String,
    /// The provider's own id of the rule.
    rule: &'a str,
    /// The central rule of the equivalence class of `rule`, from the rule map shipped with
    /// Codebase and never from the provider; `null` when the map does not cover the provider at
    /// its version or does not know the rule (see `rule_map`). Added within v1 (CB-86, CB-66);
    /// its empty value is `null`, as in a document written before the key existed.
    central_rule: Option<&'a str>,
    severity: &'static str,
    message: &'a str,
    provider: &'a str,
    location: Option<LocationJson<'a>>,
    fix: Option<FixJson<'a>>,
}

#[derive(Serialize, JsonSchema)]
struct LocationJson<'a> {
    path: &'a str,
    line: Option<u32>,
    column: Option<u32>,
    end_line: Option<u32>,
    end_column: Option<u32>,
}

#[derive(Serialize, JsonSchema)]
struct FixJson<'a> {
    safe: bool,
    summary: Option<&'a str>,
    edits: Vec<EditJson<'a>>,
}

#[derive(Serialize, JsonSchema)]
struct EditJson<'a> {
    path: &'a str,
    line: u32,
    column: Option<u32>,
    end_line: u32,
    end_column: Option<u32>,
    text: &'a str,
}

impl<'a> Document<'a> {
    fn new(report: &'a Report) -> Self {
        let mut summary = report.summary();
        let providers = std::mem::take(&mut summary.by_provider)
            .into_iter()
            .map(|(name, findings)| Provider { name, findings })
            .collect();
        Self {
            schema: SCHEMA,
            tool: Tool {
                name: "codebase",
                version: &report.tool_version,
            },
            ok: report.ok(),
            exit: report.exit_code(),
            summary: Summary {
                errors: summary.errors,
                warnings: summary.warnings,
                infos: summary.infos,
                files_with_findings: summary.files_with_findings,
                files_checked: report.files_checked,
                files_unknown: report.files_unknown,
                fixable: Fixable {
                    safe: summary.fixable_safe,
                    unsafe_: summary.fixable_unsafe,
                },
                duration_ms: report.duration_ms,
                providers,
            },
            diagnostics: report
                .ordered()
                .into_iter()
                .map(DiagnosticJson::new)
                .collect(),
            uncovered: report
                .uncovered_ordered()
                .into_iter()
                .map(|file| UncoveredJson {
                    path: &file.path,
                    file_type: &file.file_type,
                })
                .collect(),
            failed: report
                .failed_ordered()
                .into_iter()
                .map(|failed| FailedJson {
                    adapter: &failed.adapter,
                    command: &failed.command,
                    reason: failed.reason,
                    message: &failed.message,
                })
                .collect(),
            skipped: report
                .skipped_ordered()
                .into_iter()
                .map(|file| SkippedJson {
                    path: &file.path,
                    reason: file.reason,
                })
                .collect(),
            batched: report
                .batched_ordered()
                .into_iter()
                .map(|batched| BatchedJson {
                    adapter: &batched.adapter,
                    batches: batched.batches,
                })
                .collect(),
            rule_map: RuleMapJson {
                not_covered: report
                    .not_covered_ordered()
                    .into_iter()
                    .map(|gap| NotCoveredJson {
                        provider: &gap.provider,
                        tool_version: gap.tool_version.as_deref(),
                        reason: gap.reason,
                    })
                    .collect(),
                unknown_rules: report
                    .unknown_rules_ordered()
                    .into_iter()
                    .map(|unknown| UnknownRuleJson {
                        provider: &unknown.provider,
                        rule: &unknown.rule,
                    })
                    .collect(),
            },
            fix_passes: report.fix_passes,
            next: report
                .next
                .iter()
                .map(|next| next.command.as_str())
                .collect(),
        }
    }
}

/// The name of a severity in both views.
pub(super) const fn severity_name(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Info => "info",
    }
}

/// A handle on a finding: `provider:rule:path:line:column`, as far as the position goes. It is
/// unique among findings with a position as long as a provider does not report one rule twice at
/// one place. It is not unique for findings without a position: two findings of one provider and
/// rule with no location, or with a file and no region, share it.
fn id(diagnostic: &Diagnostic) -> String {
    let mut id = format!("{}:{}", diagnostic.provider, diagnostic.rule);
    if let Some(location) = &diagnostic.location {
        id = format!("{id}:{}", location.path);
        if let Some(region) = location.region {
            id = format!("{id}:{}", region.start_line);
            if let Some(column) = region.start_column {
                id = format!("{id}:{column}");
            }
        }
    }
    id
}

impl<'a> DiagnosticJson<'a> {
    fn new(diagnostic: &'a Diagnostic) -> Self {
        Self {
            id: id(diagnostic),
            rule: &diagnostic.rule,
            central_rule: diagnostic.central(),
            severity: severity_name(diagnostic.severity),
            message: &diagnostic.message,
            provider: &diagnostic.provider,
            location: diagnostic.location.as_ref().map(|location| {
                let region = location.region;
                LocationJson {
                    path: &location.path,
                    line: region.map(|region| region.start_line.get()),
                    column: region
                        .and_then(|region| region.start_column)
                        .map(|c| c.get()),
                    end_line: region.map(end_line),
                    end_column: region.and_then(|region| region.end_column).map(|c| c.get()),
                }
            }),
            fix: diagnostic.fix.as_ref().map(|fix| FixJson {
                safe: match fix.safety() {
                    Safety::Safe => true,
                    Safety::Unsafe => false,
                },
                summary: fix.description(),
                edits: fix.edits().iter().map(EditJson::new).collect(),
            }),
        }
    }
}

/// The last line of a region, which is its first when the provider gave no end.
const fn end_line(region: Region) -> u32 {
    match region.end_line {
        Some(end) => end.get(),
        None => region.start_line.get(),
    }
}

impl<'a> EditJson<'a> {
    fn new(edit: &'a Edit) -> Self {
        Self {
            path: &edit.path,
            line: edit.region.start_line.get(),
            column: edit.region.start_column.map(|c| c.get()),
            end_line: end_line(edit.region),
            end_column: edit.region.end_column.map(|c| c.get()),
            text: &edit.text,
        }
    }
}
