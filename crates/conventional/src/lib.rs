//! Conventional Commits through commitlint, without I/O of its own.
//!
//! Codebase builds no checker of Conventional Commits: it runs commitlint, the tool that exists
//! (decision CB-178), and maps what commitlint reports into its own result. This crate holds
//! what is Codebase's in that:
//!
//! - the configuration and the formatter it gives commitlint ([`CONFIG`], [`FORMATTER`]), never
//!   the repository's own configuration, and the command line that names them ([`arguments`]);
//! - the mapping of commitlint's report into a [`Verdict`], or into [`NoVerdict`] when
//!   commitlint gave no verdict ([`verdict`]);
//! - what a range of commits comes to, each commit with its verdict or the reason it has none,
//!   and what to tell about it ([`range_outcome`], [`range_report`]).
//!
//! The reader of commitlint's output is `codebase_core::output::commitlint` (decision CB-179).
//! Running commitlint, and writing the two files where it can read them, is the command's job.
//!
//! The rule of this crate: a message is accepted only on a verdict that was obtained and read in
//! full. Everything else, an empty message included, is [`NoVerdict`].

use std::ffi::OsString;
use std::path::Path;

use codebase_core::output::{Status, commitlint};

/// The program that runs commitlint: found in `node_modules/.bin` of the repository, or on the
/// `PATH`. Installing it is the repository's own job (`package.json`, decision CB-73).
pub const EXECUTABLE: &str = "commitlint";

/// The name of the configuration file commitlint is given.
pub const CONFIG_FILE: &str = "commitlint.config.cjs";

/// The configuration Codebase gives commitlint: config-conventional, unchanged.
pub const CONFIG: &str = include_str!("../commitlint/commitlint.config.cjs");

/// The name of the formatter file commitlint is given.
pub const FORMATTER_FILE: &str = "formatter.mjs";

/// The formatter Codebase gives commitlint: the report as one JSON document.
pub const FORMATTER: &str = include_str!("../commitlint/formatter.mjs");

/// The arguments of commitlint for the message in `message`, with the configuration in `config`
/// and the formatter in `formatter` (the files [`CONFIG`] and [`FORMATTER`] were written to).
///
/// `--config` makes commitlint load that file alone, so a commitlint configuration of the
/// repository, in a file or in its `package.json`, changes nothing. Each value is joined to its
/// option with `=`, so that a path that starts with `-` is never taken for an option.
#[must_use]
pub fn arguments(config: &Path, formatter: &Path, message: &Path) -> Vec<OsString> {
    [
        ("--config=", config),
        ("--format=", formatter),
        ("--edit=", message),
    ]
    .into_iter()
    .map(|(option, path)| {
        let mut argument = OsString::from(option);
        argument.push(path);
        argument
    })
    .collect()
}

/// How serious a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// The rule failed: the message is refused.
    Error,
    /// The rule only warns: the message is accepted.
    Warning,
}

/// A rule of commitlint that did not hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// Whether it refuses the message.
    pub level: Level,
    /// The rule's name (`type-case`).
    pub rule: String,
    /// What commitlint says about it (`type must be lower-case`).
    pub message: String,
}

/// commitlint's verdict on a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// No rule failed. The warnings, if any, are for the person.
    Accepted {
        /// The rules that warn.
        warnings: Vec<Finding>,
    },
    /// At least one rule failed.
    Refused {
        /// The failed rules, then the warnings, in commitlint's order.
        findings: Vec<Finding>,
        /// The message commitlint checked.
        message: String,
    },
}

/// Why commitlint gave no verdict. Never an acceptance.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NoVerdict {
    /// Its output cannot be read in full, or commitlint did not end normally.
    #[error("commitlint {0}")]
    Output(commitlint::Error),
    /// It linted no message: the file is empty, and commitlint says nothing about an empty
    /// message.
    #[error("commitlint linted no message: the message file is empty")]
    NothingLinted,
    /// It linted more than one message, when it was given one.
    #[error("commitlint linted {0} messages, and was given one")]
    TooMany(usize),
}

/// Maps what commitlint printed on stdout, given how it ended, into its verdict on the one
/// message it was given.
///
/// # Errors
///
/// [`NoVerdict`] whenever there is no verdict to give.
pub fn verdict(status: Status, stdout: &[u8]) -> Result<Verdict, NoVerdict> {
    let report = commitlint::read(status, stdout).map_err(NoVerdict::Output)?;
    let count = report.results.len();
    let mut results = report.results.into_iter();
    let (Some(linted), None) = (results.next(), results.next()) else {
        return Err(if count == 0 {
            NoVerdict::NothingLinted
        } else {
            NoVerdict::TooMany(count)
        });
    };
    let finding = |level: Level| {
        move |rule: commitlint::Rule| Finding {
            level,
            rule: rule.name,
            message: rule.message,
        }
    };
    let mut findings: Vec<Finding> = linted
        .errors
        .into_iter()
        .map(finding(Level::Error))
        .collect();
    let warnings: Vec<Finding> = linted
        .warnings
        .into_iter()
        .map(finding(Level::Warning))
        .collect();
    if findings.is_empty() {
        return Ok(Verdict::Accepted { warnings });
    }
    findings.extend(warnings);
    Ok(Verdict::Refused {
        findings,
        message: linted.input,
    })
}

/// A commit of a range and commitlint's verdict on its message, or why there is none. A range is
/// checked one message at a time, by the same [`verdict`], so that each finding is the verdict of
/// one commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    /// The commit, by its short hash.
    pub commit: String,
    /// The verdict, or the reason there is none.
    pub result: Result<Verdict, String>,
}

/// What a range comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeOutcome {
    /// Every message was accepted.
    Accepted,
    /// At least one message was refused.
    Refused,
    /// Some message has no verdict, and none was refused.
    NoVerdict,
}

/// What the range comes to: refused when any message is refused, whatever else is missing; no
/// verdict when one is missing and none is refused; accepted only when every message was
/// accepted on a verdict that was obtained and read.
#[must_use]
pub fn range_outcome(checked: &[Checked]) -> RangeOutcome {
    let refused = |item: &Checked| matches!(item.result, Ok(Verdict::Refused { .. }));
    if checked.iter().any(refused) {
        RangeOutcome::Refused
    } else if checked.iter().any(|item| item.result.is_err()) {
        RangeOutcome::NoVerdict
    } else {
        RangeOutcome::Accepted
    }
}

/// What to tell the person about the range: each commit that has something to say, by its short
/// hash, then, unless every message was accepted, how many were checked, refused and left
/// without a verdict. Nothing when all were accepted without a warning.
#[must_use]
pub fn range_report(checked: &[Checked]) -> String {
    let mut text = String::new();
    // The commits without a verdict, by reason: a reason every commit shares is told once.
    let mut missing: Vec<(&str, Vec<&str>)> = Vec::new();
    for item in checked {
        match &item.result {
            Ok(verdict) => text.push_str(&verdict.report_for(&item.commit)),
            Err(reason) => {
                if let Some((_, commits)) = missing.iter_mut().find(|(known, _)| known == reason) {
                    commits.push(&item.commit);
                } else {
                    missing.push((reason, vec![&item.commit]));
                }
            }
        }
    }
    for (reason, commits) in missing {
        let named: Vec<String> = commits.iter().map(|commit| neutral(commit)).collect();
        text.push_str(&format!(
            "codebase: no verdict on {} {}: {}\n",
            if commits.len() == 1 {
                "commit"
            } else {
                "commits"
            },
            named.join(", "),
            // The reason may hold lines (what commitlint said on stderr): they stay lines.
            reason.lines().map(neutral).collect::<Vec<_>>().join("\n")
        ));
    }
    if range_outcome(checked) != RangeOutcome::Accepted {
        let refused = checked
            .iter()
            .filter(|item| matches!(item.result, Ok(Verdict::Refused { .. })))
            .count();
        let missing = checked.iter().filter(|item| item.result.is_err()).count();
        text.push_str(&format!(
            "codebase: {} checked, {refused} refused, {missing} without a verdict\n",
            count(checked.len(), "commit")
        ));
    }
    text
}

impl Verdict {
    /// Whether commitlint accepts the message.
    #[must_use]
    pub const fn is_accepted(&self) -> bool {
        matches!(self, Self::Accepted { .. })
    }

    /// What to tell the person: the rules, as commitlint names them and says them, and the
    /// message they are about, on lines of their own. Nothing when there is nothing to say.
    #[must_use]
    pub fn report(&self) -> String {
        self.render("commit message")
    }

    /// The same for a commit of a range, which the report names by its short hash.
    #[must_use]
    pub fn report_for(&self, commit: &str) -> String {
        self.render(&format!("commit {}", neutral(commit)))
    }

    /// The report about `subject`: `commit message`, or `commit 3f2a9c1`.
    fn render(&self, subject: &str) -> String {
        match self {
            Self::Accepted { warnings } if warnings.is_empty() => String::new(),
            Self::Accepted { warnings } => {
                let mut text = format!(
                    "codebase: {subject} accepted by commitlint ({})\n",
                    count(warnings.len(), "warning")
                );
                push_findings(&mut text, warnings);
                text
            }
            Self::Refused { findings, message } => {
                let errors = findings
                    .iter()
                    .filter(|finding| finding.level == Level::Error)
                    .count();
                let mut text = format!(
                    "codebase: {subject} refused by commitlint ({})\n",
                    count(errors, "error")
                );
                push_findings(&mut text, findings);
                text.push_str("the message:\n");
                for line in message.lines() {
                    text.push_str("  ");
                    text.push_str(&neutral(line));
                    text.push('\n');
                }
                text
            }
        }
    }
}

/// `1 error`, `2 errors`.
fn count(number: usize, noun: &str) -> String {
    format!("{number} {noun}{}", if number == 1 { "" } else { "s" })
}

fn push_findings(text: &mut String, findings: &[Finding]) {
    for finding in findings {
        let level = match finding.level {
            Level::Error => "error",
            Level::Warning => "warning",
        };
        text.push_str(&format!(
            "  {level} {}: {}\n",
            neutral(&finding.rule),
            neutral(&finding.message)
        ));
    }
}

/// `text` with every control character replaced, so that nothing commitlint printed, and nothing
/// of the message, can drive the terminal. A line of the text is one line of the report: a
/// message of several lines is shown line by line by the caller.
fn neutral(text: &str) -> String {
    text.chars()
        .map(|character| {
            if character.is_control() {
                '\u{fffd}'
            } else {
                character
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
