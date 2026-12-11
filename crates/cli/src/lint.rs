//! `codebase lint`: runs the providers of the repository's lint adapters and shows what they
//! found, in one result.
//!
//! An intention that names one adapter alone (`adapter = "name"`) with no default or folder
//! exception, and whose adapter is workspace-scoped, runs that adapter once, as it always did.
//! Any other intention is routed: the selection (the files git lists, narrowed by the `before`
//! hook) goes through [`codebase_core::routing::route`], and each adapter that got files runs
//! once, in name order: a workspace-scoped one at the root with no file list, a file-scoped one
//! with all its files in one invocation, or, when that command line would pass the budget of the
//! system, in as few batches as fit (decision CB-65). A provider's findings count only on
//! the files routed to it, whatever it printed. The files no adapter covers go into the
//! result's list of uncovered files, by type; a file whose name has no known type is listed
//! with the type `unknown`. The files discovery leaves out (a link, a path that is not UTF-8, a
//! path with a part that is not a plain name) go into the result's list of skipped files, with
//! the reason (decision CB-70); they are not uncovered.
//!
//! A routed provider that gives no result (it cannot be found or started, did not end normally,
//! passed the timeout or the output limit of `[limits]`, or printed what cannot be read in full)
//! is recorded in the result's list of failed providers, and the other providers still run and
//! report (decision CB-64). A run whose only adapter is not routed has no other provider to
//! report: its failure gives no result, as an error.
//!
//! `codebase format --check` is this run on the `format` intention ([`crate::format`]).
//!
//! Exit codes, whatever the provider: 0 when the result passes (no finding, or warnings only,
//! decision CB-35), 1 when it holds an error, 2 when Codebase could not give the full result: a
//! provider failed (stdout then holds the others' result, with the failure listed), or there is
//! no result to give (a usage or configuration error, an adapter that does not declare `check`,
//! a hook of `.codebase/hooks` that blocked the run, could not run, or gave an answer that is
//! refused, decision CB-41, or the one provider of an unrouted run failing). With no result,
//! stdout is empty and the error is on stderr.
//!
//! Every run in a git repository has a selection: the files discovery lists (decision CB-72).
//! The `before` hook may narrow it, the findings of files outside it never reach the result, and
//! the `after` hook may change the findings, which are checked as the provider's are. The
//! summary, `ok` and the exit code are computed from what is left, never taken from a hook, and a
//! hook cannot clear a failed provider: the `after` hook receives the result with its `failed`
//! list, and the failures stay in what it answers. Outside a git repository, a run of one
//! unrouted adapter with no hook has no selection and nothing is filtered; routing or a hook
//! there fails, because git cannot list the files.

use std::collections::{BTreeSet, HashSet};
use std::io::{IsTerminal, Write};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;

use codebase_core::adapter::{Adapter, Capability, RequestError, Scope};
use codebase_core::config::{
    ADAPTER_EXTENSION, ADAPTERS_FOLDER, CONFIG_FILE, Codebase, FOLDER, Limits,
};
use codebase_core::diagnostics::Diagnostic;
use codebase_core::diagnostics::json::to_json;
use codebase_core::diagnostics::report::{FailedProvider, Report, reason};
use codebase_core::diagnostics::terminal::{self, ColorChoice, ColorEnv, Mode, Style};
use codebase_core::filetype::FileType;
use codebase_core::hook;
use codebase_core::output::{self, Asked, OutputError, Status};
use codebase_core::routing::{RouteError, route};

use crate::batches;
use crate::hooks::{HookError, Hooks};
use crate::repository::{self, LoadError};
use crate::runner::{self, RunError};

/// A command that returns diagnostics: the intention whose adapters it runs, and how it is typed.
#[derive(Debug, Clone, Copy)]
pub struct Kind {
    /// The intention of `.codebase/`.
    pub intention: &'static str,
    /// The command line, for a message.
    pub command: &'static str,
}

/// `codebase lint`.
pub const LINT: Kind = Kind {
    intention: "lint",
    command: "codebase lint",
};

/// The type given to an uncovered file whose name has no known type.
const UNKNOWN_TYPE: &str = "unknown";

/// The exit code when Codebase could not give a result.
const NO_RESULT: u8 = 2;

/// The most lines of a failed provider's stderr repeated in the error.
const STDERR_LINES: usize = 10;

/// Why `codebase lint` gives no result.
#[derive(Debug, thiserror::Error)]
enum LintError {
    #[error("unknown option `{option}`: run `{command}`, or `{command} --json` for an agent")]
    Usage { option: String, command: String },
    #[error("the current folder cannot be read: {0}")]
    CurrentDir(std::io::Error),
    #[error(transparent)]
    Load(#[from] LoadError),
    #[error(
        "no adapter serves `{intention}`: add [intentions.{intention}] with adapter = \"name\", \
         or [intentions.{intention}.default] with an adapter per language, to {}",
        Path::new(FOLDER).join(CONFIG_FILE).display()
    )]
    NoAdapter { intention: String },
    #[error(
        "adapter `{adapter}` is the only one for `{intention}` and takes a list of files, but it \
         declares no `languages` for it, so no file is routed to it: add `languages` to {}",
        adapter_file(adapter).display()
    )]
    NoLanguages { adapter: String, intention: String },
    #[error("a file path cannot be routed: {0}")]
    Route(#[from] RouteError),
    #[error("the adapter `{0}` is routed files but was not loaded")]
    NotLoaded(String),
    #[error(transparent)]
    Request(#[from] RequestError),
    /// A provider that gave no result. A routed run records it and goes on; an unrouted one
    /// ends with it.
    #[error("adapter `{}`: `{}` {}", .0.adapter, .0.command, .0.message)]
    Provider(FailedProvider),
    #[error(transparent)]
    Hook(#[from] HookError),
    #[error("the result cannot be written as JSON: {0}")]
    Json(String),
}

/// Runs `codebase lint` with the arguments after `lint`.
pub fn run(args: &[String]) -> ExitCode {
    run_kind(LINT, args)
}

/// Runs the command `kind` with its arguments (`--json` only: a command takes its own options
/// out first).
pub fn run_kind(kind: Kind, args: &[String]) -> ExitCode {
    match diagnose(kind, args) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("codebase: {}: {error}", kind.intention);
            ExitCode::from(NO_RESULT)
        }
    }
}

fn diagnose(kind: Kind, args: &[String]) -> Result<u8, LintError> {
    let intention = kind.intention;
    let mut json = false;
    for arg in args {
        match arg.as_str() {
            "--json" => json = true,
            other => {
                return Err(LintError::Usage {
                    option: other.to_owned(),
                    command: kind.command.to_owned(),
                });
            }
        }
    }
    let start = std::env::current_dir().map_err(LintError::CurrentDir)?;
    let loaded = repository::load(&start)?;
    let plan = plan(&loaded.codebase, intention)?;
    let limits = loaded.codebase.config().limits();
    let hooks = Hooks::find(&loaded.root, intention)?;
    // Every run in a git repository has the selection, the files git lists (CB-72). A routed run
    // or a run with a hook cannot do without it, and fails when git cannot list the files. A run
    // of one unrouted adapter and no hook has no use for it outside a repository: there is no
    // selection, and nothing is filtered.
    let needs_selection = hooks.any() || matches!(plan, Plan::Routed);
    let (mut selection, skipped) = match repository::list(&loaded.root) {
        Ok(listing) => (Some(listing.files), listing.skipped),
        Err(LoadError::Git { .. }) if !needs_selection => (None, Vec::new()),
        Err(error) => return Err(error.into()),
    };
    if let (Some(before), Some(files)) = (&hooks.before, &mut selection) {
        let request = hook::before_request(intention, files)
            .map_err(|error| LintError::Json(error.to_string()))?;
        let answer = before.run(&loaded.root, request, limits)?;
        *files = hook::read_before(files, &answer).map_err(|error| before.refused(error))?;
    }
    let mut provided = match plan {
        Plan::Single(adapter) => check(
            &loaded.root,
            adapter,
            intention,
            &[],
            limits,
            batches::budget(),
        )?,
        Plan::Routed => run_routed(
            &loaded.root,
            &loaded.codebase,
            intention,
            selection.as_deref().unwrap_or_default(),
            limits,
            batches::budget(),
        )?,
    };
    let selected: Option<BTreeSet<String>> = selection.map(|files| files.into_iter().collect());
    if let Some(selected) = &selected {
        provided.diagnostics = hook::within(provided.diagnostics, selected);
    }
    let mut report = provided.into_report();
    // What discovery left out is the result's to say, whatever a hook does to the findings.
    report.skipped = skipped;
    if let (Some(after), Some(selected)) = (&hooks.after, &selected) {
        let document = to_json(&report).map_err(|error| LintError::Json(error.to_string()))?;
        let answer = after.run(&loaded.root, document, limits)?;
        let changed = hook::read_after(&answer).map_err(|error| after.refused(error))?;
        report.diagnostics = hook::within(changed, selected);
    }
    let report = with_sources(report, &loaded.root);
    let code = report.exit_code();
    if json {
        let document = to_json(&report).map_err(|error| LintError::Json(error.to_string()))?;
        println!("{document}");
    } else {
        let rendered = terminal::render(&report, Mode::Normal, style());
        let mut stdout = std::io::stdout().lock();
        // A closed stdout leaves the exit code as the result.
        if stdout.write_all(rendered.stdout.as_bytes()).is_err() {
            return Ok(code);
        }
        eprint!("{}", rendered.stderr);
    }
    Ok(code)
}

/// How the intention runs.
enum Plan<'a> {
    /// The one adapter the intention names alone, run once with no file list.
    Single(&'a Adapter),
    /// The selection is routed by file type, and each adapter that got files runs once.
    Routed,
}

/// Whether the intention is routed: it has a default or an exception, or the adapter it names
/// alone needs a file list, which only the selection can give.
fn plan<'a>(codebase: &'a Codebase, intention: &str) -> Result<Plan<'a>, LintError> {
    let config = codebase.config();
    let routes = config.defaults(intention).next().is_some()
        || config.exceptions(intention).next().is_some();
    match codebase.adapter_for(intention) {
        Some(adapter) if !routes && scope_of(adapter, intention) == Some(Scope::Workspace) => {
            Ok(Plan::Single(adapter))
        }
        // Named alone, it covers only the languages it declares: with none, nothing would run
        // and the run would pass.
        Some(adapter)
            if !routes
                && adapter
                    .intention(intention)
                    .is_some_and(|served| served.languages().next().is_none()) =>
        {
            Err(LintError::NoLanguages {
                adapter: adapter.name().to_owned(),
                intention: intention.to_owned(),
            })
        }
        Some(_) => Ok(Plan::Routed),
        None if routes => Ok(Plan::Routed),
        None => Err(LintError::NoAdapter {
            intention: intention.to_owned(),
        }),
    }
}

fn scope_of(adapter: &Adapter, intention: &str) -> Option<Scope> {
    adapter.intention(intention).map(|served| served.scope())
}

/// What the providers found, before a hook may change it.
struct Provided {
    diagnostics: Vec<Diagnostic>,
    files_checked: u32,
    duration_ms: u64,
    /// The files no adapter covered, with their types.
    uncovered: Vec<(String, String)>,
    /// The providers that gave no result.
    failed: Vec<FailedProvider>,
    /// The providers that ran in several batches, with how many.
    batched: Vec<(String, u32)>,
}

impl Provided {
    fn into_report(self) -> Report {
        let report = Report::new(env!("CARGO_PKG_VERSION"), self.diagnostics)
            .files_checked(self.files_checked)
            .duration_ms(self.duration_ms);
        let report = self
            .uncovered
            .into_iter()
            .fold(report, |report, (path, file_type)| {
                report.uncovered(path, file_type)
            });
        let report = self
            .batched
            .into_iter()
            .fold(report, |report, (adapter, batches)| {
                report.batched(adapter, batches)
            });
        self.failed
            .into_iter()
            .fold(report, |report, failed| report.failed(failed))
    }
}

/// Routes the `files`, runs each adapter that got files once, in name order, and merges what
/// they found. A finding is kept only on a file routed to the adapter that reported it: what a
/// provider prints is not trusted to name its own files. A provider that gives no result is
/// recorded in the result and the next one runs (CB-64); any other error ends the run.
fn run_routed(
    root: &Path,
    codebase: &Codebase,
    intention: &str,
    files: &[String],
    limits: Limits,
    budget: usize,
) -> Result<Provided, LintError> {
    let routing = route(codebase, intention, files)?;
    let started = Instant::now();
    let mut merged = Provided {
        diagnostics: Vec::new(),
        files_checked: 0,
        duration_ms: 0,
        uncovered: routing
            .uncovered()
            .iter()
            .map(|path| {
                let file_type = FileType::of_path(path).map_or(UNKNOWN_TYPE, FileType::as_str);
                (path.clone(), file_type.to_owned())
            })
            .collect(),
        failed: Vec::new(),
        batched: Vec::new(),
    };
    for routed in routing.routes() {
        let adapter = codebase
            .adapter(routed.adapter())
            .ok_or_else(|| LintError::NotLoaded(routed.adapter().to_owned()))?;
        let provided = match check(root, adapter, intention, routed.files(), limits, budget) {
            Ok(provided) => provided,
            Err(LintError::Provider(failed)) => {
                // The next providers run: their findings do not depend on this one.
                eprintln!(
                    "codebase: {intention}: {}",
                    LintError::Provider(failed.clone())
                );
                merged.failed.push(failed);
                continue;
            }
            Err(error) => return Err(error),
        };
        let own: BTreeSet<String> = routed.files().iter().cloned().collect();
        // A finding with no file is kept, as for a hook: it is on no file a route could exclude.
        merged
            .diagnostics
            .extend(hook::within(provided.diagnostics, &own));
        merged.files_checked = merged.files_checked.saturating_add(provided.files_checked);
        merged.batched.extend(provided.batched);
    }
    merged.duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok(merged)
}

/// Runs the provider on `files` and reads what it printed. A workspace-scoped provider runs
/// once and gets no file list. A file-scoped one runs once with every file while its command
/// line fits the `budget`, and past it once per batch, one after the other (decision CB-65):
/// the batches' findings and `files_checked` are merged. A batch that fails is the failure of the
/// provider, and so is a file that alone passes the budget.
fn check(
    root: &Path,
    adapter: &Adapter,
    intention: &str,
    files: &[String],
    limits: Limits,
    budget: usize,
) -> Result<Provided, LintError> {
    if scope_of(adapter, intention) != Some(Scope::Files) {
        return check_once(root, adapter, intention, files, limits);
    }
    let granted = adapter.require(intention, &[Capability::Check])?;
    // Without files the placeholder is gone: what is left is the part of the line that every
    // batch pays.
    let fixed_args = granted.check_args_for(&[]).unwrap_or_default();
    let fixed = batches::fixed_cost(adapter.executable(), &fixed_args);
    let batches = batches::split(fixed, files, budget).map_err(|too_long| {
        LintError::Provider(FailedProvider {
            adapter: adapter.name().to_owned(),
            command: command_line(adapter.executable(), &fixed_args),
            reason: reason::START,
            message: format!(
                "cannot be started: the path `{}` alone makes a command line of {} bytes, past \
                 the budget of {budget} bytes, so no batch of files can hold it",
                too_long.file, too_long.cost
            ),
        })
    })?;
    let count = batches.len();
    let mut provided = Provided {
        diagnostics: Vec::new(),
        files_checked: 0,
        duration_ms: 0,
        uncovered: Vec::new(),
        failed: Vec::new(),
        batched: Vec::new(),
    };
    // A provider that follows what a file declares (rustfmt prints a module with its parent)
    // can report one file in several batches: it is one finding, as the id of a finding says.
    // Only a finding that an earlier batch reported is dropped; all the findings of one output
    // are kept, even two of one rule at one place, which the provider printed on purpose.
    let mut seen: HashSet<String> = HashSet::new();
    for batch in batches {
        let batch: Vec<String> = batch.into_iter().map(str::to_owned).collect();
        let next = check_once(root, adapter, intention, &batch, limits)?;
        let new: Vec<Diagnostic> = next
            .diagnostics
            .into_iter()
            .filter(|diagnostic| !seen.contains(&identity(diagnostic)))
            .collect();
        seen.extend(new.iter().map(identity));
        provided.diagnostics.extend(new);
        provided.files_checked = provided.files_checked.saturating_add(next.files_checked);
        provided.duration_ms = provided.duration_ms.saturating_add(next.duration_ms);
    }
    if count > 1 {
        provided.batched.push((
            adapter.name().to_owned(),
            u32::try_from(count).unwrap_or(u32::MAX),
        ));
    }
    Ok(provided)
}

/// What the id of a finding in the JSON document is made of: the provider, the rule and the
/// place. Two findings with the same identity are one.
fn identity(diagnostic: &Diagnostic) -> String {
    let mut key = format!("{}\0{}", diagnostic.provider, diagnostic.rule);
    if let Some(location) = &diagnostic.location {
        key.push('\0');
        key.push_str(&location.path);
        if let Some(region) = location.region {
            let column = region.start_column.map_or(0, NonZeroU32::get);
            key.push_str(&format!("\0{}:{column}", region.start_line));
        }
    }
    key
}

/// Runs the provider once with the `check` arguments for `files` within the limits and reads
/// what it printed.
fn check_once(
    root: &Path,
    adapter: &Adapter,
    intention: &str,
    files: &[String],
    limits: Limits,
) -> Result<Provided, LintError> {
    let granted = adapter.require(intention, &[Capability::Check])?;
    // `require` granted `check`, so its arguments are there; an empty list would be refused
    // by the adapter's parser.
    let args = granted.check_args_for(files).unwrap_or_default();
    let command = command_line(adapter.executable(), &args);
    let started = Instant::now();
    let mut provider = Command::new(adapter.executable());
    provider.args(&args).current_dir(root);
    let bounds = runner::Limits {
        timeout: limits.timeout(),
        output_bytes: usize::try_from(limits.output_bytes()).unwrap_or(usize::MAX),
    };
    let failure = |reason: &'static str, message: String| {
        LintError::Provider(FailedProvider {
            adapter: adapter.name().to_owned(),
            command: command.clone(),
            reason,
            message,
        })
    };
    let output = runner::run(provider, bounds).map_err(|error| match error {
        RunError::Start(source) if source.kind() == std::io::ErrorKind::NotFound => failure(
            reason::NOT_FOUND,
            format!(
                "cannot be found: install `{}` or put it on the PATH, or change `executable` in {}",
                adapter.executable(),
                adapter_file(adapter.name()).display()
            ),
        ),
        RunError::Start(source) => failure(reason::START, format!("cannot be started: {source}")),
        RunError::TimedOut { exited } => failure(
            reason::TIMEOUT,
            format!(
                "{}; it was stopped: raise `limits.timeout_seconds` in {} if it needs longer",
                if exited {
                    format!(
                        "exited, but a process it started kept its output open past the timeout \
                         of {} s",
                        limits.timeout_seconds()
                    )
                } else {
                    format!(
                        "did not end within the timeout of {} s",
                        limits.timeout_seconds()
                    )
                },
                config_file().display()
            ),
        ),
        RunError::OutputLimit => failure(
            reason::OUTPUT_LIMIT,
            format!(
                "printed more than the output limit of {} MiB on stdout; it was stopped: raise \
                 `limits.output_mib` in {}",
                limits.output_mib(),
                config_file().display()
            ),
        ),
        RunError::Io(source) => {
            failure(reason::UNREADABLE, format!("cannot be followed: {source}"))
        }
    })?;
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let status = output.code.map_or(Status::Killed, Status::Exited);
    // A provider may print paths in full (rustfmt does, links resolved): the reader judges them
    // against the root as the provider sees it.
    let resolved = std::fs::canonicalize(root)
        .map_err(|error| error.to_string())
        .and_then(|resolved| {
            resolved
                .to_str()
                .map(str::to_owned)
                .ok_or_else(|| "its path is not UTF-8".to_owned())
        })
        .map_err(|why| {
            failure(
                reason::UNREADABLE,
                format!("the root cannot be resolved: {why}"),
            )
        })?;
    let asked = Asked {
        root: &resolved,
        files,
    };
    let findings = output::read(
        granted.output(),
        adapter.provider(),
        status,
        &output.stdout,
        &asked,
    )
    .map_err(|source| {
        let reason = match source {
            OutputError::Failed(_) => reason::EXIT_CODE,
            OutputError::FindingsMissing
            | OutputError::Empty
            | OutputError::NotUtf8 { .. }
            | OutputError::Malformed { .. } => reason::UNREADABLE,
        };
        failure(
            reason,
            format!("{source}{}", stderr_excerpt(&output.stderr)),
        )
    })?;
    Ok(Provided {
        diagnostics: findings.diagnostics,
        files_checked: findings.files_checked,
        duration_ms,
        uncovered: Vec::new(),
        failed: Vec::new(),
        batched: Vec::new(),
    })
}

/// The result with the text of the files its findings point to. A path that resolves outside the
/// root (a link) is not read: the report notes the refusal instead.
fn with_sources(mut report: Report, root: &Path) -> Report {
    let paths: BTreeSet<String> = report
        .diagnostics
        .iter()
        .filter_map(|diagnostic| diagnostic.location.as_ref())
        .map(|location| location.path.clone())
        .collect();
    let canonical_root = std::fs::canonicalize(root).ok();
    for path in paths {
        // The paths were checked, whoever gave them (`output::read` or `hook::read_after`
        // refuse any that is absolute or has a `..` segment, whatever the format), but a link
        // under the root can still point out of it, so the file is read through its resolved
        // path, which must be under the root. A file that cannot be read is shown without its
        // excerpt.
        let Ok(resolved) = std::fs::canonicalize(root.join(&path)) else {
            continue;
        };
        if !canonical_root
            .as_ref()
            .is_some_and(|root| resolved.starts_with(root))
        {
            report = report.refused_source(path);
        } else if let Ok(text) = std::fs::read_to_string(&resolved) {
            report = report.source(path, text);
        }
    }
    report
}

/// How many arguments an error message shows: a file-scoped provider gets every file of the
/// run on its command line, which would fill the terminal with paths.
const SHOWN_ARGUMENTS: usize = 8;

/// The command as a person would type it, an argument with white space quoted, cut after the
/// first [`SHOWN_ARGUMENTS`] arguments with a count of those left out.
fn command_line(executable: &str, args: &[String]) -> String {
    let shown = args.iter().take(SHOWN_ARGUMENTS).map(String::as_str);
    let mut line = std::iter::once(executable)
        .chain(shown)
        .map(|word| {
            if word.chars().any(char::is_whitespace) {
                format!("\"{word}\"")
            } else {
                word.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    let left_out = args.len().saturating_sub(SHOWN_ARGUMENTS);
    if left_out > 0 {
        line.push_str(&format!(" ... ({left_out} more arguments)"));
    }
    line
}

fn config_file() -> PathBuf {
    Path::new(FOLDER).join(CONFIG_FILE)
}

fn adapter_file(name: &str) -> PathBuf {
    Path::new(FOLDER)
        .join(ADAPTERS_FOLDER)
        .join(format!("{name}.{ADAPTER_EXTENSION}"))
}

/// The first lines of what the provider said on stderr, its control characters replaced so
/// that it cannot drive the terminal.
pub(crate) fn stderr_excerpt(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let lines: Vec<String> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .take(STDERR_LINES)
        .map(|line| {
            line.chars()
                .map(|character| {
                    if character.is_control() {
                        '\u{fffd}'
                    } else {
                        character
                    }
                })
                .collect()
        })
        .collect();
    if lines.is_empty() {
        String::new()
    } else {
        format!("\nit printed on stderr:\n  {}", lines.join("\n  "))
    }
}

fn style() -> Style {
    let no_color = std::env::var("NO_COLOR").ok();
    let clicolor_force = std::env::var("CLICOLOR_FORCE").ok();
    let force_color = std::env::var("FORCE_COLOR").ok();
    let term = std::env::var("TERM").ok();
    let color = terminal::color_enabled(&ColorEnv {
        choice: ColorChoice::Auto,
        no_color: no_color.as_deref(),
        clicolor_force: clicolor_force.as_deref(),
        force_color: force_color.as_deref(),
        term: term.as_deref(),
        is_terminal: std::io::stdout().is_terminal(),
    });
    Style {
        color,
        ascii: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The runner stops and reaps every child of the process that its run did not start (it is a
    /// subreaper), so unit tests that start providers must not overlap: one would reap the
    /// provider of another ("No child processes"). Each takes this lock first.
    fn serial() -> std::sync::MutexGuard<'static, ()> {
        static SPAWNING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        SPAWNING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The file-scoped stand-in provider, an example that `cargo test` builds.
    fn standin() -> PathBuf {
        let exe = std::env::current_exe().unwrap();
        let path = exe
            .parent()
            .and_then(Path::parent)
            .unwrap()
            .join("examples")
            .join(format!("standin_scoped{}", std::env::consts::EXE_SUFFIX));
        assert!(
            path.is_file(),
            "{} is missing: the stand-ins are examples, built by `cargo test`",
            path.display()
        );
        path
    }

    fn files_adapter() -> Adapter {
        Adapter::parse(&format!(
            "name = \"ts-files\"\nprovider = \"standin-files\"\nexecutable = '{}'\n\n\
             [intentions.lint]\noutput = \"codebase-lines\"\n\
             capabilities = [\"check\", \"files\", \"position\", \"rule\"]\n\
             scope = \"files\"\ncheck = [\"--check\", \"--files\", \"--\", \"{{files}}\"]\n\
             languages = [\"typescript\"]\n",
            standin().display()
        ))
        .unwrap()
    }

    fn names(count: usize) -> Vec<String> {
        (0..count).map(|n| format!("src/file{n:02}.ts")).collect()
    }

    /// The budget that holds the line of this adapter with `count` files of `names`.
    fn budget_for(adapter: &Adapter, count: usize) -> usize {
        let granted = adapter
            .require(LINT.intention, &[Capability::Check])
            .unwrap();
        let fixed =
            batches::fixed_cost(adapter.executable(), &granted.check_args_for(&[]).unwrap());
        fixed + count * batches::fixed_cost("", &names(1))
    }

    fn found(provided: &Provided) -> Vec<String> {
        let mut paths: Vec<String> = provided
            .diagnostics
            .iter()
            .filter_map(|diagnostic| diagnostic.location.as_ref())
            .map(|location| location.path.clone())
            .collect();
        paths.sort();
        paths
    }

    #[test]
    fn a_list_that_fits_the_budget_is_one_run_and_is_not_reported_as_batched() {
        let _serial = serial();
        let adapter = files_adapter();
        let files = names(5);
        let provided = check(
            Path::new("."),
            &adapter,
            LINT.intention,
            &files,
            Limits::default(),
            budget_for(&adapter, 5),
        )
        .unwrap();
        assert_eq!(provided.files_checked, 5);
        assert_eq!(found(&provided), files);
        assert!(provided.batched.is_empty());
    }

    #[test]
    fn a_list_past_the_budget_runs_in_batches_whose_results_are_merged() {
        let _serial = serial();
        let adapter = files_adapter();
        let files = names(5);
        let provided = check(
            Path::new("."),
            &adapter,
            LINT.intention,
            &files,
            Limits::default(),
            budget_for(&adapter, 2),
        )
        .unwrap();
        // Every file was checked once, whichever batch it was in.
        assert_eq!(provided.files_checked, 5);
        assert_eq!(found(&provided), files);
        assert_eq!(provided.batched, vec![("ts-files".to_owned(), 3)]);
    }

    #[test]
    fn a_file_that_alone_passes_the_budget_fails_the_provider_and_is_named() {
        let _serial = serial();
        let adapter = files_adapter();
        let files = names(3);
        let Err(LintError::Provider(failed)) = check(
            Path::new("."),
            &adapter,
            LINT.intention,
            &files,
            Limits::default(),
            budget_for(&adapter, 0),
        ) else {
            panic!("the run should have failed");
        };
        assert_eq!(failed.adapter, "ts-files");
        assert_eq!(failed.reason, reason::START);
        assert!(
            failed.message.contains("src/file00.ts"),
            "{}",
            failed.message
        );
        // The command shown is the fixed part: it does not echo the list.
        assert!(!failed.command.contains("file01"), "{}", failed.command);
    }

    /// The stand-in that prints two findings of one rule at one place with different messages.
    fn dup_adapter() -> Adapter {
        let exe = std::env::current_exe().unwrap();
        let path = exe
            .parent()
            .and_then(Path::parent)
            .unwrap()
            .join("examples")
            .join(format!("standin_dup{}", std::env::consts::EXE_SUFFIX));
        assert!(
            path.is_file(),
            "{} is missing: the stand-ins are examples, built by `cargo test`",
            path.display()
        );
        Adapter::parse(&format!(
            "name = \"dup\"\nprovider = \"standin-dup\"\nexecutable = '{}'\n\n\
             [intentions.lint]\noutput = \"codebase-json\"\n\
             capabilities = [\"check\", \"files\", \"position\", \"rule\"]\n\
             scope = \"files\"\ncheck = [\"--\", \"{{files}}\"]\nlanguages = [\"typescript\"]\n",
            path.display()
        ))
        .unwrap()
    }

    fn messages(provided: &Provided) -> Vec<&str> {
        provided
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message.as_str())
            .collect()
    }

    #[test]
    fn two_findings_of_one_output_at_one_place_are_both_kept() {
        let _serial = serial();
        let adapter = dup_adapter();
        let files = vec!["src/x.ts".to_owned()];
        let provided = check(
            Path::new("."),
            &adapter,
            LINT.intention,
            &files,
            Limits::default(),
            batches::budget(),
        )
        .unwrap_or_else(|error| panic!("the stand-in failed: {error}"));
        assert_eq!(
            messages(&provided),
            ["first problem", "second, different problem"]
        );
    }

    #[test]
    fn a_finding_an_earlier_batch_reported_is_dropped_and_the_findings_of_one_output_are_not() {
        let _serial = serial();
        // Each batch prints the same two findings, as a file printed in two batches would: the
        // second batch adds nothing, and the first keeps both of its own.
        let adapter = dup_adapter();
        let files = vec!["src/x.ts".to_owned(), "src/y.ts".to_owned()];
        let granted = adapter
            .require(LINT.intention, &[Capability::Check])
            .unwrap();
        let fixed =
            batches::fixed_cost(adapter.executable(), &granted.check_args_for(&[]).unwrap());
        let budget = fixed + batches::fixed_cost("", &files[..1]);
        let provided = check(
            Path::new("."),
            &adapter,
            LINT.intention,
            &files,
            Limits::default(),
            budget,
        )
        .unwrap_or_else(|error| panic!("the stand-in failed: {error}"));
        assert_eq!(provided.batched, vec![("dup".to_owned(), 2)]);
        assert_eq!(
            messages(&provided),
            ["first problem", "second, different problem"]
        );
    }

    /// A copy of a two-file crate under the target folder of the clone, so that rustup finds the
    /// clone's `rust-toolchain.toml`: `src/a.rs` is formatted and declares `src/c.rs`, which is
    /// not.
    fn module_crate(name: &str) -> PathBuf {
        let exe = std::env::current_exe().unwrap();
        let root = exe
            .ancestors()
            .nth(3)
            .unwrap()
            .join("tmp")
            .join("lint-batches")
            .join(name);
        if root.exists() {
            std::fs::remove_dir_all(&root).unwrap();
        }
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("rustfmt.toml"), "edition = \"2024\"\n").unwrap();
        std::fs::write(root.join("src/a.rs"), "mod c;\n").unwrap();
        std::fs::write(root.join("src/c.rs"), "pub fn  c( ){ }\n").unwrap();
        root
    }

    fn rustfmt_adapter() -> Adapter {
        Adapter::parse(
            "name = \"rustfmt\"\nprovider = \"rustfmt\"\nexecutable = \"rustfmt\"\n\n\
             [intentions.format]\noutput = \"rustfmt-diff\"\n\
             capabilities = [\"check\", \"files\", \"position\"]\nscope = \"files\"\n\
             check = [\"--check\", \"-v\", \"--color\", \"never\", \"--\", \"{files}\"]\n\
             languages = [\"rust\"]\n",
        )
        .unwrap()
    }

    #[test]
    fn a_file_printed_in_two_batches_is_one_finding() {
        let _serial = serial();
        // The first batch holds `a.rs`, and rustfmt prints its module `c.rs`; the second holds
        // `c.rs`, which it prints as a file of its own: the same file twice.
        let root = module_crate("module-in-two-batches");
        let adapter = rustfmt_adapter();
        let files = vec!["src/a.rs".to_owned(), "src/c.rs".to_owned()];
        let granted = adapter.require("format", &[Capability::Check]).unwrap();
        let fixed =
            batches::fixed_cost(adapter.executable(), &granted.check_args_for(&[]).unwrap());
        let budget = fixed + batches::fixed_cost("", &files[..1]);
        let provided = check(&root, &adapter, "format", &files, Limits::default(), budget)
            .unwrap_or_else(|_| panic!("rustfmt failed"));
        assert_eq!(provided.batched, vec![("rustfmt".to_owned(), 2)]);
        assert_eq!(found(&provided), vec!["src/c.rs".to_owned()]);
        let report = provided.into_report();
        assert_eq!(report.summary().errors, 1);
        let ids: BTreeSet<String> = report
            .diagnostics
            .iter()
            .map(|diagnostic| format!("{:?}", diagnostic.location))
            .collect();
        assert_eq!(ids.len(), 1);
    }

    #[test]
    fn a_long_command_line_is_cut_and_counted() {
        let args: Vec<String> = (0..20_000).map(|n| format!("src/file{n}.rs")).collect();
        let line = command_line("tool", &args);
        assert!(line.len() < 200, "{} bytes", line.len());
        assert!(line.starts_with("tool src/file0.rs "), "{line}");
        assert!(line.ends_with("(19992 more arguments)"), "{line}");
        assert!(!line.contains("src/file8.rs"), "{line}");
    }

    #[test]
    fn a_short_command_line_is_shown_whole() {
        let args = vec!["check".to_owned(), "a b.rs".to_owned()];
        assert_eq!(command_line("tool", &args), "tool check \"a b.rs\"");
    }
}
