//! A diagnostics result as text for a person, per the spike 08 style guide: the anatomy of a
//! diagnostic (head, arrow line, excerpt, fix), a two-line summary, then the commands to run next.
//!
//! The findings and the summary go to stdout; the `Next:` lines go to stderr, so that a redirected
//! result holds no suggestion. Colour uses the eight basic ANSI colours with bold and dim, and is
//! never the only carrier of meaning: without it the text is the same, escapes removed. Every
//! symbol is one cell wide; source text is measured with its Unicode cell widths (a tab counts as
//! four cells), so that carets land under the cause. Text from providers and files never reaches
//! the terminal raw: control characters are replaced, so a scanned file cannot send an escape, and
//! bidi controls are shown as their code (`<U+202E>`), so a line never reads in an order other
//! than its bytes ("trojan source", CB-36).
//!
//! A warning is shown as a warning in every view, never as a failure: only errors fail (CB-35).
//! Files that no provider covered close the result, quiet included, one line per file type with
//! its count: they are listed, never skipped in silence (spike 09, CB-11), and never fail.

use unicode_width::UnicodeWidthChar;

use super::json::severity_name;
use super::report::{Report, Summary};
use super::{Diagnostic, Fix, Region, Safety, Severity};

/// How much the view says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Every finding with its excerpt and fix, the summary, and what to run next.
    Normal,
    /// One line per finding, then one per type of uncovered file; nothing at all for a clean
    /// result that covered every file.
    Quiet,
}

/// How the text is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    /// ANSI colours, bold and dim.
    pub color: bool,
    /// ASCII symbols instead of Unicode ones.
    pub ascii: bool,
}

/// The view, split by stream.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rendered {
    /// The result: findings and summary.
    pub stdout: String,
    /// The suggestions: the `Next:` lines.
    pub stderr: String,
}

/// The `--color` option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorChoice {
    /// Decided by the environment.
    Auto,
    /// Always, whatever the environment says.
    Always,
    /// Never.
    Never,
}

/// What decides colour for one stream: the option, the environment variables, and whether the
/// stream is a terminal. The binary reads them; the decision is [`color_enabled`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColorEnv<'a> {
    /// The `--color` option.
    pub choice: ColorChoice,
    /// `NO_COLOR`.
    pub no_color: Option<&'a str>,
    /// `CLICOLOR_FORCE`.
    pub clicolor_force: Option<&'a str>,
    /// `FORCE_COLOR`.
    pub force_color: Option<&'a str>,
    /// `TERM`.
    pub term: Option<&'a str>,
    /// Whether the stream is a terminal.
    pub is_terminal: bool,
}

/// Whether to colour a stream, in the order of the style guide (section 7): the option, then a
/// non-empty `NO_COLOR`, then `CLICOLOR_FORCE` or `FORCE_COLOR` other than `0`, then no colour
/// off a terminal or under `TERM=dumb`.
#[must_use]
pub fn color_enabled(env: &ColorEnv<'_>) -> bool {
    let set = |value: Option<&str>| value.is_some_and(|value| !value.is_empty());
    let forced = |value: Option<&str>| set(value) && value != Some("0");
    match env.choice {
        ColorChoice::Always => true,
        ColorChoice::Never => false,
        ColorChoice::Auto => {
            if set(env.no_color) {
                false
            } else if forced(env.clicolor_force) || forced(env.force_color) {
                true
            } else {
                env.is_terminal && env.term != Some("dumb")
            }
        }
    }
}

/// Renders the result.
#[must_use]
pub fn render(report: &Report, mode: Mode, style: Style) -> Rendered {
    let painter = Painter::new(style);
    match mode {
        Mode::Quiet => Rendered {
            stdout: report
                .ordered()
                .into_iter()
                .map(|diagnostic| painter.quiet_line(diagnostic) + "\n")
                .chain(painter.uncovered(report, ""))
                .chain(painter.skipped(report, ""))
                .chain(painter.batched(report))
                .chain(painter.failed(report))
                .collect(),
            stderr: String::new(),
        },
        Mode::Normal => {
            let ordered = report.ordered();
            let most_useful = ordered
                .iter()
                .position(|diagnostic| is_safe_error(diagnostic));
            let mut blocks: Vec<String> = ordered
                .into_iter()
                .enumerate()
                .map(|(index, diagnostic)| {
                    painter.diagnostic(report, diagnostic, most_useful == Some(index))
                })
                .collect();
            blocks.push(
                painter.summary(report)
                    + &painter.rule_map(report).collect::<String>()
                    + &painter.fixed(report)
                    + &painter.batched(report).collect::<String>()
                    + &painter.failed(report).collect::<String>(),
            );
            let stderr = if report.diagnostics.is_empty() {
                String::new()
            } else {
                painter.next(report)
            };
            Rendered {
                stdout: blocks.join("\n"),
                stderr,
            }
        }
    }
}

/// An error with a safe fix: the first one shows its fix as a mini-diff, as the most useful.
fn is_safe_error(diagnostic: &Diagnostic) -> bool {
    diagnostic.severity == Severity::Error
        && diagnostic
            .fix
            .as_ref()
            .is_some_and(|fix| fix.safety() == Safety::Safe)
}

#[derive(Clone, Copy)]
enum Role {
    ErrorHead,
    Error,
    Warning,
    Success,
    Info,
    Dim,
}

impl Role {
    const fn code(self) -> &'static str {
        match self {
            Self::ErrorHead => "1;31",
            Self::Error => "31",
            Self::Warning => "33",
            Self::Success => "32",
            Self::Info => "36",
            Self::Dim => "2",
        }
    }

    const fn of(severity: Severity) -> Self {
        match severity {
            Severity::Error => Self::Error,
            Severity::Warning => Self::Warning,
            Severity::Info => Self::Info,
        }
    }
}

struct Symbols {
    success: &'static str,
    failure: &'static str,
    warning: &'static str,
    dot: &'static str,
    bar: &'static str,
    ellipsis: &'static str,
}

const UNICODE: Symbols = Symbols {
    success: "✓",
    failure: "✗",
    warning: "▲",
    dot: "·",
    bar: "│",
    ellipsis: "…",
};

const ASCII: Symbols = Symbols {
    success: "ok",
    failure: "x",
    warning: "!",
    dot: "-",
    bar: "|",
    ellipsis: "...",
};

/// Excerpts longer than this many lines keep their first and last two lines around an ellipsis.
const MAX_EXCERPT: u32 = 6;

/// How many cells a tab takes in an excerpt.
const TAB: usize = 4;

struct Painter {
    color: bool,
    ascii: bool,
    symbols: &'static Symbols,
}

impl Painter {
    const fn new(style: Style) -> Self {
        Self {
            color: style.color,
            ascii: style.ascii,
            symbols: if style.ascii { &ASCII } else { &UNICODE },
        }
    }

    /// Text from a provider or a file, on one line: line breaks and tabs become spaces, any other
    /// control character a visible replacement, and a bidi control its code, so that no escape
    /// sequence reaches the terminal, a finding stays on its lines and reads in byte order.
    fn text(&self, text: &str) -> String {
        text.chars()
            .map(|c| match c {
                '\t' | '\n' | '\r' => " ".to_owned(),
                c if c.is_control() => self.replacement().to_owned(),
                c if is_bidi(c) => code(c),
                c => c.to_string(),
            })
            .collect()
    }

    /// A line of a file: tabs take [`TAB`] cells, other control characters a replacement of one
    /// cell, and bidi controls their code, the widths [`cells`] counts.
    fn excerpt_text(&self, text: &str) -> String {
        text.chars()
            .map(|c| match c {
                '\t' => " ".repeat(TAB),
                c if c.is_control() => self.replacement().to_owned(),
                c if is_bidi(c) => code(c),
                c => c.to_string(),
            })
            .collect()
    }

    const fn replacement(&self) -> &'static str {
        if self.ascii { "?" } else { "\u{fffd}" }
    }

    fn paint(&self, role: Role, text: &str) -> String {
        if self.color && !text.is_empty() {
            format!("\u{1b}[{}m{text}\u{1b}[0m", role.code())
        } else {
            text.to_owned()
        }
    }

    fn head(&self, diagnostic: &Diagnostic) -> String {
        let role = match diagnostic.severity {
            Severity::Error => Role::ErrorHead,
            Severity::Warning => Role::Warning,
            Severity::Info => Role::Info,
        };
        // The central rule, when the map has one, follows the provider's own id.
        let rule = diagnostic.central().map_or_else(
            || self.text(&diagnostic.rule),
            |central| {
                let arrow = if self.ascii { "->" } else { "\u{2192}" };
                format!(
                    "{} {arrow} {}",
                    self.text(&diagnostic.rule),
                    self.text(central)
                )
            },
        );
        let head = format!("{}[{rule}]", severity_name(diagnostic.severity));
        self.paint(role, &head)
    }

    /// `path:line:col`, as far as the position goes; `None` without a file.
    fn position(&self, diagnostic: &Diagnostic) -> Option<String> {
        let location = diagnostic.location.as_ref()?;
        let mut position = self.text(&location.path);
        if let Some(region) = location.region {
            position.push_str(&format!(":{}", region.start_line));
            if let Some(column) = region.start_column {
                position.push_str(&format!(":{column}"));
            }
        }
        Some(self.paint(Role::Info, &position))
    }

    fn quiet_line(&self, diagnostic: &Diagnostic) -> String {
        let finding = format!(
            "{} {} ({})",
            self.head(diagnostic),
            self.text(&diagnostic.message),
            self.text(&diagnostic.provider)
        );
        match self.position(diagnostic) {
            Some(position) => format!("{position}: {finding}"),
            None => finding,
        }
    }

    fn diagnostic(&self, report: &Report, diagnostic: &Diagnostic, most_useful: bool) -> String {
        let excerpt = Excerpt::of(report, diagnostic);
        let width = excerpt.as_ref().map_or_else(
            || {
                diagnostic
                    .location
                    .as_ref()
                    .and_then(|location| location.region)
                    .map_or(1, |region| digits(region.start_line.get()))
            },
            Excerpt::width,
        );
        let pad = " ".repeat(width);
        let bar = self.paint(Role::Dim, self.symbols.bar);
        let mut lines = vec![format!(
            "{}: {}",
            self.head(diagnostic),
            self.text(&diagnostic.message)
        )];
        let provider = self.text(&diagnostic.provider);
        let provider = self.paint(Role::Dim, &format!("({provider})"));
        match self.position(diagnostic) {
            Some(position) => lines.push(format!("{pad}--> {position}  {provider}")),
            None => lines.push(format!(
                "{pad} = provider: {}",
                self.text(&diagnostic.provider)
            )),
        }
        if diagnostic
            .location
            .as_ref()
            .is_some_and(|location| report.refused_sources.contains(&location.path))
        {
            lines.push(format!(
                "{pad} = note: excerpt refused: the file is outside the root, through a link"
            ));
        }
        let notes = diagnostic
            .fix
            .as_ref()
            .map(|fix| {
                self.fix(
                    report,
                    fix,
                    &pad,
                    most_useful || fix.safety() == Safety::Unsafe,
                )
            })
            .unwrap_or_default();
        if let Some(excerpt) = excerpt {
            lines.push(format!("{pad} {bar}"));
            lines.extend(self.excerpt(&excerpt, diagnostic.severity, width, &bar));
            if !notes.is_empty() {
                lines.push(format!("{pad} {bar}"));
            }
        }
        lines.extend(notes);
        lines
            .iter()
            .map(|line| line.trim_end().to_owned() + "\n")
            .collect()
    }

    fn excerpt(
        &self,
        excerpt: &Excerpt<'_>,
        severity: Severity,
        width: usize,
        bar: &str,
    ) -> Vec<String> {
        let pad = " ".repeat(width);
        let mut lines = Vec::new();
        let mut previous: Option<u32> = None;
        for (number, text) in &excerpt.lines {
            if previous.is_some_and(|previous| previous + 1 != *number) {
                lines.push(format!(
                    "{pad} {bar} {}",
                    self.paint(Role::Dim, self.symbols.ellipsis)
                ));
            }
            previous = Some(*number);
            let gutter = self.paint(Role::Dim, &format!("{number:>width$}"));
            lines.push(format!("{gutter} {bar} {}", self.excerpt_text(text)));
            if *number == excerpt.region.start_line.get()
                && let Some((offset, length)) = caret_span(text, excerpt.region)
            {
                let carets = self.paint(Role::of(severity), &"^".repeat(length));
                lines.push(format!("{pad} {bar} {}{carets}", " ".repeat(offset)));
            }
        }
        lines
    }

    fn fix(&self, report: &Report, fix: &Fix, pad: &str, with_diff: bool) -> Vec<String> {
        let safety = match fix.safety() {
            Safety::Safe => self.paint(Role::Success, "safe"),
            Safety::Unsafe => self.paint(Role::Warning, "unsafe"),
        };
        let mut lines = vec![match fix.description() {
            Some(description) => {
                format!("{pad} = fix ({safety}): {}", self.text(description))
            }
            None => format!("{pad} = fix ({safety})"),
        }];
        if with_diff {
            for (old, new) in diff(report, fix) {
                for (role, line) in [
                    (Role::Error, format!("- {}", self.excerpt_text(&old))),
                    (Role::Success, format!("+ {}", self.excerpt_text(&new))),
                ] {
                    lines.push(format!("{pad}     {}", self.paint(role, line.trim_end())));
                }
            }
        }
        lines
    }

    fn summary(&self, report: &Report) -> String {
        let summary = report.summary();
        let symbols = self.symbols;
        let dot = self.paint(Role::Dim, symbols.dot);
        let checked = self.paint(
            Role::Dim,
            &if report.files_unknown {
                format!("in {}", duration(report.duration_ms))
            } else {
                format!(
                    "{} checked in {}",
                    plural(report.files_checked, "file", "files"),
                    duration(report.duration_ms)
                )
            },
        );
        let uncovered: String = self
            .uncovered(report, "  ")
            .chain(self.skipped(report, "  "))
            .collect();
        if report.diagnostics.is_empty() && !report.failed.is_empty() {
            let symbol = self.paint(Role::Error, symbols.failure);
            return format!(
                "{symbol} no findings from the providers that ran {dot} {checked}\n{uncovered}"
            );
        }
        if report.diagnostics.is_empty() {
            let symbol = self.paint(Role::Success, symbols.success);
            return format!("{symbol} no findings {dot} {checked}\n{uncovered}");
        }
        let symbol = if summary.errors > 0 {
            self.paint(Role::Error, symbols.failure)
        } else if summary.warnings > 0 {
            self.paint(Role::Warning, symbols.warning)
        } else {
            self.paint(Role::Info, symbols.success)
        };
        let mut first = counts(&summary);
        if summary.files_with_findings > 0 {
            first.push_str(" in ");
            first.push_str(&plural(summary.files_with_findings, "file", "files"));
        }
        let mut second = Vec::new();
        if summary.fixable_safe + summary.fixable_unsafe > 0 {
            second.push(format!(
                "fixable: {} safe, {} unsafe",
                summary.fixable_safe, summary.fixable_unsafe
            ));
        }
        second.extend(
            summary
                .by_provider
                .iter()
                .map(|(provider, count)| format!("{} {count}", self.text(provider))),
        );
        format!(
            "{symbol} {first} {dot} {checked}\n  {}\n{uncovered}",
            second.join(&format!(" {dot} "))
        )
    }

    /// What the rule map did not cover or know, one line each, by provider. Information, not a
    /// failure: the findings are all there, some without a central rule.
    fn rule_map<'a>(&'a self, report: &'a Report) -> impl Iterator<Item = String> + 'a {
        let gaps = report.not_covered_ordered().into_iter().map(move |gap| {
            let tool = match &gap.tool_version {
                Some(version) => format!("{} {version}", gap.provider),
                None => gap.provider.clone(),
            };
            let why = match gap.reason {
                crate::diagnostics::report::not_covered::VERSION_NOT_COVERED => {
                    "the rule map was not written for this version"
                }
                crate::diagnostics::report::not_covered::VERSION_UNKNOWN => {
                    "its version could not be read"
                }
                _ => "the rule map holds none of its rules",
            };
            format!("no central rule names for {}: {why}\n", self.text(&tool))
        });
        let mut unknown: std::collections::BTreeMap<&str, Vec<&str>> =
            std::collections::BTreeMap::new();
        for rule in report.unknown_rules_ordered() {
            unknown.entry(&rule.provider).or_default().push(&rule.rule);
        }
        let unknown = unknown.into_iter().map(move |(provider, rules)| {
            format!(
                "the rule map does not know {} ({}): no central rule name\n",
                rules
                    .iter()
                    .map(|rule| self.text(rule))
                    .collect::<Vec<_>>()
                    .join(", "),
                self.text(provider)
            )
        });
        gaps.chain(unknown)
    }

    /// The passes of a fix, when one ran. Information, not a failure.
    fn fixed(&self, report: &Report) -> String {
        match report.fix_passes {
            0 => String::new(),
            1 => "fix: 1 pass\n".to_owned(),
            passes => format!("fix: {passes} passes\n"),
        }
    }

    /// One line per provider that ran in several batches, by adapter. Information, not a failure.
    fn batched<'a>(&'a self, report: &'a Report) -> impl Iterator<Item = String> + 'a {
        report.batched_ordered().into_iter().map(move |batched| {
            format!(
                "{} ran in {} batches: its file list passed the command-line limit\n",
                self.text(&batched.adapter),
                batched.batches
            )
        })
    }

    /// One line per provider that gave no result, by adapter: its reason and the first line of
    /// its message. The command and the rest are on stderr and in the JSON document.
    fn failed<'a>(&'a self, report: &'a Report) -> impl Iterator<Item = String> + 'a {
        report.failed_ordered().into_iter().map(move |failed| {
            let symbol = self.paint(Role::Error, self.symbols.failure);
            let first = failed.message.lines().next().unwrap_or_default();
            format!(
                "{symbol} {} gave no result ({}): {}\n",
                self.text(&failed.adapter),
                failed.reason,
                self.text(first)
            )
        })
    }

    /// One line per type of uncovered file, by type: `no provider for markdown: 2 files`.
    fn uncovered<'a>(
        &'a self,
        report: &'a Report,
        indent: &'a str,
    ) -> impl Iterator<Item = String> + 'a {
        report
            .uncovered_by_type()
            .into_iter()
            .map(move |(file_type, count)| {
                let file_type = self.paint(Role::Info, &self.text(file_type));
                format!(
                    "{indent}no provider for {file_type}: {}\n",
                    plural(count, "file", "files")
                )
            })
    }

    /// One line per reason files were skipped, by reason: `skipped, link: 2 files`.
    fn skipped<'a>(
        &'a self,
        report: &'a Report,
        indent: &'a str,
    ) -> impl Iterator<Item = String> + 'a {
        report
            .skipped_by_reason()
            .into_iter()
            .map(move |(reason, count)| {
                let reason = self.paint(Role::Info, &self.text(reason));
                format!(
                    "{indent}skipped, {reason}: {}\n",
                    plural(count, "file", "files")
                )
            })
    }

    fn next(&self, report: &Report) -> String {
        let label = "Next: ";
        report
            .next
            .iter()
            .enumerate()
            .map(|(index, next)| {
                let lead = if index == 0 {
                    self.paint(Role::Dim, label.trim_end()) + " "
                } else {
                    " ".repeat(label.len())
                };
                let note = next
                    .note
                    .as_ref()
                    .map(|note| {
                        let note = self.text(note);
                        format!("   {}", self.paint(Role::Dim, &format!("({note})")))
                    })
                    .unwrap_or_default();
                format!(
                    "{lead}{}{note}\n",
                    self.paint(Role::Info, &self.text(&next.command))
                )
            })
            .collect()
    }
}

/// The lines of a file shown under a finding: the region and a line on each side.
struct Excerpt<'a> {
    region: Region,
    lines: Vec<(u32, &'a str)>,
}

impl<'a> Excerpt<'a> {
    fn of(report: &'a Report, diagnostic: &Diagnostic) -> Option<Self> {
        let location = diagnostic.location.as_ref()?;
        let region = location.region?;
        let source = report.sources.get(&location.path)?;
        let count = u32::try_from(source.lines().count()).unwrap_or(u32::MAX);
        let start = region.start_line.get();
        if start > count {
            return None;
        }
        let end = region
            .end_line
            .map_or(start, |end| end.get())
            .clamp(start, count);
        let first = start.saturating_sub(1).max(1);
        let last = end.saturating_add(1).min(count);
        let shown =
            |number: u32| last - first < MAX_EXCERPT || number < first + 2 || number + 2 > last;
        let lines = source
            .lines()
            .zip(1..)
            .filter(|(_, number)| (first..=last).contains(number) && shown(*number))
            .map(|(text, number)| (number, text))
            .collect();
        Some(Self { region, lines })
    }

    fn width(&self) -> usize {
        self.lines
            .iter()
            .map(|(number, _)| digits(*number))
            .max()
            .unwrap_or(1)
    }
}

fn digits(number: u32) -> usize {
    number.to_string().len()
}

/// The bidi controls: the marks, embeddings, overrides and isolates that change the order in which
/// a line is drawn. Other format characters (joiners in emoji sequences) do not reorder text.
const fn is_bidi(c: char) -> bool {
    matches!(
        c,
        '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

/// A character shown as its code point, in ASCII: `<U+202E>`.
fn code(c: char) -> String {
    format!("<U+{:04X}>", u32::from(c))
}

/// The cells a character of a file takes once shown: a tab [`TAB`], a control character the one of
/// its replacement, a bidi control those of its code, a wide character (CJK) two, a combining mark
/// none.
fn cells(c: char) -> usize {
    match c {
        '\t' => TAB,
        c if c.is_control() => 1,
        c if is_bidi(c) => code(c).len(),
        c => UnicodeWidthChar::width(c).unwrap_or(0),
    }
}

/// Where the carets go under the first line of a region, in cells: the offset of the start column
/// and the length up to the end column (or the end of the line), at least one. `None` without a
/// start column.
fn caret_span(text: &str, region: Region) -> Option<(usize, usize)> {
    let start = usize::try_from(region.start_column?.get())
        .ok()?
        .saturating_sub(1);
    let single_line = region.end_line.is_none_or(|end| end == region.start_line);
    let end = region
        .end_column
        .filter(|_| single_line)
        .and_then(|end| usize::try_from(end.get()).ok())
        .map_or(start + 1, |end| end.saturating_sub(1).max(start + 1));
    let offset = text.chars().take(start).map(cells).sum();
    let length = text
        .chars()
        .skip(start)
        .take(end - start)
        .map(cells)
        .sum::<usize>()
        .max(1);
    Some((offset, length))
}

/// The lines a fix changes, before and after, for the edits that stay on one line of a file whose
/// text is known. Edits of one line are applied from the right, so their columns stay true.
fn diff(report: &Report, fix: &Fix) -> Vec<(String, String)> {
    let mut lines: Vec<(&str, u32, Vec<&super::Edit>)> = Vec::new();
    for edit in fix.edits() {
        let region = edit.region;
        if region.end_line.is_some_and(|end| end != region.start_line) || edit.text.contains('\n') {
            continue;
        }
        let line = region.start_line.get();
        match lines
            .iter_mut()
            .find(|(path, at, _)| *path == edit.path && *at == line)
        {
            Some((_, _, edits)) => edits.push(edit),
            None => lines.push((&edit.path, line, vec![edit])),
        }
    }
    lines
        .into_iter()
        .filter_map(|(path, line, mut edits)| {
            let old = report
                .sources
                .get(path)?
                .lines()
                .nth(usize::try_from(line).ok()?.checked_sub(1)?)?;
            edits.sort_by_key(|edit| std::cmp::Reverse(edit.region.start_column));
            let mut new: Vec<char> = old.chars().collect();
            for edit in edits {
                let length = new.len();
                let start = edit
                    .region
                    .start_column
                    .map_or(0, |column| column.get() as usize - 1)
                    .min(length);
                let end = edit
                    .region
                    .end_column
                    .filter(|_| edit.region.start_column.is_some())
                    .map_or(length, |column| column.get() as usize - 1)
                    .clamp(start, length);
                new.splice(start..end, edit.text.chars());
            }
            Some((old.to_owned(), new.into_iter().collect::<String>()))
        })
        .collect()
}

fn plural(count: u32, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// `3 errors, 2 warnings`, leaving out the severities with no finding.
fn counts(summary: &Summary) -> String {
    [
        (summary.errors, "error", "errors"),
        (summary.warnings, "warning", "warnings"),
        (summary.infos, "info", "info"),
    ]
    .into_iter()
    .filter(|(count, _, _)| *count > 0)
    .map(|(count, one, many)| plural(count, one, many))
    .collect::<Vec<_>>()
    .join(", ")
}

/// `0ms`, `412ms`, `1.2s`, `1m 04s`: always with the unit, tenths cut, not rounded.
fn duration(ms: u64) -> String {
    match ms {
        0..1_000 => format!("{ms}ms"),
        1_000..60_000 => format!("{}.{}s", ms / 1_000, ms % 1_000 / 100),
        _ => format!("{}m {:02}s", ms / 60_000, ms % 60_000 / 1_000),
    }
}

#[cfg(test)]
mod tests {
    use super::duration;

    #[test]
    fn durations_keep_their_unit() {
        let shown: Vec<String> = [0, 412, 1_250, 64_000].into_iter().map(duration).collect();
        assert_eq!(shown, ["0ms", "412ms", "1.2s", "1m 04s"]);
    }
}
