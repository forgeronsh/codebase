//! `codebase lint`: runs the provider of the repository's lint adapter and shows what it found.
//!
//! Exit codes, whatever the provider: 0 when the result passes (no finding, or warnings only,
//! decision CB-35), 1 when it holds an error, 2 when Codebase could not give a result (a usage
//! or configuration error, an adapter that does not declare `check`, a provider that cannot be
//! found, did not end normally, passed the timeout or the output limit of `[limits]`, or printed
//! what cannot be read in full, or a hook of `.codebase/hooks` that blocked the run, could not
//! run, or gave an answer that is refused, decision CB-41). With 2, stdout is empty and the
//! error is on stderr.
//!
//! When the repository has a hook, the run has a selection: the files discovery lists. The
//! `before` hook may narrow it, the findings of files outside it never reach the result, and
//! the `after` hook may change the findings, which are checked as the provider's are. The
//! summary, `ok` and the exit code are computed from what is left, never taken from a hook.
//! Without a hook nothing is listed and nothing is filtered.

use std::collections::BTreeSet;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;

use codebase_core::adapter::{Adapter, Capability, RequestError};
use codebase_core::config::{ADAPTER_EXTENSION, ADAPTERS_FOLDER, CONFIG_FILE, FOLDER, Limits};
use codebase_core::diagnostics::Diagnostic;
use codebase_core::diagnostics::json::to_json;
use codebase_core::diagnostics::report::Report;
use codebase_core::diagnostics::terminal::{self, ColorChoice, ColorEnv, Mode, Style};
use codebase_core::hook;
use codebase_core::output::{self, OutputError, Status};

use crate::hooks::{HookError, Hooks};
use crate::repository::{self, LoadError};
use crate::runner::{self, RunError};

/// The intention this command serves.
const INTENTION: &str = "lint";

/// The exit code when Codebase could not give a result.
const NO_RESULT: u8 = 2;

/// The most lines of a failed provider's stderr repeated in the error.
const STDERR_LINES: usize = 10;

/// Why `codebase lint` gives no result.
#[derive(Debug, thiserror::Error)]
enum LintError {
    #[error("unknown option `{0}`: run `codebase lint`, or `codebase lint --json` for an agent")]
    Usage(String),
    #[error("the current folder cannot be read: {0}")]
    CurrentDir(std::io::Error),
    #[error(transparent)]
    Load(#[from] LoadError),
    #[error(
        "no adapter serves `{INTENTION}`: add [intentions.{INTENTION}] with adapter = \"name\" to {}",
        Path::new(FOLDER).join(CONFIG_FILE).display()
    )]
    NoAdapter,
    #[error(transparent)]
    Request(#[from] RequestError),
    #[error(
        "adapter `{adapter}`: `{command}` cannot be found: install `{executable}` or put it on \
         the PATH, or change `executable` in {file}"
    )]
    NotFound {
        adapter: String,
        command: String,
        executable: String,
        file: String,
    },
    #[error("adapter `{adapter}`: `{command}` cannot be started: {source}")]
    Start {
        adapter: String,
        command: String,
        source: std::io::Error,
    },
    #[error(
        "adapter `{adapter}` ran `{command}`, which {}; it was stopped: raise \
         `limits.timeout_seconds` in {} if it needs longer",
        if *exited {
            format!(
                "exited, but a process it started kept its output open past the timeout of \
                 {seconds} s"
            )
        } else {
            format!("did not end within the timeout of {seconds} s")
        },
        config_file().display()
    )]
    Timeout {
        adapter: String,
        command: String,
        seconds: u64,
        exited: bool,
    },
    #[error(
        "adapter `{adapter}` ran `{command}`, which printed more than the output limit of \
         {mib} MiB on stdout; it was stopped: raise `limits.output_mib` in {}",
        config_file().display()
    )]
    OutputLimit {
        adapter: String,
        command: String,
        mib: u64,
    },
    #[error("adapter `{adapter}`: `{command}` cannot be followed: {source}")]
    Follow {
        adapter: String,
        command: String,
        source: std::io::Error,
    },
    #[error("adapter `{adapter}` ran `{command}`, which {source}{stderr}")]
    Output {
        adapter: String,
        command: String,
        source: OutputError,
        /// What the provider said on stderr, ready to append, or empty.
        stderr: String,
    },
    #[error(transparent)]
    Hook(#[from] HookError),
    #[error("the result cannot be written as JSON: {0}")]
    Json(String),
}

/// Runs `codebase lint` with the arguments after `lint`.
pub fn run(args: &[String]) -> ExitCode {
    match lint(args) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("codebase: lint: {error}");
            ExitCode::from(NO_RESULT)
        }
    }
}

fn lint(args: &[String]) -> Result<u8, LintError> {
    let mut json = false;
    for arg in args {
        match arg.as_str() {
            "--json" => json = true,
            other => return Err(LintError::Usage(other.to_owned())),
        }
    }
    let start = std::env::current_dir().map_err(LintError::CurrentDir)?;
    let loaded = repository::load(&start)?;
    let adapter = loaded
        .codebase
        .adapter_for(INTENTION)
        .ok_or(LintError::NoAdapter)?;
    let limits = loaded.codebase.config().limits();
    let hooks = Hooks::find(&loaded.root, INTENTION)?;
    // Listing the files runs git: only a run with a hook needs the selection.
    let mut selection = if hooks.any() {
        Some(repository::files(&loaded.root)?)
    } else {
        None
    };
    if let (Some(before), Some(files)) = (&hooks.before, &mut selection) {
        let request = hook::before_request(INTENTION, files)
            .map_err(|error| LintError::Json(error.to_string()))?;
        let answer = before.run(&loaded.root, request, limits)?;
        *files = hook::read_before(files, &answer).map_err(|error| before.refused(error))?;
    }
    let selected: Option<BTreeSet<String>> = selection.map(|files| files.into_iter().collect());
    let mut provided = check(&loaded.root, adapter, limits)?;
    if let Some(selected) = &selected {
        provided.diagnostics = hook::within(provided.diagnostics, selected);
    }
    let mut report = provided.into_report();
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

/// What the provider found, before a hook may change it.
struct Provided {
    diagnostics: Vec<Diagnostic>,
    files_checked: u32,
    duration_ms: u64,
}

impl Provided {
    fn into_report(self) -> Report {
        Report::new(env!("CARGO_PKG_VERSION"), self.diagnostics)
            .files_checked(self.files_checked)
            .duration_ms(self.duration_ms)
    }
}

/// Runs the provider with the `check` arguments within the limits and reads what it printed.
fn check(root: &Path, adapter: &Adapter, limits: Limits) -> Result<Provided, LintError> {
    let granted = adapter.require(INTENTION, &[Capability::Check])?;
    // `require` granted `check`, so its arguments are there; an empty list would be refused
    // by the adapter's parser.
    let args = granted.check_args().unwrap_or_default();
    let command = command_line(adapter.executable(), args);
    let started = Instant::now();
    let mut provider = Command::new(adapter.executable());
    provider.args(args).current_dir(root);
    let bounds = runner::Limits {
        timeout: limits.timeout(),
        output_bytes: usize::try_from(limits.output_bytes()).unwrap_or(usize::MAX),
    };
    let name = || adapter.name().to_owned();
    let output = runner::run(provider, bounds).map_err(|error| match error {
        RunError::Start(source) if source.kind() == std::io::ErrorKind::NotFound => {
            LintError::NotFound {
                adapter: name(),
                command: command.clone(),
                executable: adapter.executable().to_owned(),
                file: adapter_file(adapter.name()).display().to_string(),
            }
        }
        RunError::Start(source) => LintError::Start {
            adapter: name(),
            command: command.clone(),
            source,
        },
        RunError::TimedOut { exited } => LintError::Timeout {
            adapter: name(),
            command: command.clone(),
            seconds: limits.timeout_seconds(),
            exited,
        },
        RunError::OutputLimit => LintError::OutputLimit {
            adapter: name(),
            command: command.clone(),
            mib: limits.output_mib(),
        },
        RunError::Io(source) => LintError::Follow {
            adapter: name(),
            command: command.clone(),
            source,
        },
    })?;
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let status = output.code.map_or(Status::Killed, Status::Exited);
    let findings = output::read(granted.output(), adapter.provider(), status, &output.stdout)
        .map_err(|source| LintError::Output {
            adapter: adapter.name().to_owned(),
            command,
            source,
            stderr: stderr_excerpt(&output.stderr),
        })?;
    Ok(Provided {
        diagnostics: findings.diagnostics,
        files_checked: findings.files_checked,
        duration_ms,
    })
}

/// The result with the text of the files its findings point to.
fn with_sources(mut report: Report, root: &Path) -> Report {
    let paths: BTreeSet<String> = report
        .diagnostics
        .iter()
        .filter_map(|diagnostic| diagnostic.location.as_ref())
        .map(|location| location.path.clone())
        .collect();
    for path in paths {
        // The paths were checked, whoever gave them (`output::read` or `hook::read_after`
        // refuse any that is absolute or has a `..` segment, whatever the format), so the path
        // names a file under the root (a symbolic link aside); a file that cannot be read is
        // shown without its excerpt.
        if let Ok(text) = std::fs::read_to_string(root.join(&path)) {
            report = report.source(path, text);
        }
    }
    report
}

/// The command as a person would type it, an argument with white space quoted.
fn command_line(executable: &str, args: &[String]) -> String {
    std::iter::once(executable)
        .chain(args.iter().map(String::as_str))
        .map(|word| {
            if word.chars().any(char::is_whitespace) {
                format!("\"{word}\"")
            } else {
                word.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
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
