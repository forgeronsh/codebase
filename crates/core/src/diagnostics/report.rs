//! A diagnostics result: the findings of one command, what it checked, and what to run next. The
//! terminal view ([`super::terminal`]) and the JSON document ([`super::json`]) are two forms of it.
//!
//! The core reads no file: the binary hands over the text of the files the findings point to
//! ([`Report::source`]), and a finding whose file was not given is shown without an excerpt.
//! Likewise it names no file type: the command says which files no provider covered, and of which
//! type ([`Report::uncovered`]), which files discovery left out ([`Report::skipped`]), and which
//! providers gave no result ([`Report::failed`]).

use std::collections::{BTreeMap, BTreeSet};

use super::{Diagnostic, Safety, Severity};

/// A command a person or an agent may run next, with a short note when it needs care.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Next {
    /// The full command line (`codebase lint --fix`).
    pub command: String,
    /// What to do before running it, for a person.
    pub note: Option<String>,
}

impl Next {
    /// A command with no note.
    #[must_use]
    pub fn new(command: impl Into<String>) -> Self {
        Self {
            command: command.into(),
            note: None,
        }
    }

    /// The same command, with a note.
    #[must_use]
    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }
}

/// A file that no provider covered for the command, so that it is listed rather than skipped in
/// silence. It is information: it changes neither [`Report::ok`] nor the exit code.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Uncovered {
    /// The path, relative to the root.
    pub path: String,
    /// Its file type (`dockerfile`, `markdown`), given by the command, never guessed here.
    pub file_type: String,
}

/// Why discovery left a file out. Spelled once, here: the JSON document and the terminal view
/// write these strings as they are.
pub mod skip {
    /// The path goes through a link, so reading it could leave the repository.
    pub const LINK: &str = "link";
    /// The path is not valid UTF-8.
    pub const NOT_UTF8: &str = "not_utf8";
    /// A part of the path is more than a name on some platform (`\`, `:` or NUL).
    pub const INVALID_PART: &str = "invalid_part";
    /// The repository's `.codebase/ignore.toml` leaves the file out of this intention.
    pub const IGNORED: &str = "ignored";
}

/// A file that discovery left out on purpose, so that it is listed rather than skipped in
/// silence (CB-62). It is information: it changes neither [`Report::ok`] nor the exit code. It is
/// not an [`Uncovered`] file, which no provider covers by its type: Codebase did not look at
/// this one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Skipped {
    /// The path, relative to the root with `/`; each invalid byte of a path that is not UTF-8 is
    /// written as U+FFFD.
    pub path: String,
    /// One of the constants of [`skip`].
    pub reason: &'static str,
}

/// Why a provider gave no result. Spelled once, here: the JSON document and the terminal view
/// write these strings as they are.
pub mod reason {
    /// The provider's executable cannot be found.
    pub const NOT_FOUND: &str = "not_found";
    /// The provider's executable was found but cannot be started.
    pub const START: &str = "start";
    /// The provider ran past the timeout.
    pub const TIMEOUT: &str = "timeout";
    /// The provider printed more than the output limit.
    pub const OUTPUT_LIMIT: &str = "output_limit";
    /// The provider ended with an exit code other than 0 or 1, or without one.
    pub const EXIT_CODE: &str = "exit_code";
    /// The provider's output cannot be read in full.
    pub const UNREADABLE: &str = "unreadable";
}

/// A provider that gave no result for the command. The others' findings are still in the
/// report, but the command did not check everything: it fails, whatever they found.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FailedProvider {
    /// The adapter that runs the provider.
    pub adapter: String,
    /// The command line that was run, cut as an error message cuts it.
    pub command: String,
    /// One of the constants of [`reason`].
    pub reason: &'static str,
    /// What went wrong, for a person.
    pub message: String,
}

/// A file-scoped provider that ran more than once because its file list passed the command-line
/// budget (decision CB-65). A tool whose check of a file depends on the others it is given sees
/// only its batch, so its findings can differ from those of a single run.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Batched {
    /// The adapter that runs the provider.
    pub adapter: String,
    /// How many runs it took, at least 2.
    pub batches: u32,
}

/// Why the rule map gives no central name for a provider. Spelled once, here: the JSON document
/// and the terminal view write these strings as they are.
pub mod not_covered {
    /// The map holds no rule of this tool.
    pub const TOOL_NOT_IN_MAP: &str = "tool_not_in_map";
    /// The map was not written for this version of the tool.
    pub const VERSION_NOT_COVERED: &str = "version_not_covered";
    /// The version of the tool could not be read, so the map cannot speak for it.
    pub const VERSION_UNKNOWN: &str = "version_unknown";
}

/// A provider whose findings got no central rule, and why. Information: it changes neither
/// [`Report::ok`] nor the exit code.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NotCovered {
    /// The provider, as its findings name it.
    pub provider: String,
    /// The version it printed, when it could be read.
    pub tool_version: Option<String>,
    /// One of the constants of [`not_covered`].
    pub reason: &'static str,
}

/// A native rule that the rule map did not know for a provider and version it covers: its
/// findings have no central rule. Information, like [`NotCovered`].
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct UnknownRule {
    /// The provider, as its findings name it.
    pub provider: String,
    /// The provider's own id of the rule.
    pub rule: String,
}

/// What the rule map could not do for a result, so that the central rules of its findings are
/// never taken for the whole truth.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuleMapNotes {
    /// The providers the map does not cover, in any order: the views sort them.
    pub not_covered: Vec<NotCovered>,
    /// The native rules the map does not know, in any order: the views sort them.
    pub unknown_rules: Vec<UnknownRule>,
}

/// The result of one command that produces diagnostics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// The version of codebase that produced it.
    pub tool_version: String,
    /// The findings, in any order: the views sort them.
    pub diagnostics: Vec<Diagnostic>,
    /// How many files the providers checked.
    pub files_checked: u32,
    /// Whether the providers gave no count of files (clippy prints none): the terminal view then
    /// does not print one, and `files_checked` stays 0 in the JSON document.
    pub files_unknown: bool,
    /// How long the command took.
    pub duration_ms: u64,
    /// The text of the files the findings point to, by path.
    pub sources: BTreeMap<String, String>,
    /// The paths whose text was not read because they resolve outside the root: the terminal
    /// view says so under their findings. Not part of the JSON document.
    pub refused_sources: BTreeSet<String>,
    /// The commands to suggest, first the most useful. Given by the command, never guessed here.
    pub next: Vec<Next>,
    /// The files no provider covered, in any order: the views sort them.
    pub uncovered: Vec<Uncovered>,
    /// The files discovery left out, in any order: the views sort them.
    pub skipped: Vec<Skipped>,
    /// The providers that gave no result, in any order: the views sort them.
    pub failed: Vec<FailedProvider>,
    /// The providers that ran in several batches, in any order: the views sort them. Information:
    /// it changes neither [`Report::ok`] nor the exit code.
    pub batched: Vec<Batched>,
    /// What the rule map did not cover or know ([`Report::central_rules`]).
    pub rule_map: RuleMapNotes,
    /// How many passes the fix made before the check that gave this result: 0 when no fix ran
    /// (a command that fixes repeats its fix while a pass changes files, up to a fixed number).
    pub fix_passes: u32,
}

/// The exit code when the command could not give the full result.
const INCOMPLETE: u8 = 2;

/// The counts both views give under the findings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Findings of severity error.
    pub errors: u32,
    /// Findings of severity warning.
    pub warnings: u32,
    /// Findings of severity info.
    pub infos: u32,
    /// Distinct files with at least one finding.
    pub files_with_findings: u32,
    /// Findings with a safe fix.
    pub fixable_safe: u32,
    /// Findings with an unsafe fix.
    pub fixable_unsafe: u32,
    /// Findings per provider, by provider name.
    pub by_provider: BTreeMap<String, u32>,
}

impl Report {
    /// A result with these findings and nothing checked yet.
    #[must_use]
    pub fn new(tool_version: impl Into<String>, diagnostics: Vec<Diagnostic>) -> Self {
        Self {
            tool_version: tool_version.into(),
            diagnostics,
            files_checked: 0,
            files_unknown: false,
            duration_ms: 0,
            sources: BTreeMap::new(),
            refused_sources: BTreeSet::new(),
            next: Vec::new(),
            uncovered: Vec::new(),
            skipped: Vec::new(),
            failed: Vec::new(),
            batched: Vec::new(),
            rule_map: RuleMapNotes::default(),
            fix_passes: 0,
        }
    }

    /// The same result, with the number of files checked.
    #[must_use]
    pub const fn files_checked(mut self, files: u32) -> Self {
        self.files_checked = files;
        self
    }

    /// The same result, marked as having no count of files checked.
    #[must_use]
    pub const fn files_checked_unknown(mut self) -> Self {
        self.files_unknown = true;
        self
    }

    /// The same result, with its duration.
    #[must_use]
    pub const fn duration_ms(mut self, duration_ms: u64) -> Self {
        self.duration_ms = duration_ms;
        self
    }

    /// The same result, with the text of one file.
    #[must_use]
    pub fn source(mut self, path: impl Into<String>, text: impl Into<String>) -> Self {
        self.sources.insert(path.into(), text.into());
        self
    }

    /// The same result, noting that the text of one file was refused: it resolves outside the
    /// root.
    #[must_use]
    pub fn refused_source(mut self, path: impl Into<String>) -> Self {
        self.refused_sources.insert(path.into());
        self
    }

    /// The same result, with one more suggested command.
    #[must_use]
    pub fn next(mut self, next: Next) -> Self {
        self.next.push(next);
        self
    }

    /// The same result, with one more file that no provider covered.
    #[must_use]
    pub fn uncovered(mut self, path: impl Into<String>, file_type: impl Into<String>) -> Self {
        self.uncovered.push(Uncovered {
            path: path.into(),
            file_type: file_type.into(),
        });
        self
    }

    /// The same result, with one more file that discovery left out.
    #[must_use]
    pub fn skipped(mut self, path: impl Into<String>, reason: &'static str) -> Self {
        self.skipped.push(Skipped {
            path: path.into(),
            reason,
        });
        self
    }

    /// The same result, with one more provider that gave no result.
    #[must_use]
    pub fn failed(mut self, failed: FailedProvider) -> Self {
        self.failed.push(failed);
        self
    }

    /// The same result, noting that a provider ran in `batches` batches.
    #[must_use]
    pub fn batched(mut self, adapter: impl Into<String>, batches: u32) -> Self {
        self.batched.push(Batched {
            adapter: adapter.into(),
            batches,
        });
        self
    }

    /// The providers that ran in several batches, by adapter name.
    #[must_use]
    pub fn batched_ordered(&self) -> Vec<&Batched> {
        let mut ordered: Vec<&Batched> = self.batched.iter().collect();
        ordered.sort();
        ordered
    }

    /// The providers the rule map does not cover, by provider name.
    #[must_use]
    pub fn not_covered_ordered(&self) -> Vec<&NotCovered> {
        let mut ordered: Vec<&NotCovered> = self.rule_map.not_covered.iter().collect();
        ordered.sort();
        ordered
    }

    /// The native rules the rule map does not know, by provider, then rule.
    #[must_use]
    pub fn unknown_rules_ordered(&self) -> Vec<&UnknownRule> {
        let mut ordered: Vec<&UnknownRule> = self.rule_map.unknown_rules.iter().collect();
        ordered.sort();
        ordered
    }

    /// The failed providers by adapter name, then command.
    #[must_use]
    pub fn failed_ordered(&self) -> Vec<&FailedProvider> {
        let mut ordered: Vec<&FailedProvider> = self.failed.iter().collect();
        ordered.sort();
        ordered
    }

    /// The uncovered files by path, then type.
    #[must_use]
    pub fn uncovered_ordered(&self) -> Vec<&Uncovered> {
        let mut ordered: Vec<&Uncovered> = self.uncovered.iter().collect();
        ordered.sort();
        ordered
    }

    /// The skipped files by path, then reason.
    #[must_use]
    pub fn skipped_ordered(&self) -> Vec<&Skipped> {
        let mut ordered: Vec<&Skipped> = self.skipped.iter().collect();
        ordered.sort();
        ordered
    }

    /// How many skipped files each reason has, by reason.
    #[must_use]
    pub fn skipped_by_reason(&self) -> BTreeMap<&str, u32> {
        let mut counts = BTreeMap::new();
        for file in &self.skipped {
            *counts.entry(file.reason).or_default() += 1;
        }
        counts
    }

    /// How many uncovered files each file type has, by type.
    #[must_use]
    pub fn uncovered_by_type(&self) -> BTreeMap<&str, u32> {
        let mut counts = BTreeMap::new();
        for file in &self.uncovered {
            *counts.entry(file.file_type.as_str()).or_default() += 1;
        }
        counts
    }

    /// The findings in the order both views show them: by path, then position; a finding without
    /// a file comes last. The sort is stable, so equal positions keep the order they were given.
    #[must_use]
    pub fn ordered(&self) -> Vec<&Diagnostic> {
        let mut ordered: Vec<&Diagnostic> = self.diagnostics.iter().collect();
        ordered.sort_by_key(|diagnostic| {
            diagnostic.location.as_ref().map_or((1, None), |location| {
                let position = location
                    .region
                    .map(|region| (region.start_line, region.start_column));
                (0, Some((location.path.as_str(), position)))
            })
        });
        ordered
    }

    /// The counts of the findings.
    #[must_use]
    pub fn summary(&self) -> Summary {
        let mut summary = Summary::default();
        let mut files = BTreeSet::new();
        for diagnostic in &self.diagnostics {
            match diagnostic.severity {
                Severity::Error => summary.errors += 1,
                Severity::Warning => summary.warnings += 1,
                Severity::Info => summary.infos += 1,
            }
            if let Some(location) = &diagnostic.location {
                files.insert(location.path.as_str());
            }
            match diagnostic.fix.as_ref().map(super::Fix::safety) {
                Some(Safety::Safe) => summary.fixable_safe += 1,
                Some(Safety::Unsafe) => summary.fixable_unsafe += 1,
                None => {}
            }
            *summary
                .by_provider
                .entry(diagnostic.provider.clone())
                .or_default() += 1;
        }
        summary.files_with_findings = u32::try_from(files.len()).unwrap_or(u32::MAX);
        summary
    }

    /// Whether the result passes: no finding of severity error and no provider that failed. Warnings
    /// alone pass, by decision CB-35: a warning never stops a build; a threshold may come later as
    /// an option. A failed provider never passes (CB-64): the result shows a run that was not
    /// complete as checked.
    #[must_use]
    pub fn ok(&self) -> bool {
        self.failed.is_empty() && !self.has_error()
    }

    /// The exit code of the command: 2 when a provider failed, even if the others found nothing
    /// (CB-64); otherwise 0 when it passes, warnings alone included (CB-35), 1 when an error was
    /// found.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        if self.failed.is_empty() {
            u8::from(self.has_error())
        } else {
            INCOMPLETE
        }
    }

    fn has_error(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error)
    }
}
