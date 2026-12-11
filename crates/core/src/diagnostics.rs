//! The diagnostics result family: what a lint, static analysis or security provider found, in
//! one shape whatever the provider. Its exchange form is SARIF 2.1.0 ([`sarif`]); a result
//! ([`report`]) is shown to a person by [`terminal`] and to an agent by [`json`].

use std::num::NonZeroU32;

pub mod json;
pub mod report;
pub mod rule_map;
pub mod sarif;
pub mod terminal;

/// How serious a diagnostic is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Severity {
    /// Must be fixed.
    Error,
    /// Should be looked at.
    Warning,
    /// For information only.
    Info,
}

/// A span in a file. Lines and columns start at 1, columns count Unicode scalar values (never
/// bytes or UTF-16 units), and the end column is exclusive, as in SARIF.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Region {
    /// The first line.
    pub start_line: NonZeroU32,
    /// The first column; absent when the provider gives only a line.
    pub start_column: Option<NonZeroU32>,
    /// The last line; absent means the first line.
    pub end_line: Option<NonZeroU32>,
    /// The column after the last character; absent when the provider gives no end.
    pub end_column: Option<NonZeroU32>,
}

impl Region {
    /// The whole of one line.
    #[must_use]
    pub const fn line(line: NonZeroU32) -> Self {
        Self {
            start_line: line,
            start_column: None,
            end_line: None,
            end_column: None,
        }
    }

    /// The same region, starting at `column`.
    #[must_use]
    pub const fn column(mut self, column: NonZeroU32) -> Self {
        self.start_column = Some(column);
        self
    }

    /// The same region, from `start` to `end` (exclusive) on its first line.
    #[must_use]
    pub const fn columns(mut self, start: NonZeroU32, end: NonZeroU32) -> Self {
        self.start_column = Some(start);
        self.end_column = Some(end);
        self
    }

    /// The same region, ending on `line` before `column`.
    #[must_use]
    pub const fn to(mut self, line: NonZeroU32, column: NonZeroU32) -> Self {
        self.end_line = Some(line);
        self.end_column = Some(column);
        self
    }
}

/// Where a diagnostic is: a file, and a region of it when the provider gives one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Location {
    /// The file, relative to the root, with `/` separators and no `.` or `..` segment (SARIF
    /// refuses one).
    pub path: String,
    /// The span in the file; absent when the provider names only the file.
    pub region: Option<Region>,
}

impl Location {
    /// A whole file.
    #[must_use]
    pub fn file(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            region: None,
        }
    }

    /// The same location, narrowed to a region.
    #[must_use]
    pub const fn region(mut self, region: Region) -> Self {
        self.region = Some(region);
        self
    }
}

/// Whether a fix may be applied without a person reading it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Safety {
    /// The provider says it keeps the meaning of the code.
    Safe,
    /// It may change the meaning: a person decides.
    Unsafe,
}

/// One text edit: the region is replaced by the text (an empty region inserts it).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Edit {
    /// The file to edit, relative to the root, with `/` separators and no `.` or `..` segment
    /// (SARIF refuses one).
    pub path: String,
    /// What is replaced.
    pub region: Region,
    /// What replaces it.
    pub text: String,
}

impl Edit {
    /// Replaces `region` of `path` with `text`.
    #[must_use]
    pub fn new(path: impl Into<String>, region: Region, text: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            region,
            text: text.into(),
        }
    }
}

/// A fix the provider proposes: at least one edit, so that it always has a SARIF form, and the
/// edits of a file kept together, so that it reads back from SARIF in the same order.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Fix {
    safety: Safety,
    description: Option<String>,
    edits: Vec<Edit>,
}

impl Fix {
    /// A fix of one edit.
    #[must_use]
    pub fn new(safety: Safety, edit: Edit) -> Self {
        Self {
            safety,
            description: None,
            edits: vec![edit],
        }
    }

    /// The same fix with one more edit, placed after the last edit of the same file.
    #[must_use]
    pub fn with_edit(mut self, edit: Edit) -> Self {
        let at = self
            .edits
            .iter()
            .rposition(|other| other.path == edit.path)
            .map_or(self.edits.len(), |last| last + 1);
        self.edits.insert(at, edit);
        self
    }

    /// The same fix, with what it does said for a person.
    #[must_use]
    pub fn described(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Whether it may be applied without a person.
    #[must_use]
    pub const fn safety(&self) -> Safety {
        self.safety
    }

    /// What it does, when the provider says.
    #[must_use]
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    /// Its edits, never empty, those of a file together.
    #[must_use]
    pub fn edits(&self) -> &[Edit] {
        &self.edits
    }
}

/// One finding of a provider.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Diagnostic {
    /// The provider that found it (`oxlint`, `clippy`, ...).
    pub provider: String,
    /// The provider's own id of the rule.
    pub rule: String,
    /// How serious it is.
    pub severity: Severity,
    /// What is wrong, as the provider said it.
    pub message: String,
    /// Where it is; absent when the provider gives no position at all.
    pub location: Option<Location>,
    /// The fix the provider proposes, if any.
    pub fix: Option<Fix>,
    /// The central rule of the equivalence class of `rule`. Private on purpose: only the rule map
    /// sets it ([`rule_map`]), never a provider's output, so that it cannot claim one.
    central: Option<String>,
    /// The commit it was found in, when the provider scans commits: an object id the reader
    /// checked. The sentence of the message may say it too, for a person; nothing reads it back.
    pub commit: Option<String>,
}

impl Diagnostic {
    /// A finding with no location and no fix.
    #[must_use]
    pub fn new(
        provider: impl Into<String>,
        rule: impl Into<String>,
        severity: Severity,
        message: impl Into<String>,
    ) -> Self {
        Self {
            provider: provider.into(),
            rule: rule.into(),
            severity,
            message: message.into(),
            location: None,
            fix: None,
            central: None,
            commit: None,
        }
    }

    /// The same finding, at a location.
    #[must_use]
    pub fn at(mut self, location: Location) -> Self {
        self.location = Some(location);
        self
    }

    /// The same finding, in a commit.
    #[must_use]
    pub fn in_commit(mut self, id: impl Into<String>) -> Self {
        self.commit = Some(id.into());
        self
    }

    /// The same finding, with a fix.
    #[must_use]
    pub fn with_fix(mut self, fix: Fix) -> Self {
        self.fix = Some(fix);
        self
    }
}
