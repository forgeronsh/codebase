//! `.codebase/ignore.toml`: the paths an intention does not check.
//!
//! One section per intention (`[format]`, `[lint]`), and `[all]` for every intention. Each has
//! `paths`, patterns written as in a `.gitignore` at the root of the repository: a folder ends
//! with `/`, `!` brings a path back, and a later pattern wins over an earlier one. A section
//! that names no intention Codebase knows is refused, so that a typo does not leave files in.

use std::ops::Range;

use serde::Deserialize;

/// The file, in the folder `.codebase`.
pub const IGNORE_FILE: &str = "ignore.toml";

/// The section whose paths every intention leaves out.
pub const ALL: &str = "all";

/// The paths each intention leaves out, parsed and checked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ignore {
    all: Vec<String>,
    format: Vec<String>,
    lint: Vec<String>,
}

/// Why `.codebase/ignore.toml` is refused, with the line when the parser located it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoreError {
    line: Option<usize>,
    message: String,
}

impl IgnoreError {
    /// The line of the problem, counted from 1, when the parser located it.
    #[must_use]
    pub const fn line(&self) -> Option<usize> {
        self.line
    }

    /// What is wrong, without the line.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for IgnoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Some(line) => write!(f, "line {line}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for IgnoreError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    #[serde(default)]
    all: Section,
    #[serde(default)]
    format: Section,
    #[serde(default)]
    lint: Section,
}

#[derive(Default, Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "a table with `paths`, a list of patterns"
)]
struct Section {
    #[serde(default)]
    paths: Vec<String>,
}

impl Ignore {
    /// Parses and checks the text of `.codebase/ignore.toml`.
    ///
    /// # Errors
    ///
    /// An [`IgnoreError`] for text that is not TOML, for a section other than `all`, `format`
    /// and `lint`, for a field other than `paths`, or for `paths` that is not a list of strings.
    pub fn parse(source: &str) -> Result<Self, IgnoreError> {
        let document: Document = toml::from_str(source).map_err(|error| IgnoreError {
            line: error.span().map(|span| line_of(source, &span)),
            message: error.message().trim_end().to_owned(),
        })?;
        Ok(Self {
            all: document.all.paths,
            format: document.format.paths,
            lint: document.lint.paths,
        })
    }

    /// The patterns that `intention` leaves out, in the order git reads them: those of `[all]`,
    /// then its own, so that its own may bring back a path with `!`. Blank patterns and
    /// comments (a pattern that starts with `#`) are dropped. An intention without a section
    /// has the patterns of `[all]` only.
    #[must_use]
    pub fn patterns(&self, intention: &str) -> Vec<&str> {
        let own: &[String] = match intention {
            "format" => &self.format,
            "lint" => &self.lint,
            _ => &[],
        };
        self.all
            .iter()
            .chain(own)
            .map(String::as_str)
            .filter(|pattern| !pattern.trim().is_empty() && !pattern.starts_with('#'))
            .collect()
    }
}

fn line_of(source: &str, span: &Range<usize>) -> usize {
    source
        .get(..span.start)
        .map_or(0, |before| before.matches('\n').count())
        + 1
}

#[cfg(test)]
mod tests;
